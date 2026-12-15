//! Owns the managed `rclone rcd` child: discovery, start, supervision with
//! restart/backoff, and the [`RcloneApi`] implementation (delegating to the
//! current daemon's [`RcClient`]).

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

use super::api::*;
use super::client::RcClient;
use super::discovery;
use super::process::{self, Daemon, DaemonSpec};
use super::stale;
use crate::error::{AppError, AppResult};
use crate::events::{AppEvent, EventSink};
use crate::models::*;
use crate::redact;

/// Restart policy: at most this many (re)start attempts per window.
const MAX_RESTARTS: usize = 3;
const RESTART_WINDOW: Duration = Duration::from_secs(300);
const BACKOFF_BASE: Duration = Duration::from_secs(1);

/// Inputs for discovery and daemon start. Secrets live only in memory.
#[derive(Clone, Default)]
pub struct RcloneSettings {
    /// Custom executable; `None` = search PATH (and common install dirs).
    pub executable: Option<String>,
    /// Custom config file; `None` = rclone's default discovery.
    pub config_path: Option<String>,
    /// Encrypted-config password, held in memory only, passed to the child
    /// via the `RCLONE_CONFIG_PASS` environment variable. Never persisted.
    pub config_password: Option<String>,
    /// App data dir holding the daemon state file used to reap an orphaned
    /// daemon after a crash / SIGKILL. `None` disables recovery.
    pub state_dir: Option<PathBuf>,
}

impl std::fmt::Debug for RcloneSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RcloneSettings")
            .field("executable", &self.executable)
            .field("config_path", &self.config_path)
            .field(
                "config_password",
                &self.config_password.as_ref().map(|_| "***"),
            )
            .finish()
    }
}

/// What a (re)start of the daemon needs, resolved once by discovery.
#[derive(Clone)]
struct LaunchCtx {
    exe: PathBuf,
    config_path: Option<String>,
    config_password: Option<String>,
    state_dir: Option<PathBuf>,
}

struct Running {
    daemon: Daemon,
    client: Arc<RcClient>,
}

struct State {
    settings: RcloneSettings,
    status: SetupStatus,
    client: Option<Arc<RcClient>>,
}

struct SupervisorHandle {
    stop: oneshot::Sender<()>,
    task: JoinHandle<()>,
}

struct Shared {
    events: Arc<dyn EventSink>,
    state: Mutex<State>,
    supervisor: Mutex<Option<SupervisorHandle>>,
    instance: AtomicU64,
    pid: AtomicU32,
}

/// Owns the managed `rclone rcd` child and implements [`RcloneApi`].
/// Cheap to share as `Arc<RcloneManager>`.
pub struct RcloneManager {
    shared: Arc<Shared>,
    /// Serialises start / reconfigure / shutdown.
    lifecycle: tokio::sync::Mutex<()>,
}

fn base_status(settings: &RcloneSettings, phase: SetupPhase) -> SetupStatus {
    SetupStatus {
        phase,
        rclone: None,
        config_path: None,
        custom_executable: settings.executable.clone(),
        custom_config_path: settings.config_path.clone(),
        error: None,
    }
}

impl Shared {
    fn set_status(&self, status: SetupStatus) {
        self.state.lock().unwrap().status = status.clone();
        self.events.emit(AppEvent::SetupStatus(status));
    }

    /// Update the status in place (keeping rclone info / config path).
    fn update_status(&self, f: impl FnOnce(&mut SetupStatus)) {
        let status = {
            let mut st = self.state.lock().unwrap();
            f(&mut st.status);
            st.status.clone()
        };
        self.events.emit(AppEvent::SetupStatus(status));
    }

    fn clear_running(&self) {
        self.state.lock().unwrap().client = None;
        self.pid.store(0, Ordering::SeqCst);
    }

    /// Start a daemon and publish its client. The caller decides the phase.
    async fn launch(&self, ctx: &LaunchCtx) -> AppResult<Running> {
        let daemon = process::start_daemon(&DaemonSpec {
            exe: &ctx.exe,
            config_path: ctx.config_path.as_deref(),
            config_password: ctx.config_password.as_deref(),
            state_dir: ctx.state_dir.as_deref(),
        })
        .await?;
        let instance = self.instance.fetch_add(1, Ordering::SeqCst) + 1;
        let client = Arc::new(RcClient::new(
            daemon.base_url.clone(),
            daemon.user.clone(),
            daemon.pass.clone(),
            instance,
        ));
        self.state.lock().unwrap().client = Some(client.clone());
        self.pid.store(daemon.pid().unwrap_or(0), Ordering::SeqCst);
        Ok(Running { daemon, client })
    }
}

impl RcloneManager {
    pub fn new(settings: RcloneSettings, events: Arc<dyn EventSink>) -> Arc<Self> {
        let status = base_status(&settings, SetupPhase::Detecting);
        Arc::new(Self {
            shared: Arc::new(Shared {
                events,
                state: Mutex::new(State {
                    settings,
                    status,
                    client: None,
                }),
                supervisor: Mutex::new(None),
                instance: AtomicU64::new(0),
                pid: AtomicU32::new(0),
            }),
            lifecycle: tokio::sync::Mutex::new(()),
        })
    }

    /// Discover rclone, then start the RC daemon and wait for readiness.
    /// Emits `SetupStatus` events as phases change. Never panics.
    pub async fn start(&self) -> SetupStatus {
        let _guard = self.lifecycle.lock().await;
        self.stop_supervisor().await;
        self.start_locked().await
    }

    /// Replace settings (e.g. a new executable path or config password) and
    /// restart the daemon. In-flight jobs of the old daemon become stale.
    pub async fn reconfigure(&self, settings: RcloneSettings) -> SetupStatus {
        let _guard = self.lifecycle.lock().await;
        self.stop_supervisor().await;
        {
            let mut st = self.shared.state.lock().unwrap();
            // The state dir is wiring, not a user preference: keep it.
            let state_dir = settings.state_dir.clone().or(st.settings.state_dir.take());
            st.settings = RcloneSettings {
                state_dir,
                ..settings
            };
        }
        self.start_locked().await
    }

    pub fn status(&self) -> SetupStatus {
        self.shared.state.lock().unwrap().status.clone()
    }

    /// Process id of the daemon we own, if running (diagnostics and tests).
    pub fn daemon_pid(&self) -> Option<u32> {
        match self.shared.pid.load(Ordering::SeqCst) {
            0 => None,
            p => Some(p),
        }
    }

    /// Stop the daemon we started (`core/quit`, then kill). Idempotent.
    pub async fn shutdown(&self) {
        let _guard = self.lifecycle.lock().await;
        self.stop_supervisor().await;
        self.shared.update_status(|s| {
            s.phase = SetupPhase::Stopped;
            s.error = None;
        });
    }

    async fn stop_supervisor(&self) {
        let handle = self.shared.supervisor.lock().unwrap().take();
        if let Some(h) = handle {
            let _ = h.stop.send(());
            let mut task = h.task;
            if tokio::time::timeout(Duration::from_secs(10), &mut task)
                .await
                .is_err()
            {
                task.abort(); // drops the child (kill_on_drop)
            }
        }
        self.shared.clear_running();
    }

    async fn start_locked(&self) -> SetupStatus {
        let shared = &self.shared;
        let settings = shared.state.lock().unwrap().settings.clone();
        let mut status = base_status(&settings, SetupPhase::Detecting);
        shared.set_status(status.clone());

        let fail = |mut status: SetupStatus, phase: SetupPhase, err: AppError| {
            status.phase = phase;
            status.error = Some(err.to_dto());
            shared.set_status(status.clone());
            status
        };

        let exe = match discovery::resolve_executable(settings.executable.as_deref()) {
            Ok(p) => p,
            Err(e) => return fail(status, SetupPhase::RcloneMissing, e),
        };
        let info = match discovery::probe_version(&exe).await {
            Ok(i) => i,
            Err(e @ AppError::RcloneNotFound(_)) => {
                return fail(status, SetupPhase::RcloneMissing, e)
            }
            Err(e) => return fail(status, SetupPhase::Failed, e),
        };
        status.rclone = Some(info.clone());
        if !info.supported {
            let e = AppError::Unsupported(format!(
                "rclone {} is older than the minimum supported version {}.{}",
                info.version,
                discovery::MIN_VERSION.0,
                discovery::MIN_VERSION.1
            ));
            return fail(status, SetupPhase::Failed, e);
        }
        let custom_config = settings
            .config_path
            .as_deref()
            .filter(|s| !s.trim().is_empty());
        status.config_path = match discovery::probe_config_path(&exe, custom_config).await {
            Ok(p) => p.or_else(|| custom_config.map(str::to_string)),
            Err(_) => custom_config.map(str::to_string),
        };
        let ctx = LaunchCtx {
            exe,
            config_path: custom_config.map(str::to_string),
            config_password: settings.config_password.clone().filter(|s| !s.is_empty()),
            state_dir: settings.state_dir.clone(),
        };
        if let Some(dir) = &ctx.state_dir {
            // Our own previous daemon is already stopped (lifecycle lock held).
            stale::reap(dir).await;
        }
        if let Some(p) = &ctx.config_password {
            redact::register_secret(p);
        }

        status.phase = SetupPhase::Starting;
        shared.set_status(status.clone());

        let result = match process::check_config(
            &ctx.exe,
            ctx.config_path.as_deref(),
            ctx.config_password.as_deref(),
        )
        .await
        {
            Ok(()) => shared.launch(&ctx).await,
            Err(e) => Err(e),
        };
        match result {
            Ok(running) => {
                status.phase = SetupPhase::Ready;
                status.error = None;
                shared.set_status(status.clone());
                self.spawn_supervisor(running, ctx);
                status
            }
            Err(AppError::ConfigPasswordRequired) => fail(
                status,
                SetupPhase::NeedsConfigPassword,
                AppError::ConfigPasswordRequired,
            ),
            Err(e) => fail(status, SetupPhase::Failed, e),
        }
    }

    fn spawn_supervisor(&self, running: Running, ctx: LaunchCtx) {
        let (stop_tx, stop_rx) = oneshot::channel();
        let shared = self.shared.clone();
        let task = tokio::spawn(supervise(shared, running, ctx, stop_rx));
        *self.shared.supervisor.lock().unwrap() = Some(SupervisorHandle {
            stop: stop_tx,
            task,
        });
    }

    fn client(&self) -> AppResult<Arc<RcClient>> {
        let st = self.shared.state.lock().unwrap();
        match &st.client {
            Some(c) => Ok(c.clone()),
            None => Err(match st.status.phase {
                SetupPhase::RcloneMissing => {
                    AppError::RcloneNotFound("rclone is not installed or not found".into())
                }
                SetupPhase::NeedsConfigPassword => AppError::ConfigPasswordRequired,
                _ => AppError::RcTerminated("rclone is not running".into()),
            }),
        }
    }
}

impl Drop for RcloneManager {
    fn drop(&mut self) {
        // Ask the supervisor to stop the daemon instead of leaking it.
        if let Some(h) = self.shared.supervisor.lock().unwrap().take() {
            let _ = h.stop.send(());
        }
    }
}

/// Watches the daemon; restarts it with exponential backoff after an
/// unexpected exit (max [`MAX_RESTARTS`] per [`RESTART_WINDOW`]).
async fn supervise(
    shared: Arc<Shared>,
    mut running: Running,
    ctx: LaunchCtx,
    mut stop: oneshot::Receiver<()>,
) {
    let mut attempts: VecDeque<Instant> = VecDeque::new();
    loop {
        tokio::select! {
            _ = &mut stop => {
                running.daemon.stop(&running.client).await;
                if let Some(dir) = &ctx.state_dir {
                    stale::clear(dir);
                }
                shared.clear_running();
                return;
            }
            exit = running.daemon.wait() => {
                let tail = running.daemon.stderr_tail(6);
                tracing::warn!("rclone daemon exited unexpectedly ({:?}): {}", exit.ok(), tail);
                shared.clear_running();
                if process::mentions_config_password(&tail) {
                    shared.update_status(|s| {
                        s.phase = SetupPhase::NeedsConfigPassword;
                        s.error = Some(AppError::ConfigPasswordRequired.to_dto());
                    });
                    return;
                }
                let err = AppError::RcTerminated(format!("rclone exited unexpectedly: {tail}"));
                shared.update_status(|s| {
                    s.phase = SetupPhase::Starting;
                    s.error = Some(err.to_dto());
                });
                match restart(&shared, &ctx, &mut attempts, &mut stop, err).await {
                    Some(r) => running = r,
                    None => return,
                }
            }
        }
    }
}

/// Returns the new daemon, or `None` if stopped / gave up (status updated).
async fn restart(
    shared: &Arc<Shared>,
    ctx: &LaunchCtx,
    attempts: &mut VecDeque<Instant>,
    stop: &mut oneshot::Receiver<()>,
    mut last_err: AppError,
) -> Option<Running> {
    loop {
        let now = Instant::now();
        while attempts
            .front()
            .is_some_and(|t| now.duration_since(*t) > RESTART_WINDOW)
        {
            attempts.pop_front();
        }
        if attempts.len() >= MAX_RESTARTS {
            shared.update_status(|s| {
                s.phase = SetupPhase::Failed;
                s.error = Some(last_err.to_dto());
            });
            return None;
        }
        let backoff = BACKOFF_BASE * (1u32 << attempts.len());
        attempts.push_back(now);
        tokio::select! {
            _ = &mut *stop => return None,
            _ = tokio::time::sleep(backoff) => {}
        }
        let launched = tokio::select! {
            _ = &mut *stop => return None,
            r = shared.launch(ctx) => r,
        };
        match launched {
            Ok(r) => {
                shared.update_status(|s| {
                    s.phase = SetupPhase::Ready;
                    s.error = None;
                });
                return Some(r);
            }
            Err(AppError::ConfigPasswordRequired) => {
                shared.update_status(|s| {
                    s.phase = SetupPhase::NeedsConfigPassword;
                    s.error = Some(AppError::ConfigPasswordRequired.to_dto());
                });
                return None;
            }
            Err(e) => last_err = e,
        }
    }
}

#[async_trait]
impl RcloneApi for RcloneManager {
    async fn list_remotes(&self) -> AppResult<Vec<RemoteSummary>> {
        self.client()?.list_remotes().await
    }
    async fn fs_info(&self, remote: &str) -> AppResult<RemoteCapabilities> {
        self.client()?.fs_info(remote).await
    }
    async fn list_dir(&self, dir: &RemotePath) -> AppResult<Vec<FileEntry>> {
        self.client()?.list_dir(dir).await
    }
    async fn stat(&self, location: &RemotePath) -> AppResult<Option<FileEntry>> {
        self.client()?.stat(location).await
    }
    async fn mkdir(&self, location: &RemotePath) -> AppResult<()> {
        self.client()?.mkdir(location).await
    }
    async fn delete_file(&self, location: &RemotePath) -> AppResult<()> {
        self.client()?.delete_file(location).await
    }
    async fn purge(&self, location: &RemotePath) -> AppResult<()> {
        // Refuse the root before anything else, even with no daemon.
        if location.is_root() {
            return Err(AppError::InvalidInput(format!(
                "refusing to purge the root of remote {}",
                location.remote
            )));
        }
        self.client()?.purge(location).await
    }
    async fn start_job(&self, op: JobOp, group: &str) -> AppResult<RcJobHandle> {
        self.client()?.start_job(op, group).await
    }
    async fn job_status(&self, job: RcJobHandle) -> AppResult<RcJobStatus> {
        self.client()?.job_status(job).await
    }
    async fn stop_job(&self, job: RcJobHandle) -> AppResult<()> {
        self.client()?.stop_job(job).await
    }
    async fn group_stats(&self, group: &str) -> AppResult<RcGroupStats> {
        self.client()?.group_stats(group).await
    }
    async fn delete_group_stats(&self, group: &str) -> AppResult<()> {
        self.client()?.delete_group_stats(group).await
    }
}
