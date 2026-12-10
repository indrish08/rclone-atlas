//! The managed `rclone rcd` child process.
//!
//! * Bound to `127.0.0.1:<free port>`; never `--rc-no-auth`.
//! * Random credentials are passed through `RCLONE_RC_USER`/`RCLONE_RC_PASS`
//!   (environment, never argv) and registered with [`crate::redact`].
//! * The child is `kill_on_drop`, and on Windows additionally lives in a Job
//!   Object with `KILL_ON_JOB_CLOSE` so it cannot outlive the app.

use std::collections::VecDeque;
use std::path::Path;
use std::process::{ExitStatus, Output, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use rand::RngCore;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};

use super::client::RcClient;
use crate::error::{AppError, AppResult};
use crate::redact;

const READY_TIMEOUT: Duration = Duration::from_secs(10);
const STDERR_LINES: usize = 60;
const STDERR_LINE_MAX: usize = 500;
const PORT_ATTEMPTS: usize = 3;

/// Base command for any rclone invocation: argv only, no console window,
/// no prompts, no inherited RC settings that could weaken auth.
pub(crate) fn command(exe: &Path) -> Command {
    let mut cmd = Command::new(exe);
    cmd.stdin(Stdio::null()).kill_on_drop(true);
    for (k, _) in std::env::vars_os() {
        if k.to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("RCLONE_RC_")
        {
            cmd.env_remove(k);
        }
    }
    cmd.env("RCLONE_ASK_PASSWORD", "false");
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    cmd
}

/// Run to completion with a timeout, capturing stdout/stderr.
pub(crate) async fn run_capture(mut cmd: Command, timeout: Duration) -> AppResult<Output> {
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let child = cmd.spawn().map_err(spawn_error)?;
    match tokio::time::timeout(timeout, child.wait_with_output()).await {
        Ok(Ok(out)) => Ok(out),
        Ok(Err(e)) => Err(e.into()),
        Err(_) => Err(AppError::Timeout(format!(
            "rclone did not respond within {} s",
            timeout.as_secs()
        ))),
    }
}

fn spawn_error(e: std::io::Error) -> AppError {
    match e.kind() {
        std::io::ErrorKind::NotFound => {
            AppError::RcloneNotFound("the rclone executable could not be started".into())
        }
        _ => AppError::from(e),
    }
}

/// True if rclone's output says the config is encrypted and we lack (or have
/// the wrong) password.
pub(crate) fn mentions_config_password(text: &str) -> bool {
    let t = text.to_ascii_lowercase();
    t.contains("unable to decrypt configuration")
        || t.contains("couldn't decrypt configuration")
        || t.contains("rclone_config_pass")
}

/// Verify the config can be read (decrypted) before starting the daemon.
/// `rcd` itself only fails lazily, so this gives a deterministic answer.
pub(crate) async fn check_config(
    exe: &Path,
    config_path: Option<&str>,
    config_password: Option<&str>,
) -> AppResult<()> {
    let mut cmd = command(exe);
    if let Some(c) = config_path {
        cmd.arg("--config").arg(c);
    }
    if let Some(p) = config_password {
        cmd.env("RCLONE_CONFIG_PASS", p);
    }
    cmd.arg("listremotes");
    let out = run_capture(cmd, Duration::from_secs(10)).await?;
    if out.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    if mentions_config_password(&stderr) {
        return Err(AppError::ConfigPasswordRequired);
    }
    Err(AppError::InvalidConfig(redact::redact(&last_lines(
        &stderr, 5,
    ))))
}

fn last_lines(s: &str, n: usize) -> String {
    let lines: Vec<&str> = s.lines().filter(|l| !l.trim().is_empty()).collect();
    lines[lines.len().saturating_sub(n)..].join("\n")
}

/// Bounded, redacted ring buffer of the child's stderr.
#[derive(Clone, Default)]
pub(crate) struct StderrBuffer(Arc<Mutex<VecDeque<String>>>);

impl StderrBuffer {
    fn push(&self, line: &str) {
        let mut line = redact::redact(line);
        if line.len() > STDERR_LINE_MAX {
            let mut cut = STDERR_LINE_MAX;
            while !line.is_char_boundary(cut) {
                cut -= 1;
            }
            line.truncate(cut);
        }
        let mut q = self.0.lock().unwrap();
        if q.len() == STDERR_LINES {
            q.pop_front();
        }
        q.push_back(line);
    }

    /// The last `n` lines, redacted, newline-joined.
    pub(crate) fn tail(&self, n: usize) -> String {
        let q = self.0.lock().unwrap();
        let skip = q.len().saturating_sub(n);
        q.iter().skip(skip).cloned().collect::<Vec<_>>().join("\n")
    }
}

/// A running `rclone rcd` we own.
pub(crate) struct Daemon {
    child: Child,
    stderr: StderrBuffer,
    pub(crate) base_url: String,
    pub(crate) user: String,
    pub(crate) pass: String,
    #[cfg(windows)]
    _job: Option<job::JobObject>,
}

/// Inputs for [`start_daemon`].
pub(crate) struct DaemonSpec<'a> {
    pub exe: &'a Path,
    pub config_path: Option<&'a str>,
    pub config_password: Option<&'a str>,
    /// Where to record the child for crash recovery (see `stale`).
    pub state_dir: Option<&'a Path>,
}

fn random_token() -> String {
    let mut b = [0u8; 32];
    rand::rng().fill_bytes(&mut b);
    URL_SAFE_NO_PAD.encode(b)
}

async fn free_port() -> AppResult<u16> {
    let l = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
    Ok(l.local_addr()?.port())
}

/// Spawn `rclone rcd` and wait until it answers authenticated `rc/noop`.
pub(crate) async fn start_daemon(spec: &DaemonSpec<'_>) -> AppResult<Daemon> {
    let mut last_err = AppError::Internal("rclone daemon failed to start".into());
    for _ in 0..PORT_ATTEMPTS {
        match try_start(spec).await {
            Ok(d) => return Ok(d),
            Err(StartFailure::PortInUse(e)) => last_err = e,
            Err(StartFailure::Fatal(e)) => return Err(e),
        }
    }
    Err(last_err)
}

enum StartFailure {
    PortInUse(AppError),
    Fatal(AppError),
}

async fn try_start(spec: &DaemonSpec<'_>) -> Result<Daemon, StartFailure> {
    let fatal = StartFailure::Fatal;
    let port = free_port().await.map_err(fatal)?;
    let (user, pass) = (random_token(), random_token());
    // Empty credentials would silently disable rclone's RC authentication.
    if user.is_empty() || pass.is_empty() {
        return Err(StartFailure::Fatal(AppError::Internal(
            "refusing to start rclone with empty RC credentials".into(),
        )));
    }
    redact::register_secret(&user);
    redact::register_secret(&pass);
    if let Some(p) = spec.config_password {
        redact::register_secret(p);
    }

    let mut cmd = command(spec.exe);
    if let Some(c) = spec.config_path {
        cmd.arg("--config").arg(c);
    }
    cmd.arg("rcd")
        .arg("--rc-addr")
        .arg(format!("127.0.0.1:{port}"))
        // Finished jobs stay queryable long enough for slow pollers
        // (rclone's default is 60 s). Kept short (10 m, not 1 h) because
        // finished job output (possibly large listings) stays in rclone's
        // memory until expiry; nothing depends on a longer window.
        .args(["--rc-job-expire-duration", "10m"])
        .env("RCLONE_RC_USER", &user)
        .env("RCLONE_RC_PASS", &pass)
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    if let Some(p) = spec.config_password {
        cmd.env("RCLONE_CONFIG_PASS", p);
    }
    let mut child = cmd
        .spawn()
        .map_err(spawn_error)
        .map_err(StartFailure::Fatal)?;

    let stderr = StderrBuffer::default();
    if let Some(pipe) = child.stderr.take() {
        let buf = stderr.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(pipe).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                buf.push(&line);
            }
        });
    }
    if let (Some(dir), Some(pid)) = (spec.state_dir, child.id()) {
        super::stale::record(dir, pid, port);
    }
    #[cfg(windows)]
    let _job = job::JobObject::assign(&child);

    let base_url = format!("http://127.0.0.1:{port}");
    let probe = RcClient::new(base_url.clone(), user.clone(), pass.clone(), 0);
    let deadline = Instant::now() + READY_TIMEOUT;
    loop {
        if let Ok(Some(status)) = child.try_wait() {
            return Err(classify_exit(status, &stderr).await);
        }
        match probe
            .call_with_timeout("rc/noop", serde_json::json!({}), Duration::from_secs(2))
            .await
        {
            Ok(_) => break,
            Err(_) if Instant::now() < deadline => {
                tokio::time::sleep(Duration::from_millis(100)).await
            }
            Err(e) => {
                let tail = stderr.tail(5);
                return Err(StartFailure::Fatal(AppError::Timeout(format!(
                    "rclone did not become ready ({e}) {tail}"
                ))));
            }
        }
    }
    // rcd loads the config lazily and exits if it cannot be decrypted, so
    // touch it once while still in the startup path.
    if let Err(e) = probe
        .call_with_timeout(
            "config/listremotes",
            serde_json::json!({}),
            Duration::from_secs(10),
        )
        .await
    {
        // Give a dying process a moment to exit so stderr is complete.
        for _ in 0..20 {
            if let Ok(Some(status)) = child.try_wait() {
                return Err(classify_exit(status, &stderr).await);
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        return Err(StartFailure::Fatal(e));
    }
    Ok(Daemon {
        child,
        stderr,
        base_url,
        user,
        pass,
        #[cfg(windows)]
        _job,
    })
}

async fn classify_exit(status: ExitStatus, stderr: &StderrBuffer) -> StartFailure {
    // The stderr reader may still be draining the pipe.
    tokio::time::sleep(Duration::from_millis(100)).await;
    let tail = stderr.tail(8);
    if mentions_config_password(&tail) {
        return StartFailure::Fatal(AppError::ConfigPasswordRequired);
    }
    let err = AppError::RcTerminated(format!("rclone exited early ({status}): {tail}"));
    if tail.to_ascii_lowercase().contains("address already in use")
        || tail
            .to_ascii_lowercase()
            .contains("only one usage of each socket address")
    {
        StartFailure::PortInUse(err)
    } else {
        StartFailure::Fatal(err)
    }
}

impl Daemon {
    pub(crate) fn pid(&self) -> Option<u32> {
        self.child.id()
    }

    pub(crate) async fn wait(&mut self) -> std::io::Result<ExitStatus> {
        self.child.wait().await
    }

    pub(crate) fn stderr_tail(&self, n: usize) -> String {
        self.stderr.tail(n)
    }

    /// `core/quit`, wait up to 2 s, then kill. Only ever our own child.
    pub(crate) async fn stop(&mut self, client: &RcClient) {
        let _ = client
            .call_with_timeout("core/quit", serde_json::json!({}), Duration::from_secs(1))
            .await;
        if tokio::time::timeout(Duration::from_secs(2), self.child.wait())
            .await
            .is_err()
        {
            let _ = self.child.kill().await;
        }
    }
}

#[cfg(windows)]
mod job {
    //! Minimal Job Object binding (kernel32 via `extern "system"`, no extra
    //! crate). NOT compiled or run in the Linux development environment.
    use std::ffi::c_void;

    type Handle = *mut c_void;

    #[repr(C)]
    struct BasicLimit {
        per_process_user_time_limit: i64,
        per_job_user_time_limit: i64,
        limit_flags: u32,
        minimum_working_set_size: usize,
        maximum_working_set_size: usize,
        active_process_limit: u32,
        affinity: usize,
        priority_class: u32,
        scheduling_class: u32,
    }

    #[repr(C)]
    struct IoCounters {
        counters: [u64; 6],
    }

    #[repr(C)]
    struct ExtendedLimit {
        basic: BasicLimit,
        io: IoCounters,
        process_memory_limit: usize,
        job_memory_limit: usize,
        peak_process_memory_used: usize,
        peak_job_memory_used: usize,
    }

    const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x2000;
    const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS: i32 = 9;

    extern "system" {
        fn CreateJobObjectW(attrs: *mut c_void, name: *const u16) -> Handle;
        fn SetInformationJobObject(job: Handle, class: i32, info: *mut c_void, len: u32) -> i32;
        fn AssignProcessToJobObject(job: Handle, process: Handle) -> i32;
        fn CloseHandle(h: Handle) -> i32;
    }

    pub(super) struct JobObject(Handle);
    // The handle is only closed on drop and never shared.
    unsafe impl Send for JobObject {}
    unsafe impl Sync for JobObject {}

    impl JobObject {
        /// Best effort: `None` if the job could not be set up (we still
        /// have kill_on_drop and core/quit as the baseline).
        pub(super) fn assign(child: &tokio::process::Child) -> Option<Self> {
            let process = child.raw_handle()? as Handle;
            // SAFETY: plain Win32 calls with valid, owned arguments.
            unsafe {
                let job = CreateJobObjectW(std::ptr::null_mut(), std::ptr::null());
                if job.is_null() {
                    return None;
                }
                let mut info: ExtendedLimit = std::mem::zeroed();
                info.basic.limit_flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let ok = SetInformationJobObject(
                    job,
                    JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS,
                    &mut info as *mut _ as *mut c_void,
                    std::mem::size_of::<ExtendedLimit>() as u32,
                );
                if ok == 0 || AssignProcessToJobObject(job, process) == 0 {
                    CloseHandle(job);
                    return None;
                }
                Some(JobObject(job))
            }
        }
    }

    impl Drop for JobObject {
        fn drop(&mut self) {
            // SAFETY: the handle is owned by this struct.
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stderr_buffer_is_bounded_and_redacted() {
        redact::register_secret("hunter2-secret");
        let b = StderrBuffer::default();
        for i in 0..200 {
            b.push(&format!("line {i}"));
        }
        b.push("auth with hunter2-secret failed");
        b.push(&"x".repeat(5000));
        let all = b.tail(1000);
        assert!(all.lines().count() <= STDERR_LINES);
        assert!(!all.contains("hunter2-secret"));
        assert!(all.lines().all(|l| l.len() <= STDERR_LINE_MAX));
        assert!(!all.contains("line 0\n"));
    }

    #[test]
    fn detects_password_messages() {
        assert!(mentions_config_password(
            "Failed to load config file \"x\": unable to decrypt configuration and not allowed to ask for password - set RCLONE_CONFIG_PASS"
        ));
        assert!(mentions_config_password(
            "ERROR : Couldn't decrypt configuration, most likely wrong password."
        ));
        assert!(!mentions_config_password("address already in use"));
    }

    #[test]
    fn tokens_are_long_and_distinct() {
        let (a, b) = (random_token(), random_token());
        assert!(a.len() >= 43 && a != b);
        assert!(!a.contains(':'));
    }
}
