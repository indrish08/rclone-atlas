//! End-to-end tests of the real services against a real `rclone rcd`, using
//! only temporary local directories and an isolated temp config.
//!
//! The config defines one remote, `lt`, an `alias` of a temp directory, so
//! `RemotePath::new("lt", "a/b")` maps to `<tmp>/a/b` (a bare `local` remote
//! would resolve paths against the process CWD instead).
//!
//! STATUS: the service implementations (W2 `RcloneManager`, W3 cache, W4
//! transfers) are contract stubs in the worker branch where this file was
//! written, so every test here is `#[ignore = "requires W2 merge"]` (or W3/W4).
//! Run them after merging with:
//!   cargo test -p atlas-core --features testing --test real_rclone -- --ignored
//! When rclone is not installed, each test prints a note and returns.

mod support;

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use atlas_core::events::{NullEventSink, NullInvalidator};
use atlas_core::models::*;
use atlas_core::rclone::{RcloneApi, RcloneManager, RcloneSettings};
use atlas_core::transfers::FileOps;
use support::real_rcd::rclone_path;

struct Env {
    _tmp: tempfile::TempDir,
    root: std::path::PathBuf,
    manager: Arc<RcloneManager>,
}

fn setup_config(tmp: &Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let root = tmp.join("root");
    std::fs::create_dir_all(&root).unwrap();
    let config = tmp.join("rclone.conf");
    std::fs::write(
        &config,
        format!("[lt]\ntype = alias\nremote = {}\n", root.display()),
    )
    .unwrap();
    (root, config)
}

async fn env() -> Option<Env> {
    let Some(rclone) = rclone_path() else {
        eprintln!("SKIPPED: rclone executable not found");
        return None;
    };
    let tmp = tempfile::tempdir().unwrap();
    let (root, config) = setup_config(tmp.path());
    // Never let the user's config leak in.
    std::env::set_var("RCLONE_CONFIG", &config);
    let manager = RcloneManager::new(
        RcloneSettings {
            executable: Some(rclone.display().to_string()),
            config_path: Some(config.display().to_string()),
            config_password: None,
        },
        Arc::new(NullEventSink),
    );
    let status = manager.start().await;
    assert_eq!(status.phase, SetupPhase::Ready, "{:?}", status.error);
    Some(Env {
        _tmp: tmp,
        root,
        manager,
    })
}

fn rp(path: &str) -> RemotePath {
    RemotePath::new("lt", path).unwrap()
}

#[tokio::test]
#[ignore = "requires W2 merge"]
async fn discovers_remotes_and_lists_directories() {
    let Some(env) = env().await else { return };
    std::fs::create_dir_all(env.root.join("docs/sub")).unwrap();
    std::fs::write(env.root.join("docs/a.txt"), "hello\n").unwrap();

    let remotes = env.manager.list_remotes().await.unwrap();
    assert_eq!(remotes.len(), 1);
    assert_eq!(remotes[0].name, "lt");
    assert_eq!(remotes[0].backend_type.as_deref(), Some("alias"));

    let entries = env.manager.list_dir(&rp("docs")).await.unwrap();
    assert_eq!(entries.len(), 2);
    let file = entries.iter().find(|e| e.name == "a.txt").unwrap();
    assert_eq!(
        (file.path.as_str(), file.size, file.is_dir),
        ("docs/a.txt", Some(6), false)
    );
    let dir = entries.iter().find(|e| e.name == "sub").unwrap();
    assert!(dir.is_dir);
    assert_eq!(dir.size, None, "rclone -1 maps to None");

    let missing = env.manager.list_dir(&rp("nope")).await.unwrap_err();
    assert!(
        matches!(missing, atlas_core::AppError::NotFound(_)),
        "{missing:?}"
    );
    env.manager.shutdown().await;
}

#[tokio::test]
#[ignore = "requires W2 merge"]
async fn stat_mkdir_delete_purge_and_root_refusal() {
    let Some(env) = env().await else { return };
    assert!(env.manager.stat(&rp("x")).await.unwrap().is_none());
    env.manager.mkdir(&rp("x/y")).await.unwrap();
    assert!(env.root.join("x/y").is_dir());
    assert!(env.manager.stat(&rp("x/y")).await.unwrap().unwrap().is_dir);

    std::fs::write(env.root.join("x/f.txt"), "1").unwrap();
    env.manager.delete_file(&rp("x/f.txt")).await.unwrap();
    assert!(!env.root.join("x/f.txt").exists());

    let root_err = env
        .manager
        .purge(&RemotePath::root("lt").unwrap())
        .await
        .unwrap_err();
    assert!(
        matches!(root_err, atlas_core::AppError::InvalidInput(_)),
        "{root_err:?}"
    );
    assert!(env.root.exists(), "root must be untouched");

    env.manager.purge(&rp("x")).await.unwrap();
    assert!(!env.root.join("x").exists());
    env.manager.shutdown().await;
}

#[tokio::test]
#[ignore = "requires W2 merge"]
async fn copy_job_reports_progress_and_completes() {
    use atlas_core::rclone::JobOp;
    let Some(env) = env().await else { return };
    let local = tempfile::tempdir().unwrap();
    std::fs::write(local.path().join("up.txt"), "payload").unwrap();

    let job = env
        .manager
        .start_job(
            JobOp::CopyFile {
                src: Endpoint::Local {
                    path: local.path().join("up.txt").display().to_string(),
                },
                dst: Endpoint::Remote {
                    location: rp("up.txt"),
                },
            },
            "atlas-real-test",
        )
        .await
        .unwrap();
    let mut status = env.manager.job_status(job).await.unwrap();
    for _ in 0..100 {
        if status.finished {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        status = env.manager.job_status(job).await.unwrap();
    }
    assert!(status.finished && status.success, "{status:?}");
    assert_eq!(
        std::fs::read_to_string(env.root.join("up.txt")).unwrap(),
        "payload"
    );
    let stats = env.manager.group_stats("atlas-real-test").await.unwrap();
    assert_eq!(stats.bytes, 7);
    env.manager
        .delete_group_stats("atlas-real-test")
        .await
        .unwrap();

    // After shutdown, a handle from this daemon instance is stale/unusable.
    env.manager.shutdown().await;
    let err = env.manager.job_status(job).await.unwrap_err();
    assert!(
        matches!(err, atlas_core::AppError::RcTerminated(_)),
        "stale handle must fail with RcTerminated, got {err:?}"
    );
}

#[tokio::test]
#[ignore = "requires W2 merge and W4 FileOps"]
async fn file_ops_through_services() {
    let Some(env) = env().await else { return };
    let ops = FileOps::new(env.manager.clone(), Arc::new(NullInvalidator));

    let created = ops
        .create_directory(RemotePath::root("lt").unwrap(), "made".into())
        .await
        .unwrap();
    assert_eq!(created, rp("made"));
    assert!(env.root.join("made").is_dir());
    // Creating it again is a conflict, never a silent no-op.
    let again = ops
        .create_directory(RemotePath::root("lt").unwrap(), "made".into())
        .await
        .unwrap_err();
    assert!(
        matches!(again, atlas_core::AppError::Conflict(_)),
        "{again:?}"
    );

    // Deleting without confirmation is refused and deletes nothing.
    assert!(ops.delete(vec![rp("made")], false).await.is_err());
    assert!(env.root.join("made").exists());

    // Root deletion is reported as a failure and nothing is removed.
    std::fs::write(env.root.join("keep.txt"), "k").unwrap();
    let report = ops
        .delete(vec![RemotePath::root("lt").unwrap()], true)
        .await;
    if let Ok(r) = &report {
        assert!(r.deleted.is_empty());
    }
    assert!(env.root.join("keep.txt").exists());

    let report = ops.delete(vec![rp("made")], true).await.unwrap();
    assert_eq!(report.deleted, vec![rp("made")]);
    assert!(!env.root.join("made").exists());
    env.manager.shutdown().await;
}
