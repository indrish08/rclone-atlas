//! PENDING: integration tests of W2's RC client against the mock RC server.
//!
//! Not compiled yet (`.txt`) because `atlas_core::rclone::RcClient` did not
//! exist in the W8 branch. To enable after the W2 merge:
//!     git mv crates/atlas-core/tests/pending/rc_client.rs.txt crates/atlas-core/tests/rc_client.rs
//! then fix any constructor/field-name drift in `client()` below and run:
//!     cargo test -p atlas-core --features testing --test rc_client
//!
//! Assumed API (stated in the W8 report):
//!     RcClient::new(base_url: String, user: String, pass: String, instance: u64) -> RcClient
//!     impl RcloneApi for RcClient
//! `base_url` is `http://127.0.0.1:<port>` without a trailing slash. Timeouts
//! per the plan: connect 3 s, default 30 s, `operations/list` 120 s; the
//! timeout test below uses `Reply::Delay` shorter than that and is therefore
//! only a smoke test of the error path via `Reply::Close`/`kill`.

mod support;

use std::time::Duration;

use atlas_core::models::*;
use atlas_core::rclone::{JobOp, RcClient, RcJobHandle, RcloneApi};
use atlas_core::AppError;
use serde_json::json;
use support::mock_rc::*;

fn client(mock: &MockRc, instance: u64) -> RcClient {
    RcClient::new(
        mock.base_url(),
        mock.user().to_string(),
        mock.pass().to_string(),
        instance,
    )
}

fn rp(remote: &str, path: &str) -> RemotePath {
    RemotePath::new(remote, path).unwrap()
}

// ---- discovery -----------------------------------------------------------

#[tokio::test]
async fn list_remotes_keeps_only_the_backend_type() {
    let mock = MockRc::start().await;
    mock.add_remote("gdrive", "drive");
    mock.add_remote("s3", "s3");
    let remotes = client(&mock, 1).list_remotes().await.unwrap();
    assert_eq!(remotes.len(), 2);
    assert_eq!(remotes[0].backend_type.as_deref(), Some("drive"));
    // The mock's config/get includes a fake token; it must never surface.
    let dbg = format!("{remotes:?}");
    assert!(!dbg.contains("MOCK-SECRET-TOKEN"), "{dbg}");
}

#[tokio::test]
async fn fs_info_maps_capabilities() {
    let mock = MockRc::start().await;
    let caps = client(&mock, 1).fs_info("gdrive").await.unwrap();
    assert!(caps.server_side_copy && caps.purge && caps.server_side_move);
}

// ---- listing / stat -------------------------------------------------------

#[tokio::test]
async fn list_dir_maps_entries_and_sizes() {
    let mock = MockRc::start().await;
    mock.set_listing(
        "gdrive:",
        "docs",
        vec![dir_entry("sub"), file_entry("a.txt", 6)],
    );
    let entries = client(&mock, 1)
        .list_dir(&rp("gdrive", "docs"))
        .await
        .unwrap();
    let file = entries.iter().find(|e| e.name == "a.txt").unwrap();
    assert_eq!((file.path.as_str(), file.size), ("docs/a.txt", Some(6)));
    let dir = entries.iter().find(|e| e.is_dir).unwrap();
    assert_eq!(dir.size, None);
    // Request shape: fs "<remote>:", remote = path, non-recursive.
    let req = &mock.requests_to("operations/list")[0].body;
    assert_eq!(req["fs"], "gdrive:");
    assert_eq!(req["remote"], "docs");
    assert_eq!(req["opt"]["recurse"], false);
}

#[tokio::test]
async fn missing_directory_maps_to_not_found() {
    let mock = MockRc::start().await;
    let err = client(&mock, 1)
        .list_dir(&rp("gdrive", "nope"))
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::NotFound(_)), "{err:?}");
}

#[tokio::test]
async fn stat_none_when_item_is_null() {
    let mock = MockRc::start().await;
    mock.set_item("gd:", "a.txt", file_entry("a.txt", 3));
    let c = client(&mock, 1);
    assert_eq!(
        c.stat(&rp("gd", "a.txt")).await.unwrap().unwrap().size,
        Some(3)
    );
    assert!(c.stat(&rp("gd", "ghost")).await.unwrap().is_none());
}

// ---- mutations --------------------------------------------------------------

#[tokio::test]
async fn mkdir_delete_and_purge_send_expected_requests() {
    let mock = MockRc::start().await;
    let c = client(&mock, 1);
    c.mkdir(&rp("gd", "a/b")).await.unwrap();
    c.delete_file(&rp("gd", "a/f.txt")).await.unwrap();
    c.purge(&rp("gd", "a")).await.unwrap();
    assert_eq!(
        mock.requests_to("operations/mkdir")[0].body["remote"],
        "a/b"
    );
    assert_eq!(
        mock.requests_to("operations/deletefile")[0].body["remote"],
        "a/f.txt"
    );
    assert_eq!(mock.requests_to("operations/purge")[0].body["remote"], "a");
}

#[tokio::test]
async fn purge_refuses_remote_root_without_calling_rclone() {
    let mock = MockRc::start().await;
    let err = client(&mock, 1)
        .purge(&RemotePath::root("gd").unwrap())
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::InvalidInput(_)), "{err:?}");
    assert!(mock.requests_to("operations/purge").is_empty());
}

// ---- async jobs and progress ---------------------------------------------------

#[tokio::test]
async fn async_job_progress_and_completion() {
    let mock = MockRc::start().await;
    let c = client(&mock, 7);
    let job = c
        .start_job(
            JobOp::CopyFile {
                src: Endpoint::Remote {
                    location: rp("gd", "a.txt"),
                },
                dst: Endpoint::Remote {
                    location: rp("s3", "bucket/a.txt"),
                },
            },
            "grp-1",
        )
        .await
        .unwrap();
    assert_eq!(job.instance, 7);
    let body = &mock.requests_to("operations/copyfile")[0].body;
    assert_eq!(body["_async"], true);
    assert_eq!(body["_group"], "grp-1");
    assert_eq!(body["srcFs"], "gd:");
    assert_eq!(body["srcRemote"], "a.txt");

    assert!(!c.job_status(job).await.unwrap().finished);
    mock.set_group_stats(
        "grp-1",
        json!({"bytes": 8384512, "totalBytes": 30000000, "speed": 4174344.4, "eta": 5,
               "elapsedTime": 2.0, "transfers": 0, "totalTransfers": 1, "errors": 0,
               "transferring": [{"name": "a.txt", "bytes": 8384512, "size": 30000000, "speed": 4163202.5}]}),
    );
    let stats = c.group_stats("grp-1").await.unwrap();
    assert_eq!(stats.bytes, 8_384_512);
    assert_eq!(stats.total_bytes, Some(30_000_000));
    assert_eq!(stats.eta_secs, Some(5.0));
    assert_eq!(stats.transferring[0].name, "a.txt");

    mock.finish_job(job.jobid, true, "");
    let st = c.job_status(job).await.unwrap();
    assert!(st.finished && st.success);
    c.delete_group_stats("grp-1").await.unwrap();
    assert_eq!(
        mock.requests_to("core/stats-delete")[0].body["group"],
        "grp-1"
    );
}

#[tokio::test]
async fn null_eta_and_zero_totals_are_not_fabricated() {
    let mock = MockRc::start().await; // default stats: eta null, totals 0
    let stats = client(&mock, 1).group_stats("any").await.unwrap();
    assert_eq!(stats.eta_secs, None);
    assert_eq!(stats.total_bytes, None);
}

#[tokio::test]
async fn failed_job_carries_error() {
    let mock = MockRc::start().await;
    let c = client(&mock, 1);
    let job = c
        .start_job(
            JobOp::CopyDir {
                src: Endpoint::Remote {
                    location: rp("gd", "d"),
                },
                dst: Endpoint::Remote {
                    location: rp("s3", "b/d"),
                },
            },
            "g",
        )
        .await
        .unwrap();
    assert_eq!(
        mock.requests_to("sync/copy")[0].body["createEmptySrcDirs"],
        true
    );
    mock.finish_job(job.jobid, false, "object not found");
    let st = c.job_status(job).await.unwrap();
    assert!(st.finished && !st.success);
    assert_eq!(st.error.as_deref(), Some("object not found"));
}

#[tokio::test]
async fn cancellation_stops_the_job() {
    let mock = MockRc::start().await;
    let c = client(&mock, 1);
    let job = c
        .start_job(
            JobOp::MoveFile {
                src: Endpoint::Remote {
                    location: rp("gd", "a"),
                },
                dst: Endpoint::Remote {
                    location: rp("gd", "b"),
                },
            },
            "g",
        )
        .await
        .unwrap();
    c.stop_job(job).await.unwrap();
    assert_eq!(mock.requests_to("job/stop")[0].body["jobid"], job.jobid);
    let st = c.job_status(job).await.unwrap();
    assert!(st.finished && !st.success);
}

// ---- stale instance / daemon interruption ----------------------------------------

#[tokio::test]
async fn stale_instance_handle_fails_without_contacting_rclone() {
    let mock = MockRc::start().await;
    let c = client(&mock, 2);
    let stale = RcJobHandle {
        instance: 1,
        jobid: 5,
    };
    assert!(matches!(
        c.job_status(stale).await,
        Err(AppError::RcTerminated(_))
    ));
    assert!(matches!(
        c.stop_job(stale).await,
        Err(AppError::RcTerminated(_))
    ));
    assert!(mock.requests_to("job/status").is_empty());
    assert!(mock.requests_to("job/stop").is_empty());
}

#[tokio::test]
async fn daemon_death_maps_to_rc_terminated() {
    let mock = MockRc::start().await;
    let c = client(&mock, 1);
    mock.kill();
    tokio::time::sleep(Duration::from_millis(100)).await;
    let err = c.list_dir(&rp("gd", "")).await.unwrap_err();
    assert!(matches!(err, AppError::RcTerminated(_)), "{err:?}");
}

#[tokio::test]
async fn connection_closed_mid_request_is_not_success() {
    let mock = MockRc::start().await;
    mock.on("operations/mkdir", Reply::Close);
    let err = client(&mock, 1).mkdir(&rp("gd", "x")).await.unwrap_err();
    assert!(
        matches!(
            err,
            AppError::RcTerminated(_) | AppError::RemoteUnavailable(_)
        ),
        "{err:?}"
    );
}

// ---- error mapping -----------------------------------------------------------------

async fn error_for(status: u16, message: &str) -> AppError {
    let mock = MockRc::start().await;
    mock.on("operations/mkdir", Reply::RcError(status, message.into()));
    client(&mock, 1).mkdir(&rp("gd", "x")).await.unwrap_err()
}

#[tokio::test]
async fn http_and_message_errors_map_to_app_errors() {
    assert!(matches!(
        error_for(403, "googleapi: Error 403: forbidden").await,
        AppError::PermissionDenied(_)
    ));
    assert!(matches!(
        error_for(429, "rateLimitExceeded").await,
        AppError::RateLimited { .. }
    ));
    assert!(matches!(
        error_for(500, "Too Many Requests").await,
        AppError::RateLimited { .. }
    ));
    assert!(matches!(
        error_for(404, "directory not found").await,
        AppError::NotFound(_)
    ));
    assert!(matches!(
        error_for(500, "object not found").await,
        AppError::NotFound(_)
    ));
    assert!(matches!(
        error_for(500, "can't purge - not supported").await,
        AppError::Unsupported(_)
    ));
    assert!(matches!(
        error_for(500, "something odd").await,
        AppError::Rclone { status: 500, .. }
    ));
}

#[tokio::test]
async fn wrong_credentials_do_not_look_like_success() {
    let mock = MockRc::start().await;
    let bad = RcClient::new(mock.base_url(), "x".into(), "y".into(), 1);
    let err = bad.list_remotes().await.unwrap_err();
    assert!(!matches!(err, AppError::NotFound(_)), "{err:?}");
    assert!(mock.auth_failures.load(std::sync::atomic::Ordering::SeqCst) >= 1);
}

// ---- partial failures ------------------------------------------------------------------

#[tokio::test]
async fn list_remotes_fails_cleanly_if_config_get_fails_midway() {
    let mock = MockRc::start().await;
    mock.add_remote("a", "drive");
    mock.add_remote("b", "s3");
    mock.on_next("config/get", vec![Reply::RcError(500, "boom".into())]);
    let res = client(&mock, 1).list_remotes().await;
    // Either an error, or remotes with an unknown (None) type for the failed
    // one; it must never invent a type.
    if let Ok(list) = res {
        assert_eq!(
            list.iter().find(|r| r.name == "a").unwrap().backend_type,
            None
        );
    }
}

// ---- credentials never appear in errors ----------------------------------------------------

#[tokio::test]
async fn credentials_never_appear_in_error_text() {
    let mock = MockRc::start().await;
    // rclone echoes the request body in `input`; make an error whose message
    // also embeds the secret, as a misbehaving backend might.
    let msg = format!("login failed for {}:{}@host", mock.user(), mock.pass());
    mock.on("operations/mkdir", Reply::RcError(500, msg));
    let c = client(&mock, 1);
    let err = c.mkdir(&rp("gd", "x")).await.unwrap_err();
    for text in [
        format!("{err}"),
        format!("{err:?}"),
        format!("{:?}", err.to_dto()),
    ] {
        assert!(!text.contains(mock.pass()), "{text}");
        assert!(!text.contains(mock.user()) || !text.contains('@'), "{text}");
    }
    // Daemon down: connection errors must not include credentials either.
    mock.kill();
    tokio::time::sleep(Duration::from_millis(100)).await;
    let err = c.mkdir(&rp("gd", "x")).await.unwrap_err();
    let text = format!("{err} {err:?}");
    assert!(!text.contains(mock.pass()), "{text}");
}

#[tokio::test]
async fn client_debug_output_hides_credentials() {
    let mock = MockRc::start().await;
    let text = format!("{:?}", client(&mock, 1));
    assert!(!text.contains(mock.pass()), "{text}");
}
