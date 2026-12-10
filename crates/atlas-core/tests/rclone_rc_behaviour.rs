//! Confirms, against a real `rclone rcd`, the RC behaviours the application
//! relies on (see docs/RCLONE_RC_NOTES.md). No atlas client code is involved:
//! raw HTTP via reqwest, temp dirs and a temp config only. Skipped with a
//! printed note when rclone is not installed.

mod support;

use std::time::Duration;

use serde_json::{json, Value};
use support::real_rcd::*;

macro_rules! rcd_or_skip {
    ($extra:expr) => {{
        match rclone_path() {
            Some(p) => RealRcd::start(&p, $extra).await,
            None => {
                eprintln!("SKIPPED: rclone executable not found");
                return;
            }
        }
    }};
}

async fn wait_job(rcd: &RealRcd, id: i64) -> Value {
    for _ in 0..100 {
        let (_, st) = rcd.call("job/status", json!({"jobid": id})).await;
        if st["finished"] == json!(true) {
            return st;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("job {id} did not finish");
}

#[tokio::test]
async fn env_var_credentials_are_enforced() {
    let rcd = rcd_or_skip!(&[]);
    // No credentials and wrong credentials are both rejected with 401.
    let (s, _) = rcd.call_raw("rc/noop", &json!({}), false).await.unwrap();
    assert_eq!(s, 401);
    let bad = reqwest::Client::new()
        .post(format!("http://127.0.0.1:{}/rc/noop", rcd.port))
        .basic_auth(RCD_USER, Some("wrong"))
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(bad.status(), 401);
    // Authenticated noop echoes its input.
    let (s, body) = rcd
        .call_raw("rc/noop", &json!({"x": 1}), true)
        .await
        .unwrap();
    assert_eq!((s, body), (200, json!({"x": 1})));
    // Method endpoints only answer POST.
    let get = reqwest::Client::new()
        .get(format!("http://127.0.0.1:{}/rc/noop", rcd.port))
        .basic_auth(RCD_USER, Some(RCD_PASS))
        .send()
        .await
        .unwrap();
    assert_eq!(get.status(), 404);
}

#[tokio::test]
async fn core_version_and_remotes() {
    let rcd = rcd_or_skip!(&[]);
    let (_, v) = rcd.call("core/version", json!({})).await;
    assert!(v["version"].as_str().unwrap().starts_with('v'));
    assert!(v["decomposed"].as_array().unwrap().len() == 3);
    let (_, r) = rcd.call("config/listremotes", json!({})).await;
    assert_eq!(r, json!({"remotes": [REMOTE]}));
    let (_, c) = rcd.call("config/get", json!({"name": REMOTE})).await;
    assert_eq!(c["type"], "local");
    // Unknown remote: HTTP 200 with an empty object (not an error).
    let (s, c) = rcd.call("config/get", json!({"name": "nope"})).await;
    assert_eq!((s, c), (200, json!({})));
}

#[tokio::test]
async fn list_stat_fsinfo_and_error_shapes() {
    let rcd = rcd_or_skip!(&[]);
    let (dir, fs) = rcd.make_dir("data");
    std::fs::write(dir.join("a.txt"), "hello\n").unwrap();
    std::fs::create_dir(dir.join("sub")).unwrap();

    let (s, l) = rcd
        .call(
            "operations/list",
            json!({"fs": fs, "remote": "", "opt": {"recurse": false, "noModTime": false, "noMimeType": false, "showHash": false}}),
        )
        .await;
    assert_eq!(s, 200);
    let items = l["list"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    let file = items.iter().find(|i| i["Name"] == "a.txt").unwrap();
    assert_eq!(file["Size"], 6);
    assert_eq!(file["IsDir"], false);
    assert!(file["ModTime"].as_str().unwrap().ends_with('Z'));
    let sub = items.iter().find(|i| i["Name"] == "sub").unwrap();
    assert_eq!(sub["Size"], -1, "directories report size -1");
    assert_eq!(sub["IsDir"], true);

    // Missing directory -> 404 with the standard error body.
    let (s, e) = rcd
        .call("operations/list", json!({"fs": fs, "remote": "missing"}))
        .await;
    assert_eq!(s, 404);
    assert_eq!(e["error"], "error in ListJSON: directory not found");
    assert_eq!(e["path"], "operations/list");
    assert_eq!(e["input"]["remote"], "missing", "input is echoed back");
    // Listing a file is a 500, not a 404.
    let (s, _) = rcd
        .call("operations/list", json!({"fs": fs, "remote": "a.txt"}))
        .await;
    assert_eq!(s, 500);
    // Missing parameter -> 400.
    let (s, e) = rcd.call("operations/list", json!({"remote": ""})).await;
    assert_eq!(s, 400);
    assert!(e["error"].as_str().unwrap().contains("fs"));
    // Unknown remote name -> 500.
    let (s, _) = rcd
        .call("operations/list", json!({"fs": "nosuch:", "remote": ""}))
        .await;
    assert_eq!(s, 500);

    // stat: item or null with HTTP 200.
    let (_, st) = rcd
        .call("operations/stat", json!({"fs": fs, "remote": "a.txt"}))
        .await;
    assert_eq!(st["item"]["Name"], "a.txt");
    let (s, st) = rcd
        .call("operations/stat", json!({"fs": fs, "remote": "ghost"}))
        .await;
    assert_eq!((s, st), (200, json!({"item": null})));

    // fsinfo
    let (_, info) = rcd.call("operations/fsinfo", json!({"fs": fs})).await;
    assert_eq!(info["Features"]["Purge"], true);
    assert_eq!(info["Features"]["CaseInsensitive"], false);
    assert!(info["Hashes"].is_array());
    assert!(info["Precision"].is_number());

    // Unknown method -> 404.
    let (s, e) = rcd.call("nope/x", json!({})).await;
    assert_eq!(s, 404);
    assert!(e["error"]
        .as_str()
        .unwrap()
        .contains("couldn't find method"));
}

#[tokio::test]
async fn mkdir_deletefile_purge() {
    let rcd = rcd_or_skip!(&[]);
    let (dir, fs) = rcd.make_dir("ops");
    std::fs::write(dir.join("f.txt"), "x").unwrap();

    let (s, _) = rcd
        .call("operations/mkdir", json!({"fs": fs, "remote": "a/b"}))
        .await;
    assert_eq!(s, 200);
    assert!(dir.join("a/b").is_dir());
    // mkdir of an existing directory is idempotent.
    let (s, _) = rcd
        .call("operations/mkdir", json!({"fs": fs, "remote": "a/b"}))
        .await;
    assert_eq!(s, 200);

    let (s, _) = rcd
        .call(
            "operations/deletefile",
            json!({"fs": fs, "remote": "f.txt"}),
        )
        .await;
    assert_eq!(s, 200);
    assert!(!dir.join("f.txt").exists());

    std::fs::write(dir.join("a/b/deep.txt"), "x").unwrap();
    let (s, _) = rcd
        .call("operations/purge", json!({"fs": fs, "remote": "a"}))
        .await;
    assert_eq!(s, 200);
    assert!(!dir.join("a").exists());
    // Purging a missing directory is a 404.
    let (s, _) = rcd
        .call("operations/purge", json!({"fs": fs, "remote": "a"}))
        .await;
    assert_eq!(s, 404);
}

#[tokio::test]
async fn async_copy_job_group_stats_and_cleanup() {
    let rcd = rcd_or_skip!(&[]);
    let (src, src_fs) = rcd.make_dir("src");
    let (dst, dst_fs) = rcd.make_dir("dst");
    std::fs::write(src.join("a.txt"), "hello\n").unwrap();

    let (s, r) = rcd
        .call(
            "operations/copyfile",
            json!({"srcFs": src_fs, "srcRemote": "a.txt", "dstFs": dst_fs, "dstRemote": "a.txt",
                   "_async": true, "_group": "atlas-test-1"}),
        )
        .await;
    assert_eq!(s, 200);
    let id = r["jobid"].as_i64().expect("async call returns jobid");
    let st = wait_job(&rcd, id).await;
    assert_eq!(st["success"], true);
    assert_eq!(st["group"], "atlas-test-1");
    assert_eq!(
        std::fs::read_to_string(dst.join("a.txt")).unwrap(),
        "hello\n"
    );

    let (_, stats) = rcd
        .call("core/stats", json!({"group": "atlas-test-1"}))
        .await;
    assert_eq!(stats["bytes"], 6);
    assert_eq!(stats["totalBytes"], 6);
    assert_eq!(stats["transfers"], 1);
    assert!(stats["eta"].is_null() || stats["eta"].is_number());

    // Other groups are isolated (zeros, never an error).
    let (s, other) = rcd
        .call("core/stats", json!({"group": "atlas-test-other"}))
        .await;
    assert_eq!((s, other["bytes"].clone()), (200, json!(0)));

    let (s, _) = rcd
        .call("core/stats-delete", json!({"group": "atlas-test-1"}))
        .await;
    assert_eq!(s, 200);
    let (_, stats) = rcd
        .call("core/stats", json!({"group": "atlas-test-1"}))
        .await;
    assert_eq!(stats["bytes"], 0);

    // Unknown job id -> HTTP 500 "job not found" (status and stop).
    let (s, e) = rcd.call("job/status", json!({"jobid": 99999})).await;
    assert_eq!((s, e["error"].clone()), (500, json!("job not found")));
    let (s, _) = rcd.call("job/stop", json!({"jobid": 99999})).await;
    assert_eq!(s, 500);
}

#[tokio::test]
async fn failed_async_job_reports_error_in_status_not_in_stats() {
    let rcd = rcd_or_skip!(&[]);
    let (_src, src_fs) = rcd.make_dir("src");
    let (_dst, dst_fs) = rcd.make_dir("dst");
    let (_, r) = rcd
        .call(
            "operations/copyfile",
            json!({"srcFs": src_fs, "srcRemote": "missing.bin", "dstFs": dst_fs, "dstRemote": "m.bin",
                   "_async": true, "_group": "atlas-test-fail"}),
        )
        .await;
    let st = wait_job(&rcd, r["jobid"].as_i64().unwrap()).await;
    assert_eq!(st["success"], false);
    assert_eq!(st["error"], "object not found");
}

#[tokio::test]
async fn sync_copy_dir_job() {
    let rcd = rcd_or_skip!(&[]);
    let (src, src_fs) = rcd.make_dir("src");
    let (dst, dst_fs) = rcd.make_dir("dst");
    std::fs::create_dir_all(src.join("empty")).unwrap();
    std::fs::write(src.join("one.txt"), "1").unwrap();
    let (_, r) = rcd
        .call(
            "sync/copy",
            json!({"srcFs": src_fs, "dstFs": dst_fs, "createEmptySrcDirs": true,
                   "_async": true, "_group": "atlas-test-dir"}),
        )
        .await;
    let st = wait_job(&rcd, r["jobid"].as_i64().unwrap()).await;
    assert_eq!(st["success"], true);
    assert!(dst.join("one.txt").is_file());
    assert!(
        dst.join("empty").is_dir(),
        "createEmptySrcDirs keeps empty dirs"
    );
}

#[tokio::test]
async fn running_job_exposes_transferring_progress_and_can_be_stopped() {
    // A bandwidth limit keeps the transfer in flight long enough to observe.
    let rcd = rcd_or_skip!(&["--bwlimit", "2M"]);
    let (src, src_fs) = rcd.make_dir("src");
    let (dst, dst_fs) = rcd.make_dir("dst");
    std::fs::write(src.join("huge.bin"), vec![0u8; 30_000_000]).unwrap();
    let (_, r) = rcd
        .call(
            "operations/copyfile",
            json!({"srcFs": src_fs, "srcRemote": "huge.bin", "dstFs": dst_fs, "dstRemote": "huge.bin",
                   "_async": true, "_group": "atlas-test-run"}),
        )
        .await;
    let id = r["jobid"].as_i64().unwrap();
    // Wait for the first bytes.
    let mut stats = Value::Null;
    for _ in 0..40 {
        tokio::time::sleep(Duration::from_millis(250)).await;
        let (_, s) = rcd
            .call("core/stats", json!({"group": "atlas-test-run"}))
            .await;
        if s["bytes"].as_u64().unwrap_or(0) > 0 {
            stats = s;
            break;
        }
    }
    assert!(stats["bytes"].as_u64().unwrap() > 0, "progress observed");
    assert_eq!(stats["totalBytes"], 30_000_000);
    let tr = &stats["transferring"][0];
    assert_eq!(tr["name"], "huge.bin");
    assert_eq!(tr["size"], 30_000_000);
    assert!(tr["speed"].is_number());
    let (_, st) = rcd.call("job/status", json!({"jobid": id})).await;
    assert_eq!(st["finished"], false);

    let (s, _) = rcd.call("job/stop", json!({"jobid": id})).await;
    assert_eq!(s, 200);
    let st = wait_job(&rcd, id).await;
    assert_eq!(st["success"], false);
    assert_eq!(st["error"], "context canceled");
    // The partial destination file must not be left looking complete.
    let len = std::fs::metadata(dst.join("huge.bin"))
        .map(|m| m.len())
        .unwrap_or(0);
    assert!(len < 30_000_000);
    // Stopping an already-finished job is not an error.
    let (s, _) = rcd.call("job/stop", json!({"jobid": id})).await;
    assert_eq!(s, 200);
}

#[tokio::test]
async fn every_rc_call_consumes_a_job_id() {
    // Job IDs are a daemon-wide counter shared with ordinary calls, so an ID
    // is only meaningful together with the daemon instance (design decision D8).
    let rcd = rcd_or_skip!(&[]);
    let (src, src_fs) = rcd.make_dir("src");
    let (_dst, dst_fs) = rcd.make_dir("dst");
    std::fs::write(src.join("a"), "a").unwrap();
    let start = |n: u32| {
        let (s, d) = (src_fs.clone(), dst_fs.clone());
        let rcd = &rcd;
        async move {
            rcd.call(
                "operations/copyfile",
                json!({"srcFs": s, "srcRemote": "a", "dstFs": d, "dstRemote": format!("a{n}"),
                       "_async": true, "_group": "atlas-test-ids"}),
            )
            .await
            .1["jobid"]
                .as_i64()
                .unwrap()
        }
    };
    let first = start(1).await;
    for _ in 0..3 {
        rcd.call("rc/noop", json!({})).await;
    }
    let second = start(2).await;
    assert!(second >= first + 4, "ids {first} -> {second}");
}

#[tokio::test]
async fn core_quit_terminates_the_process() {
    let mut rcd = rcd_or_skip!(&[]);
    assert!(rcd.pid().is_some());
    assert!(rcd.quit().await, "rcd exits after core/quit");
}

#[tokio::test]
async fn empty_credential_env_vars_disable_auth() {
    // Documented hazard: empty RCLONE_RC_USER/PASS means NO auth. The app must
    // always set both to non-empty random values.
    let Some(rclone) = rclone_path() else {
        eprintln!("SKIPPED: rclone executable not found");
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let cfg = tmp.path().join("rclone.conf");
    std::fs::write(&cfg, "").unwrap();
    let port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let mut child = tokio::process::Command::new(rclone)
        .args(["rcd", "--rc-addr", &format!("127.0.0.1:{port}"), "--config"])
        .arg(&cfg)
        .env("RCLONE_RC_USER", "")
        .env("RCLONE_RC_PASS", "")
        .env("RCLONE_ASK_PASSWORD", "false")
        .kill_on_drop(true)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let client = reqwest::Client::new();
    let mut status = 0;
    for _ in 0..50 {
        if let Ok(r) = client
            .post(format!("http://127.0.0.1:{port}/rc/noop"))
            .json(&json!({}))
            .send()
            .await
        {
            status = r.status().as_u16();
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let _ = child.kill().await;
    assert_eq!(
        status, 200,
        "unauthenticated call accepted when env credentials are empty"
    );
}
