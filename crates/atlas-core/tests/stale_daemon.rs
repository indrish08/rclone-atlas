//! Crash recovery: a daemon orphaned by a SIGKILLed app is reaped by the next
//! manager start, and an unrelated `rclone rcd` is left alone. Linux only
//! (identity verification reads /proc). Real rclone, temp dirs and an
//! explicit temp `--config` only; skips when rclone is not installed.
#![cfg(target_os = "linux")]

mod support;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use atlas_core::events::NullEventSink;
use atlas_core::models::SetupPhase;
use atlas_core::rclone::{RcloneManager, RcloneSettings};
use support::real_rcd::rclone_path;

extern "C" {
    fn kill(pid: i32, sig: i32) -> i32;
}

fn alive(pid: u32) -> bool {
    // Zombies (unreaped orphans) count as dead.
    match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Ok(s) => s
            .rsplit(')')
            .next()
            .is_some_and(|r| !r.trim_start().starts_with('Z')),
        Err(_) => false,
    }
}

fn settings(rclone: &Path, conf: &Path, state: &Path) -> RcloneSettings {
    RcloneSettings {
        executable: Some(rclone.display().to_string()),
        config_path: Some(conf.display().to_string()),
        state_dir: Some(state.to_path_buf()),
        ..Default::default()
    }
}

/// Runs in a child process (re-exec of this test binary), never on its own:
/// starts a manager, reports the daemon pid, then idles until SIGKILLed.
#[tokio::test(flavor = "multi_thread")]
async fn crash_helper() {
    let Ok(dir) = std::env::var("ATLAS_STALE_HELPER_DIR") else {
        return;
    };
    let dir = PathBuf::from(dir);
    let rclone = PathBuf::from(std::env::var("ATLAS_STALE_HELPER_RCLONE").unwrap());
    let mgr = RcloneManager::new(
        settings(&rclone, &dir.join("rclone.conf"), &dir.join("state")),
        Arc::new(NullEventSink),
    );
    let st = mgr.start().await;
    assert_eq!(st.phase, SetupPhase::Ready);
    std::fs::write(dir.join("pid"), mgr.daemon_pid().unwrap().to_string()).unwrap();
    tokio::time::sleep(Duration::from_secs(120)).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn second_manager_reaps_orphan_but_not_unrelated_rcd() {
    let Some(rclone) = rclone_path() else {
        eprintln!("SKIPPED: rclone executable not found");
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let conf = tmp.path().join("rclone.conf");
    std::fs::write(&conf, "[lt]\ntype = alias\nremote = /tmp\n").unwrap();
    let state = tmp.path().join("state");

    // "App" process that will be SIGKILLed without any shutdown path.
    let mut app = Command::new(std::env::current_exe().unwrap())
        .args(["crash_helper", "--exact", "--nocapture"])
        .env("ATLAS_STALE_HELPER_DIR", tmp.path())
        .env("ATLAS_STALE_HELPER_RCLONE", &rclone)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let pid_file = tmp.path().join("pid");
    for _ in 0..200 {
        if pid_file.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let orphan: u32 = std::fs::read_to_string(&pid_file)
        .expect("helper did not start a daemon")
        .parse()
        .unwrap();
    assert!(alive(orphan));
    assert!(state.join("rcd-state.json").exists());

    // Unrelated rclone rcd on another port (no auth, temp config).
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let mut bystander = Command::new(&rclone)
        .args([
            "rcd",
            "--rc-no-auth",
            "--rc-addr",
            &format!("127.0.0.1:{port}"),
        ])
        .arg("--config")
        .arg(&conf)
        .env("RCLONE_CONFIG", &conf)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();

    // Crash the app.
    unsafe { kill(app.id() as i32, 9) };
    let _ = app.wait();
    assert!(alive(orphan), "daemon should be orphaned, not dead");

    let mgr = RcloneManager::new(settings(&rclone, &conf, &state), Arc::new(NullEventSink));
    let st = mgr.start().await;
    assert_eq!(st.phase, SetupPhase::Ready, "{st:?}");
    let new_pid = mgr.daemon_pid().unwrap();

    let reaped = !alive(orphan);
    let bystander_alive = alive(bystander.id());
    let new_alive = alive(new_pid);

    mgr.shutdown().await;
    let state_file_after_shutdown = state.join("rcd-state.json").exists();
    let _ = bystander.kill();
    let _ = bystander.wait();

    assert!(reaped, "stale daemon {orphan} was not reaped");
    assert_ne!(orphan, new_pid);
    assert!(new_alive);
    assert!(bystander_alive, "unrelated rclone rcd must not be killed");
    assert!(
        !state_file_after_shutdown,
        "clean shutdown removes the state file"
    );
}
