//! Crash / SIGKILL recovery for the managed `rclone rcd`.
//!
//! If the app dies without running its shutdown path, the daemon is orphaned
//! and keeps holding its RC port and credentials. At spawn we record
//! `{pid, port, start_time}` in a small state file in the app data dir; the
//! next manager start reaps the daemon only when it is provably the one we
//! recorded: same pid, same process start time (guards against pid reuse)
//! and a command line of `rclone ... rcd --rc-addr 127.0.0.1:<port>`.
//!
//! Verification reads `/proc`, so it is Linux only. On other platforms
//! (macOS, Windows) nothing is recorded and nothing is ever killed: the
//! orphan is a documented, unverified limitation there.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

const FILE_NAME: &str = "rcd-state.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct StateRecord {
    pub pid: u32,
    pub port: u16,
    /// Field 22 of `/proc/<pid>/stat` (clock ticks since boot).
    pub start_time: u64,
}

fn file(dir: &Path) -> PathBuf {
    dir.join(FILE_NAME)
}

/// Parse the start time (field 22) and state (field 3) from a
/// `/proc/<pid>/stat` line. `comm` may contain spaces and parentheses, so
/// fields are counted after the LAST `)`.
pub(crate) fn parse_stat(stat: &str) -> Option<(char, u64)> {
    let rest = &stat[stat.rfind(')')? + 1..];
    let mut it = rest.split_whitespace();
    let state = it.next()?.chars().next()?; // field 3
    let start = it.nth(18)?; // field 22 (3 + 19)
    Some((state, start.parse().ok()?))
}

/// Does this NUL-separated command line look like our daemon on `port`?
pub(crate) fn cmdline_matches(cmdline: &[u8], port: u16) -> bool {
    let args: Vec<&[u8]> = cmdline
        .split(|b| *b == 0)
        .filter(|a| !a.is_empty())
        .collect();
    let Some(argv0) = args.first() else {
        return false;
    };
    let base = argv0.rsplit(|b| *b == b'/').next().unwrap_or(argv0);
    if !base.starts_with(b"rclone") {
        return false;
    }
    let addr = format!("127.0.0.1:{port}");
    args.iter().any(|a| *a == b"rcd")
        && args
            .windows(2)
            .any(|w| w[0] == b"--rc-addr" && w[1] == addr.as_bytes())
}

/// Pure identity check over the data read from `/proc`.
pub(crate) fn is_ours(rec: &StateRecord, stat: &str, cmdline: &[u8]) -> bool {
    match parse_stat(stat) {
        // Zombies (state Z) are already dead; nothing to kill.
        Some((state, start)) => {
            state != 'Z' && start == rec.start_time && cmdline_matches(cmdline, rec.port)
        }
        None => false,
    }
}

#[cfg(target_os = "linux")]
fn read_proc(pid: u32) -> Option<(String, Vec<u8>)> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let cmdline = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    Some((stat, cmdline))
}

#[cfg(target_os = "linux")]
fn start_time_of(pid: u32) -> Option<u64> {
    let (stat, _) = read_proc(pid)?;
    parse_stat(&stat).map(|(_, t)| t)
}

#[cfg(target_os = "linux")]
fn verified(rec: &StateRecord) -> bool {
    read_proc(rec.pid).is_some_and(|(stat, cmd)| is_ours(rec, &stat, &cmd))
}

#[cfg(unix)]
mod sys {
    extern "C" {
        pub fn kill(pid: i32, sig: i32) -> i32;
    }
    pub const SIGTERM: i32 = 15;
    pub const SIGKILL: i32 = 9;
}

/// Record the daemon we just spawned. Best effort; Linux only.
pub(crate) fn record(dir: &Path, pid: u32, port: u16) {
    #[cfg(target_os = "linux")]
    {
        let Some(start_time) = start_time_of(pid) else {
            return;
        };
        let rec = StateRecord {
            pid,
            port,
            start_time,
        };
        let Ok(json) = serde_json::to_vec(&rec) else {
            return;
        };
        let _ = std::fs::create_dir_all(dir);
        let tmp = dir.join(format!("{FILE_NAME}.tmp"));
        if std::fs::write(&tmp, json).is_ok() && std::fs::rename(&tmp, file(dir)).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = (dir, pid, port);
}

/// Remove the state file (clean shutdown).
pub(crate) fn clear(dir: &Path) {
    let _ = std::fs::remove_file(file(dir));
}

/// Terminate a leftover daemon from a previous run, if provably ours, then
/// delete the state file. Returns `true` if a process was signalled.
pub(crate) async fn reap(dir: &Path) -> bool {
    let path = file(dir);
    let Ok(bytes) = std::fs::read(&path) else {
        return false;
    };
    let _ = std::fs::remove_file(&path);
    let Ok(rec) = serde_json::from_slice::<StateRecord>(&bytes) else {
        return false;
    };
    #[cfg(all(unix, target_os = "linux"))]
    {
        // pid 0/1 or out of range would signal groups / init: never.
        if rec.pid <= 1 || rec.pid > i32::MAX as u32 || !verified(&rec) {
            return false;
        }
        tracing::warn!(
            pid = rec.pid,
            "terminating orphaned rclone daemon from a previous run"
        );
        // SAFETY: plain libc kill(2) on a pid we just verified.
        unsafe { sys::kill(rec.pid as i32, sys::SIGTERM) };
        for i in 0..40 {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            if !verified(&rec) {
                return true;
            }
            if i == 29 {
                // Still ours and still alive after 3 s: force it.
                unsafe { sys::kill(rec.pid as i32, sys::SIGKILL) };
            }
        }
        true
    }
    #[cfg(not(all(unix, target_os = "linux")))]
    {
        let _ = rec;
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // comm contains spaces and a ')' to exercise the parser.
    const STAT: &str = "4242 (rclone (x) y) S 1 4242 4242 0 -1 4194560 100 0 0 0 1 2 0 0 20 0 9 0 \
                        987654 1000000 500 18446744073709551615 1 1 0 0 0 0 0 0 0 0 0 0 17 0 0 0 0";

    fn rec() -> StateRecord {
        StateRecord {
            pid: 4242,
            port: 5572,
            start_time: 987654,
        }
    }

    const CMD: &[u8] = b"/usr/bin/rclone\0--config\0/x/rclone.conf\0rcd\0--rc-addr\x00127.0.0.1:5572\0--rc-job-expire-duration\x0010m\0";

    #[test]
    fn parses_start_time_and_state() {
        assert_eq!(parse_stat(STAT), Some(('S', 987654)));
        assert_eq!(parse_stat("garbage"), None);
        assert_eq!(parse_stat("1 (a) S 1 2"), None);
    }

    #[test]
    fn matching_process_is_ours() {
        assert!(is_ours(&rec(), STAT, CMD));
    }

    #[test]
    fn start_time_mismatch_is_not_ours() {
        let mut r = rec();
        r.start_time += 1;
        assert!(!is_ours(&r, STAT, CMD));
    }

    #[test]
    fn cmdline_mismatches_are_not_ours() {
        let r = rec();
        // different port
        assert!(!is_ours(
            &r,
            STAT,
            b"rclone\0rcd\0--rc-addr\x00127.0.0.1:9999\0"
        ));
        // not rclone
        assert!(!is_ours(
            &r,
            STAT,
            b"python\0rcd\0--rc-addr\x00127.0.0.1:5572\0"
        ));
        // rclone but not rcd
        assert!(!is_ours(
            &r,
            STAT,
            b"rclone\0ls\0--rc-addr\x00127.0.0.1:5572\0"
        ));
        // addr not adjacent to the flag / wrong host
        assert!(!is_ours(
            &r,
            STAT,
            b"rclone\0rcd\0--rc-addr\x000.0.0.0:5572\0"
        ));
        // empty (zombie / gone)
        assert!(!is_ours(&r, STAT, b""));
    }

    #[test]
    fn zombie_is_not_ours() {
        let z = STAT.replacen(") S ", ") Z ", 1);
        assert!(!is_ours(&rec(), &z, CMD));
    }

    #[tokio::test]
    async fn pid_mismatch_does_not_kill_and_file_is_removed() {
        let dir = tempfile::tempdir().unwrap();
        // Our own test process: alive, but not an rclone rcd.
        let rec = StateRecord {
            pid: std::process::id(),
            port: 5572,
            start_time: 1,
        };
        std::fs::write(file(dir.path()), serde_json::to_vec(&rec).unwrap()).unwrap();
        assert!(!reap(dir.path()).await);
        assert!(!file(dir.path()).exists());
        // Corrupt file: ignored and removed.
        std::fs::write(file(dir.path()), b"not json").unwrap();
        assert!(!reap(dir.path()).await);
        assert!(!file(dir.path()).exists());
    }
}
