//! CONTRACT STUB — Worker 2 replaces the bodies; keep the public signatures.

use std::sync::Arc;

use async_trait::async_trait;

use super::api::*;
use crate::error::{AppError, AppResult};
use crate::events::EventSink;
use crate::models::*;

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

/// Owns the managed `rclone rcd` child and implements [`RcloneApi`].
/// Cheap to share as `Arc<RcloneManager>`.
pub struct RcloneManager {
    _events: Arc<dyn EventSink>,
}

impl RcloneManager {
    pub fn new(_settings: RcloneSettings, events: Arc<dyn EventSink>) -> Arc<Self> {
        Arc::new(Self { _events: events })
    }

    /// Discover rclone, then start the RC daemon and wait for readiness.
    /// Emits `SetupStatus` events as phases change. Never panics.
    pub async fn start(&self) -> SetupStatus {
        self.status()
    }

    /// Replace settings (e.g. a new executable path or config password) and
    /// restart the daemon. In-flight jobs of the old daemon become stale.
    pub async fn reconfigure(&self, _settings: RcloneSettings) -> SetupStatus {
        self.status()
    }

    pub fn status(&self) -> SetupStatus {
        SetupStatus {
            phase: SetupPhase::Detecting,
            rclone: None,
            config_path: None,
            custom_executable: None,
            custom_config_path: None,
            error: None,
        }
    }

    /// Stop the daemon we started (`core/quit`, then kill). Idempotent.
    pub async fn shutdown(&self) {}
}

fn ni<T>() -> AppResult<T> {
    Err(AppError::Internal("not implemented".into()))
}

#[async_trait]
impl RcloneApi for RcloneManager {
    async fn list_remotes(&self) -> AppResult<Vec<RemoteSummary>> {
        ni()
    }
    async fn fs_info(&self, _remote: &str) -> AppResult<RemoteCapabilities> {
        ni()
    }
    async fn list_dir(&self, _dir: &RemotePath) -> AppResult<Vec<FileEntry>> {
        ni()
    }
    async fn stat(&self, _location: &RemotePath) -> AppResult<Option<FileEntry>> {
        ni()
    }
    async fn mkdir(&self, _location: &RemotePath) -> AppResult<()> {
        ni()
    }
    async fn delete_file(&self, _location: &RemotePath) -> AppResult<()> {
        ni()
    }
    async fn purge(&self, _location: &RemotePath) -> AppResult<()> {
        ni()
    }
    async fn start_job(&self, _op: JobOp, _group: &str) -> AppResult<RcJobHandle> {
        ni()
    }
    async fn job_status(&self, _job: RcJobHandle) -> AppResult<RcJobStatus> {
        ni()
    }
    async fn stop_job(&self, _job: RcJobHandle) -> AppResult<()> {
        ni()
    }
    async fn group_stats(&self, _group: &str) -> AppResult<RcGroupStats> {
        ni()
    }
    async fn delete_group_stats(&self, _group: &str) -> AppResult<()> {
        ni()
    }
}
