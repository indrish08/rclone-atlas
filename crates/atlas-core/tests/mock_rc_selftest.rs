//! Self-tests of the mock RC server using raw HTTP (reqwest), independent of
//! any rclone client implementation.

mod support;

use std::time::Duration;

use serde_json::{json, Value};
use support::mock_rc::*;

fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(2))
        .build()
        .unwrap()
}

async fn post(mock: &MockRc, method: &str, body: Value) -> (u16, Value) {
    let r = client()
        .post(format!("{}/{method}", mock.base_url()))
        .basic_auth(mock.user(), Some(mock.pass()))
        .json(&body)
        .send()
        .await
        .unwrap();
    let status = r.status().as_u16();
    (status, r.json().await.unwrap_or(Value::Null))
}

#[tokio::test]
async fn rejects_missing_and_wrong_credentials() {
    let mock = MockRc::start().await;
    let c = client();
    let url = format!("{}/rc/noop", mock.base_url());
    assert_eq!(
        c.post(&url).json(&json!({})).send().await.unwrap().status(),
        401
    );
    let bad = c
        .post(&url)
        .basic_auth("mock-user-Xk3", Some("wrong"))
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(bad.status(), 401);
    assert_eq!(
        mock.auth_failures.load(std::sync::atomic::Ordering::SeqCst),
        2
    );
    let (status, body) = post(&mock, "rc/noop", json!({"a": 1})).await;
    assert_eq!((status, body), (200, json!({"a": 1})));
}

#[tokio::test]
async fn get_requests_are_not_found_like_rclone() {
    let mock = MockRc::start().await;
    let r = client()
        .get(format!("{}/rc/noop", mock.base_url()))
        .basic_auth(mock.user(), Some(mock.pass()))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 404);
}

#[tokio::test]
async fn remotes_and_listing_fixtures() {
    let mock = MockRc::start().await;
    mock.add_remote("gdrive", "drive");
    mock.set_listing(
        "gdrive:",
        "docs",
        vec![dir_entry("a"), file_entry("b.txt", 6)],
    );
    let (_, r) = post(&mock, "config/listremotes", json!({})).await;
    assert_eq!(r, json!({"remotes": ["gdrive"]}));
    let (_, r) = post(&mock, "config/get", json!({"name": "gdrive"})).await;
    assert_eq!(r["type"], "drive");
    let (_, r) = post(&mock, "config/get", json!({"name": "nope"})).await;
    assert_eq!(r, json!({}));
    let (s, r) = post(
        &mock,
        "operations/list",
        json!({"fs": "gdrive:", "remote": "docs"}),
    )
    .await;
    assert_eq!(s, 200);
    assert_eq!(r["list"].as_array().unwrap().len(), 2);
    let (s, r) = post(
        &mock,
        "operations/list",
        json!({"fs": "gdrive:", "remote": "x"}),
    )
    .await;
    assert_eq!(s, 404);
    assert_eq!(r["error"], "error in ListJSON: directory not found");
    assert_eq!(r["status"], 404);
    assert_eq!(r["path"], "operations/list");
    assert_eq!(r["input"]["remote"], "x");
}

#[tokio::test]
async fn stat_returns_null_item_when_missing() {
    let mock = MockRc::start().await;
    mock.set_item("gd:", "a.txt", file_entry("a.txt", 3));
    let (_, r) = post(
        &mock,
        "operations/stat",
        json!({"fs": "gd:", "remote": "a.txt"}),
    )
    .await;
    assert_eq!(r["item"]["Size"], 3);
    let (s, r) = post(
        &mock,
        "operations/stat",
        json!({"fs": "gd:", "remote": "zz"}),
    )
    .await;
    assert_eq!((s, r), (200, json!({"item": null})));
}

#[tokio::test]
async fn async_jobs_progress_stop_and_unknown() {
    let mock = MockRc::start().await;
    let (_, r) = post(
        &mock,
        "operations/copyfile",
        json!({"srcFs":"a:","srcRemote":"x","dstFs":"b:","dstRemote":"x","_async":true,"_group":"g1"}),
    )
    .await;
    let id = r["jobid"].as_i64().unwrap();
    let (_, st) = post(&mock, "job/status", json!({"jobid": id})).await;
    assert_eq!(st["finished"], false);
    assert_eq!(st["group"], "g1");
    mock.finish_job(id, false, "object not found");
    let (_, st) = post(&mock, "job/status", json!({"jobid": id})).await;
    assert_eq!(
        (st["finished"].clone(), st["success"].clone()),
        (json!(true), json!(false))
    );
    assert_eq!(st["error"], "object not found");

    let (_, r) = post(
        &mock,
        "sync/copy",
        json!({"srcFs":"a:","dstFs":"b:","_async":true}),
    )
    .await;
    let id2 = r["jobid"].as_i64().unwrap();
    assert_ne!(id, id2);
    post(&mock, "job/stop", json!({"jobid": id2})).await;
    let (_, st) = post(&mock, "job/status", json!({"jobid": id2})).await;
    assert_eq!(st["error"], "context canceled");

    let (s, r) = post(&mock, "job/status", json!({"jobid": 999})).await;
    assert_eq!((s, r["error"].clone()), (500, json!("job not found")));
    // synchronous copy has no job id
    let (_, r) = post(
        &mock,
        "operations/copyfile",
        json!({"srcFs":"a:","srcRemote":"x","dstFs":"b:","dstRemote":"x"}),
    )
    .await;
    assert_eq!(r, json!({}));
}

#[tokio::test]
async fn group_stats_default_to_zero_and_can_be_scripted() {
    let mock = MockRc::start().await;
    let (_, r) = post(&mock, "core/stats", json!({"group": "nope"})).await;
    assert_eq!(r["bytes"], 0);
    assert_eq!(r["eta"], Value::Null);
    mock.set_group_stats(
        "g",
        json!({"bytes": 8384512, "totalBytes": 30000000, "speed": 4174344.4, "eta": 5,
        "transferring": [{"name":"huge.bin","bytes":8384512,"size":30000000,"speed":4163202.5}]}),
    );
    let (_, r) = post(&mock, "core/stats", json!({"group": "g"})).await;
    assert_eq!(r["transferring"][0]["name"], "huge.bin");
}

#[tokio::test]
async fn scripted_errors_queue_and_recording() {
    let mock = MockRc::start().await;
    mock.on_next(
        "operations/mkdir",
        vec![
            Reply::RcError(403, "googleapi: Error 403: forbidden".into()),
            Reply::RcError(429, "rateLimitExceeded".into()),
        ],
    );
    let (s, r) = post(&mock, "operations/mkdir", json!({"fs":"gd:","remote":"d"})).await;
    assert_eq!((s, r["status"].clone()), (403, json!(403)));
    let (s, _) = post(&mock, "operations/mkdir", json!({"fs":"gd:","remote":"d"})).await;
    assert_eq!(s, 429);
    let (s, _) = post(&mock, "operations/mkdir", json!({"fs":"gd:","remote":"d"})).await;
    assert_eq!(s, 200, "queue exhausted -> default behaviour");
    assert_eq!(mock.requests_to("operations/mkdir").len(), 3);
    assert!(mock.requests().iter().all(|r| r.authorized));
}

#[tokio::test]
async fn slow_hanging_and_closed_connections() {
    let mock = MockRc::start().await;
    mock.on(
        "rc/noop",
        Reply::Delay(
            Duration::from_millis(300),
            Box::new(Reply::Json(200, json!({"ok": true}))),
        ),
    );
    let t = std::time::Instant::now();
    let (s, _) = post(&mock, "rc/noop", json!({})).await;
    assert_eq!(s, 200);
    assert!(t.elapsed() >= Duration::from_millis(300));

    mock.on("rc/noop", Reply::Hang);
    let r = client()
        .post(format!("{}/rc/noop", mock.base_url()))
        .timeout(Duration::from_millis(200))
        .basic_auth(mock.user(), Some(mock.pass()))
        .json(&json!({}))
        .send()
        .await;
    assert!(r.unwrap_err().is_timeout());

    mock.on("rc/noop", Reply::Close);
    let r = client()
        .post(format!("{}/rc/noop", mock.base_url()))
        .basic_auth(mock.user(), Some(mock.pass()))
        .json(&json!({}))
        .send()
        .await;
    assert!(r.is_err());
}

#[tokio::test]
async fn kill_refuses_new_connections_and_drops_in_flight() {
    let mock = MockRc::start().await;
    mock.on("rc/noop", Reply::Hang);
    let url = format!("{}/rc/noop", mock.base_url());
    let (u, p) = (mock.user(), mock.pass());
    let in_flight = tokio::spawn(async move {
        client()
            .post(url)
            .basic_auth(u, Some(p))
            .json(&json!({}))
            .send()
            .await
    });
    tokio::time::sleep(Duration::from_millis(150)).await;
    mock.kill();
    let res = in_flight.await.unwrap();
    assert!(
        res.is_err(),
        "in-flight request must fail when the daemon dies"
    );
    tokio::time::sleep(Duration::from_millis(100)).await;
    let r = client()
        .post(format!("{}/rc/noop", mock.base_url()))
        .basic_auth(mock.user(), Some(mock.pass()))
        .json(&json!({}))
        .send()
        .await;
    assert!(r.unwrap_err().is_connect());
}

#[tokio::test]
async fn unknown_method_is_404_with_rclone_error_shape() {
    let mock = MockRc::start().await;
    let (s, r) = post(&mock, "nope/x", json!({})).await;
    assert_eq!(s, 404);
    assert!(r["error"]
        .as_str()
        .unwrap()
        .contains("couldn't find method"));
}
