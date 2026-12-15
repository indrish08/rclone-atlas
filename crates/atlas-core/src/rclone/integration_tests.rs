//! End-to-end tests against the real `rclone` binary (skipped with a message
//! when none is installed). Only temporary directories and a temporary
//! `--config` are used; the user's rclone config is never touched.

use std::sync::Arc;
use std::time::Duration;

use super::*;
use crate::error::AppError;
use crate::events::{AppEvent, RecordingEventSink};
use crate::models::*;

fn rclone_available() -> bool {
    let ok = discovery::resolve_executable(None).is_ok();
    if !ok {
        eprintln!("SKIPPED: rclone is not installed");
    }
    ok
}

fn rp(remote: &str, path: &str) -> RemotePath {
    RemotePath::new(remote, path).unwrap()
}

fn pid_alive(pid: u32) -> bool {
    std::path::Path::new(&format!("/proc/{pid}")).exists()
}

/// A temp config with `atlas_test` (type local) and `atlas_fs`, an alias
/// rooted at `root` so paths are independent of the daemon's working dir.
fn write_config(dir: &std::path::Path, root: &std::path::Path) -> String {
    let conf = dir.join("rclone.conf");
    std::fs::write(
        &conf,
        format!(
            "[atlas_test]\ntype = local\n\n[atlas_fs]\ntype = alias\nremote = {}\n",
            root.display()
        ),
    )
    .unwrap();
    conf.to_string_lossy().into_owned()
}

async fn wait_job(api: &dyn RcloneApi, h: RcJobHandle) -> RcJobStatus {
    for _ in 0..100 {
        let s = api.job_status(h).await.unwrap();
        if s.finished {
            return s;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("job did not finish");
}

#[tokio::test]
async fn real_daemon_end_to_end() {
    if !rclone_available() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("root");
    std::fs::create_dir_all(root.join("docs")).unwrap();
    std::fs::write(root.join("docs/a.txt"), "hello").unwrap();
    let conf = write_config(tmp.path(), &root);

    let events = Arc::new(RecordingEventSink::default());
    let mgr = RcloneManager::new(
        RcloneSettings {
            config_path: Some(conf.clone()),
            ..Default::default()
        },
        events.clone(),
    );
    let st = mgr.start().await;
    assert_eq!(st.phase, SetupPhase::Ready, "{st:?}");
    assert!(st.rclone.as_ref().unwrap().supported);
    assert_eq!(st.config_path.as_deref(), Some(conf.as_str()));
    let pid = mgr.daemon_pid().expect("pid");
    assert!(pid_alive(pid));
    let phases: Vec<SetupPhase> = events
        .take()
        .into_iter()
        .filter_map(|e| match e {
            AppEvent::SetupStatus(s) => Some(s.phase),
            _ => None,
        })
        .collect();
    assert_eq!(phases.first(), Some(&SetupPhase::Detecting));
    assert_eq!(phases.last(), Some(&SetupPhase::Ready));
    assert!(phases.contains(&SetupPhase::Starting));

    // Remotes: only names and types.
    let remotes = mgr.list_remotes().await.unwrap();
    let ty = |n: &str| {
        remotes
            .iter()
            .find(|r| r.name == n)
            .unwrap()
            .backend_type
            .clone()
    };
    assert_eq!(ty("atlas_test").as_deref(), Some("local"));
    assert_eq!(ty("atlas_fs").as_deref(), Some("alias"));

    // Listing / stat.
    let list = mgr.list_dir(&rp("atlas_fs", "docs")).await.unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].name, "a.txt");
    assert_eq!(list[0].path, "docs/a.txt");
    assert_eq!(list[0].size, Some(5));
    assert!(list[0].mod_time.is_some());
    assert!(matches!(
        mgr.list_dir(&rp("atlas_fs", "missing")).await,
        Err(AppError::NotFound(_))
    ));
    assert!(mgr
        .stat(&rp("atlas_fs", "docs/nope"))
        .await
        .unwrap()
        .is_none());
    assert!(
        mgr.stat(&rp("atlas_fs", "docs"))
            .await
            .unwrap()
            .unwrap()
            .is_dir
    );

    // Capabilities.
    let caps = mgr.fs_info("atlas_test").await.unwrap();
    assert!(caps.purge && caps.server_side_move);
    assert_eq!(caps.uses_trash, Some(false));

    // mkdir + copyfile job (remote -> remote) + stats.
    mgr.mkdir(&rp("atlas_fs", "out")).await.unwrap();
    let h = mgr
        .start_job(
            JobOp::CopyFile {
                src: Endpoint::Remote {
                    location: rp("atlas_fs", "docs/a.txt"),
                },
                dst: Endpoint::Remote {
                    location: rp("atlas_fs", "out/b.txt"),
                },
            },
            "atlas/test-1",
        )
        .await
        .unwrap();
    let js = wait_job(&*mgr, h).await;
    assert!(js.success, "{js:?}");
    assert_eq!(
        std::fs::read_to_string(root.join("out/b.txt")).unwrap(),
        "hello"
    );
    let stats = mgr.group_stats("atlas/test-1").await.unwrap();
    assert_eq!(stats.bytes, 5);
    assert_eq!(stats.errors, 0);
    mgr.delete_group_stats("atlas/test-1").await.unwrap();

    // Local endpoints: dir copy remote -> local, file move local -> remote.
    let local_out = tmp.path().join("local_out");
    let h = mgr
        .start_job(
            JobOp::CopyDir {
                src: Endpoint::Remote {
                    location: rp("atlas_fs", "docs"),
                },
                dst: Endpoint::Local {
                    path: local_out.to_string_lossy().into_owned(),
                },
            },
            "atlas/test-2",
        )
        .await
        .unwrap();
    assert!(wait_job(&*mgr, h).await.success);
    assert_eq!(
        std::fs::read_to_string(local_out.join("a.txt")).unwrap(),
        "hello"
    );
    let moved_src = tmp.path().join("up.txt");
    std::fs::write(&moved_src, "up").unwrap();
    let h = mgr
        .start_job(
            JobOp::MoveFile {
                src: Endpoint::Local {
                    path: moved_src.to_string_lossy().into_owned(),
                },
                dst: Endpoint::Remote {
                    location: rp("atlas_fs", "out/up.txt"),
                },
            },
            "atlas/test-3",
        )
        .await
        .unwrap();
    assert!(wait_job(&*mgr, h).await.success);
    assert!(!moved_src.exists());
    assert!(root.join("out/up.txt").exists());

    // A failing job reports an error rather than success.
    let h = mgr
        .start_job(
            JobOp::CopyFile {
                src: Endpoint::Remote {
                    location: rp("atlas_fs", "docs/ghost.txt"),
                },
                dst: Endpoint::Remote {
                    location: rp("atlas_fs", "out/ghost.txt"),
                },
            },
            "atlas/test-4",
        )
        .await
        .unwrap();
    let js = wait_job(&*mgr, h).await;
    assert!(!js.success && js.error.is_some(), "{js:?}");

    // Deletes; root purge is refused and nothing is removed.
    mgr.delete_file(&rp("atlas_fs", "out/b.txt")).await.unwrap();
    assert!(!root.join("out/b.txt").exists());
    assert!(matches!(
        mgr.purge(&RemotePath::root("atlas_fs").unwrap()).await,
        Err(AppError::InvalidInput(_))
    ));
    assert!(root.join("docs/a.txt").exists());
    mgr.purge(&rp("atlas_fs", "out")).await.unwrap();
    assert!(!root.join("out").exists());

    // Shutdown leaves no process behind and is idempotent.
    mgr.shutdown().await;
    assert!(!pid_alive(pid), "daemon still running after shutdown");
    mgr.shutdown().await;
    assert!(matches!(
        mgr.list_remotes().await,
        Err(AppError::RcTerminated(_))
    ));
}

#[cfg(unix)]
#[tokio::test]
async fn crashed_daemon_is_restarted_and_old_jobs_go_stale() {
    if !rclone_available() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("root");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("a.txt"), "x").unwrap();
    let conf = write_config(tmp.path(), &root);
    let mgr = RcloneManager::new(
        RcloneSettings {
            config_path: Some(conf),
            ..Default::default()
        },
        Arc::new(crate::events::NullEventSink),
    );
    assert_eq!(mgr.start().await.phase, SetupPhase::Ready);
    let old_pid = mgr.daemon_pid().unwrap();
    let h = mgr
        .start_job(
            JobOp::CopyFile {
                src: Endpoint::Remote {
                    location: rp("atlas_fs", "a.txt"),
                },
                dst: Endpoint::Remote {
                    location: rp("atlas_fs", "b.txt"),
                },
            },
            "g",
        )
        .await
        .unwrap();

    // Kill only the process we own, by pid.
    let status = std::process::Command::new("kill")
        .args(["-9", &old_pid.to_string()])
        .status()
        .unwrap();
    assert!(status.success());

    let mut restarted = false;
    for _ in 0..100 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        if mgr.status().phase == SetupPhase::Ready
            && mgr.daemon_pid().is_some_and(|p| p != old_pid)
            && mgr.list_remotes().await.is_ok()
        {
            restarted = true;
            break;
        }
    }
    assert!(restarted, "daemon was not restarted: {:?}", mgr.status());
    match mgr.job_status(h).await {
        Err(AppError::RcTerminated(_)) => {}
        other => panic!("stale handle must fail with RcTerminated, got {other:?}"),
    }
    let new_pid = mgr.daemon_pid().unwrap();
    mgr.shutdown().await;
    assert!(!pid_alive(new_pid));
}

#[tokio::test]
async fn shutdown_sets_stopped_phase_and_emits_it() {
    let events = Arc::new(RecordingEventSink::default());
    let mgr = RcloneManager::new(
        RcloneSettings {
            executable: Some("/definitely/not/rclone".into()),
            ..Default::default()
        },
        events.clone(),
    );
    mgr.start().await;
    events.take();
    mgr.shutdown().await;
    assert_eq!(mgr.status().phase, SetupPhase::Stopped);
    let emitted: Vec<SetupPhase> = events
        .take()
        .into_iter()
        .filter_map(|e| match e {
            AppEvent::SetupStatus(s) => Some(s.phase),
            _ => None,
        })
        .collect();
    assert_eq!(emitted, vec![SetupPhase::Stopped]);
}

#[tokio::test]
async fn missing_executable_reports_rclone_missing() {
    let events = Arc::new(RecordingEventSink::default());
    let mgr = RcloneManager::new(
        RcloneSettings {
            executable: Some("/definitely/not/rclone".into()),
            ..Default::default()
        },
        events,
    );
    let st = mgr.start().await;
    assert_eq!(st.phase, SetupPhase::RcloneMissing);
    assert_eq!(
        st.custom_executable.as_deref(),
        Some("/definitely/not/rclone")
    );
    assert!(st.error.is_some());
    assert!(matches!(
        mgr.list_remotes().await,
        Err(AppError::RcloneNotFound(_))
    ));
}

#[tokio::test]
async fn non_rclone_executable_is_rejected() {
    if !cfg!(unix) {
        return;
    }
    let mgr = RcloneManager::new(
        RcloneSettings {
            executable: Some("/bin/echo".into()),
            ..Default::default()
        },
        Arc::new(crate::events::NullEventSink),
    );
    let st = mgr.start().await;
    assert_eq!(st.phase, SetupPhase::Failed, "{st:?}");
}

/// An encrypted config yields `NeedsConfigPassword` without (or with a wrong)
/// password and becomes `Ready` with the right one. The fixture is a real
/// rclone-encrypted `[x] type = local` config with password `atlas-pw`.
#[tokio::test]
async fn encrypted_config_needs_password() {
    if !rclone_available() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let conf = tmp.path().join("enc.conf");
    // Fixture produced by `rclone config` (set password "atlas-pw") over a
    // config containing `[x] type = local`.
    std::fs::write(&conf, ENCRYPTED_FIXTURE).unwrap();
    let conf = conf.to_string_lossy().into_owned();
    let mgr = RcloneManager::new(
        RcloneSettings {
            config_path: Some(conf.clone()),
            ..Default::default()
        },
        Arc::new(crate::events::NullEventSink),
    );
    let st = mgr.start().await;
    assert_eq!(st.phase, SetupPhase::NeedsConfigPassword, "{st:?}");
    assert!(matches!(
        mgr.list_remotes().await,
        Err(AppError::ConfigPasswordRequired)
    ));

    let st = mgr
        .reconfigure(RcloneSettings {
            config_path: Some(conf.clone()),
            config_password: Some("wrong-password".into()),
            ..Default::default()
        })
        .await;
    assert_eq!(st.phase, SetupPhase::NeedsConfigPassword, "{st:?}");

    let st = mgr
        .reconfigure(RcloneSettings {
            config_path: Some(conf),
            config_password: Some("atlas-pw".into()),
            ..Default::default()
        })
        .await;
    assert_eq!(st.phase, SetupPhase::Ready, "{st:?}");
    let remotes = mgr.list_remotes().await.unwrap();
    assert_eq!(remotes.len(), 1);
    assert_eq!(remotes[0].name, "x");
    mgr.shutdown().await;
}

const ENCRYPTED_FIXTURE: &str = "# Encrypted rclone configuration File\n\nRCLONE_ENCRYPT_V0:\nRgUpuKi/4m34kyes5XJsQi6uRD5PzGD96AM+uMcLEFAWyoRTjdemISsgjdl1Yfhv0RHJipofc+Qj2g==\n";
