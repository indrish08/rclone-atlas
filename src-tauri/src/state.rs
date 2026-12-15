//! Service wiring. [`AppState::wire`] has no Tauri dependency so it can be
//! exercised in tests with a fake rclone; the Tauri-specific pieces
//! ([`TauriEventSink`], [`TauriOpener`]) live at the bottom.

use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use atlas_core::cache::{BookmarkStore, DirectoryService, SearchService};
use atlas_core::events::{AppEvent, CacheInvalidator, EventSink, FileOpener};
use atlas_core::models::{Preferences, SetupPhase, SetupStatus};
use atlas_core::prefs::PrefsService;
use atlas_core::rclone::{RcloneApi, RcloneManager, RcloneSettings, RemoteService};
use atlas_core::redact::{redact, register_secret};
use atlas_core::transfers::{FileOps, TempFiles, TransferDeps, TransferManager};
use atlas_core::{AppError, AppResult};
use sqlx::SqlitePool;
use tauri::{AppHandle, Emitter};

/// Upper bound for stopping transfers and the rclone daemon on exit.
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(3);

/// Every service except the rclone process manager.
pub struct Services {
    pub remotes: Arc<RemoteService>,
    pub directory: Arc<DirectoryService>,
    pub search: Arc<SearchService>,
    pub bookmarks: Arc<BookmarkStore>,
    pub transfers: Arc<TransferManager>,
    pub file_ops: Arc<FileOps>,
    pub temp: Arc<TempFiles>,
    pub prefs: Arc<PrefsService>,
}

/// Rclone settings derived from preferences (no password yet).
pub fn initial_rclone_settings(prefs: &Preferences) -> RcloneSettings {
    RcloneSettings {
        executable: prefs.rclone_path.clone(),
        config_path: prefs.rclone_config_path.clone(),
        config_password: None,
        state_dir: None,
    }
}

/// Managed Tauri state, shared by all commands.
pub struct AppState {
    pub rclone: Arc<RcloneManager>,
    services: Services,
    /// Encrypted-config password. Memory only: never persisted, logged or
    /// sent over IPC. Re-applied when rclone is reconfigured so changing the
    /// rclone path does not lock the user out again.
    config_password: Mutex<Option<String>>,
    shutdown_done: tokio::sync::Mutex<bool>,
    /// Set once the one-time post-setup work has run.
    init_done: AtomicBool,
    sync: Arc<SetupSync>,
    /// Temp directory used when preferences do not name one.
    default_temp_dir: PathBuf,
}

async fn list_remotes(remotes: &RemoteService) {
    if let Err(e) = remotes.list().await {
        tracing::warn!(error = %redact(&e.to_string()), "remote list failed");
    }
}

impl Deref for AppState {
    type Target = Services;
    fn deref(&self) -> &Services {
        &self.services
    }
}

impl AppState {
    /// Build every service. `api` is normally the manager itself, a fake in
    /// tests. `temp_dir` is the directory used when preferences do not name one.
    pub fn wire(
        rclone: Arc<RcloneManager>,
        api: Arc<dyn RcloneApi>,
        pool: SqlitePool,
        prefs: Arc<PrefsService>,
        sync: Arc<SetupSync>,
        opener: Arc<dyn FileOpener>,
        default_temp_dir: PathBuf,
    ) -> Arc<Self> {
        let events: Arc<dyn EventSink> = sync.clone();
        let p = prefs.get();
        let temp_dir = p
            .temp_dir
            .map(PathBuf::from)
            .unwrap_or_else(|| default_temp_dir.clone());
        let temp = TempFiles::new(temp_dir, p.temp_limit_bytes);
        let directory =
            DirectoryService::new(pool.clone(), api.clone(), events.clone(), prefs.clone());
        let invalidator: Arc<dyn CacheInvalidator> = directory.clone();
        let transfers = TransferManager::new(TransferDeps {
            pool: pool.clone(),
            api: api.clone(),
            events: events.clone(),
            invalidator: invalidator.clone(),
            opener,
            prefs: prefs.clone(),
            temp: temp.clone(),
        });
        let remotes = RemoteService::new(pool.clone(), api.clone(), events.clone());
        sync.bind(remotes.clone());
        sync.apply(&rclone.status());
        let services = Services {
            remotes,
            search: SearchService::new(pool.clone(), api.clone(), events),
            bookmarks: BookmarkStore::new(pool),
            file_ops: FileOps::new(api, invalidator),
            directory,
            transfers,
            temp,
            prefs,
        };
        Arc::new(Self {
            rclone,
            services,
            config_password: Mutex::new(None),
            shutdown_done: tokio::sync::Mutex::new(false),
            init_done: AtomicBool::new(false),
            sync,
            default_temp_dir,
        })
    }

    fn settings(&self, prefs: &Preferences) -> RcloneSettings {
        let mut s = initial_rclone_settings(prefs);
        s.config_password = self.config_password.lock().unwrap().clone();
        s
    }

    /// Non-blocking startup work. No directory refreshes or recursive scans
    /// happen here.
    pub async fn startup(&self) {
        let status = self.rclone.start().await;
        self.remotes_sync(&status);
        self.after_status(&status).await;
    }

    /// Work that follows a (re)configuration of rclone. When rclone is Ready
    /// the remotes are listed every time (emitting `remotes:updated`); the
    /// one-time parts (transfer init, temp cleanup) run exactly once per
    /// process, whether or not rclone was ready at that point.
    pub async fn after_status(&self, status: &SetupStatus) {
        if status.phase == SetupPhase::Ready {
            // Skipped when SetupSync already listed for this Ready transition
            // (manager-driven restarts emit Ready before this runs).
            if !self.sync.take_listed_credit().await {
                list_remotes(&self.remotes).await;
            }
        } else {
            tracing::info!(phase = ?status.phase, "rclone is not ready");
        }
        if self.init_done.swap(true, Ordering::SeqCst) {
            return;
        }
        let prefs = self.prefs.get();
        if let Err(e) = self.transfers.init().await {
            tracing::warn!(error = %redact(&e.to_string()), "transfer manager init failed");
        }
        if prefs.temp_max_age_hours > 0 {
            if let Err(e) = self.temp.clear(Some(prefs.temp_max_age_hours)) {
                tracing::warn!(error = %redact(&e.to_string()), "temp cleanup failed");
            }
        }
    }

    /// Re-run discovery and restart the daemon with the current preferences.
    pub async fn restart_rclone(&self) -> SetupStatus {
        let prefs = self.prefs.get();
        let status = self.rclone.reconfigure(self.settings(&prefs)).await;
        self.remotes_sync(&status);
        self.after_status(&status).await;
        status
    }

    fn remotes_sync(&self, status: &SetupStatus) {
        self.remotes.set_config_identity(status.config_path.clone());
        if status.phase == SetupPhase::Ready {
            self.remotes.clear_capabilities();
        }
    }

    /// Supply the encrypted-config password (kept in memory only) and restart.
    pub async fn unlock_config(&self, password: String) -> AppResult<SetupStatus> {
        if password.is_empty() {
            return Err(AppError::InvalidInput("password must not be empty".into()));
        }
        register_secret(&password);
        *self.config_password.lock().unwrap() = Some(password);
        Ok(self.restart_rclone().await)
    }

    /// Persist new preferences and apply side effects. Rclone path changes
    /// restart rclone. Temp directory / limit changes apply immediately; an
    /// invalid temp directory is rejected before anything is saved.
    pub async fn apply_preferences(&self, new: Preferences) -> AppResult<Preferences> {
        let old = self.prefs.get();
        // Reject an unusable temp directory before anything is saved.
        let new_dir = new
            .temp_dir
            .as_ref()
            .map(PathBuf::from)
            .unwrap_or_else(|| self.default_temp_dir.clone());
        if new.temp_dir != old.temp_dir {
            atlas_core::prefs::validate(&new)?;
            TempFiles::check_dir(&new_dir)?;
        }
        let saved = self.prefs.set(new).await?;
        if saved.rclone_path != old.rclone_path
            || saved.rclone_config_path != old.rclone_config_path
        {
            let status = self.restart_rclone().await;
            tracing::info!(phase = ?status.phase, "rclone restarted after preference change");
        }
        self.temp.set_limit_bytes(saved.temp_limit_bytes);
        if saved.temp_dir != old.temp_dir {
            self.temp.set_dir(new_dir)?;
        }
        Ok(saved)
    }

    /// Persist one rclone path preference, then restart rclone with it.
    pub async fn update_rclone_prefs(
        &self,
        change: impl FnOnce(&mut Preferences),
    ) -> AppResult<SetupStatus> {
        let mut p = self.prefs.get();
        change(&mut p);
        self.prefs.set(p).await?;
        Ok(self.restart_rclone().await)
    }

    /// Stop transfers then the rclone daemon, bounded by [`SHUTDOWN_TIMEOUT`].
    /// Idempotent.
    pub async fn shutdown(&self) {
        // A concurrent caller (e.g. the Exit handler racing a signal-driven
        // shutdown) waits here until the first finishes, so the process never
        // exits while the daemon is still being stopped.
        let mut done = self.shutdown_done.lock().await;
        if *done {
            return;
        }
        *done = true;
        let work = async {
            self.transfers.shutdown().await;
            self.rclone.shutdown().await;
        };
        if tokio::time::timeout(SHUTDOWN_TIMEOUT, work).await.is_err() {
            tracing::warn!("shutdown timed out; forcing the rclone daemon to stop");
            self.rclone.shutdown().await;
        }
    }
}

/// Forwards core events to the webview.
pub struct TauriEventSink(pub AppHandle);

impl EventSink for TauriEventSink {
    fn emit(&self, event: AppEvent) {
        if let Err(e) = self.0.emit(event.name(), event.payload()) {
            tracing::warn!(event = event.name(), error = %redact(&e.to_string()), "emit failed");
        }
    }
}

/// Hands files to the OS default handler. Never executes anything itself.
pub struct TauriOpener(pub AppHandle);

impl FileOpener for TauriOpener {
    fn open_path(&self, path: &Path) -> AppResult<()> {
        use tauri_plugin_opener::OpenerExt;
        self.0
            .opener()
            .open_path(path.to_string_lossy().into_owned(), None::<&str>)
            .map_err(|e| AppError::TempFile(redact(&e.to_string())))
    }
}

/// Event sink wrapper that keeps [`RemoteService`] in step with rclone
/// restarts the manager performs on its own (supervisor): on every
/// `setup:status` it records the config identity and, once Ready, clears
/// memoised capabilities. Created before the manager, bound after wiring.
pub struct SetupSync {
    inner: Arc<dyn EventSink>,
    remotes: OnceLock<Arc<RemoteService>>,
    last_ready: AtomicBool,
    /// True when a listing triggered by entering Ready has completed and
    /// `after_status` has not yet consumed it. The async mutex serialises the
    /// listing task and `after_status`, so a manager-driven restart lists once.
    listed: Arc<tokio::sync::Mutex<bool>>,
}

impl SetupSync {
    pub fn new(inner: Arc<dyn EventSink>) -> Arc<Self> {
        Arc::new(Self {
            inner,
            remotes: OnceLock::new(),
            last_ready: AtomicBool::new(false),
            listed: Arc::new(tokio::sync::Mutex::new(false)),
        })
    }

    /// Consume the "already listed for this Ready" credit (waits for an
    /// in-flight listing).
    async fn take_listed_credit(&self) -> bool {
        std::mem::take(&mut *self.listed.lock().await)
    }

    fn bind(&self, remotes: Arc<RemoteService>) {
        let _ = self.remotes.set(remotes);
    }

    fn apply(&self, status: &SetupStatus) {
        let Some(r) = self.remotes.get() else { return };
        r.set_config_identity(status.config_path.clone());
        let ready = status.phase == SetupPhase::Ready;
        // Clear on entering Ready (a restart passes through other phases).
        if ready && !self.last_ready.swap(true, Ordering::SeqCst) {
            r.clear_capabilities();
            // The supervisor restarts rcd on its own after a crash; nobody
            // else re-lists remotes then, so do it here.
            if let Ok(handle) = tokio::runtime::Handle::try_current() {
                let (listed, remotes) = (self.listed.clone(), r.clone());
                handle.spawn(async move {
                    let mut done = listed.lock().await;
                    list_remotes(&remotes).await;
                    *done = true;
                });
            }
        } else if !ready {
            self.last_ready.store(false, Ordering::SeqCst);
        }
    }
}

impl EventSink for SetupSync {
    fn emit(&self, event: AppEvent) {
        if let AppEvent::SetupStatus(s) = &event {
            self.apply(s);
        }
        self.inner.emit(event);
    }
}
