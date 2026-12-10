use std::sync::Arc;

use sqlx::SqlitePool;

use super::temp::TempFiles;
use crate::error::{AppError, AppResult};
use crate::events::{CacheInvalidator, EventSink, FileOpener};
use crate::models::*;
use crate::prefs::PrefsService;
use crate::rclone::RcloneApi;

pub struct TransferDeps {
    pub pool: SqlitePool,
    pub api: Arc<dyn RcloneApi>,
    pub events: Arc<dyn EventSink>,
    pub invalidator: Arc<dyn CacheInvalidator>,
    pub opener: Arc<dyn FileOpener>,
    pub prefs: Arc<PrefsService>,
    pub temp: Arc<TempFiles>,
}

pub struct TransferManager {
    _deps: TransferDeps,
}

impl TransferManager {
    pub fn new(deps: TransferDeps) -> Arc<Self> {
        Arc::new(Self { _deps: deps })
    }

    /// Mark jobs left non-terminal by a previous run as `Interrupted`, then
    /// start the scheduler/poller tasks.
    pub async fn init(self: &Arc<Self>) -> AppResult<()> {
        Ok(())
    }

    /// One job per source. Conflicts must already be resolved via `policy`.
    pub async fn enqueue(
        self: &Arc<Self>,
        _request: TransferRequest,
    ) -> AppResult<Vec<TransferJob>> {
        Err(AppError::Internal("not implemented".into()))
    }

    /// Destinations that already exist for `request` (uses `stat`).
    pub async fn check_conflicts(
        &self,
        _request: &TransferRequest,
    ) -> AppResult<Vec<ConflictInfo>> {
        Ok(vec![])
    }

    pub fn list(&self) -> Vec<TransferJob> {
        vec![]
    }
    pub async fn cancel(&self, _id: &str) -> AppResult<()> {
        Ok(())
    }
    /// Explicit retry of a Failed/Interrupted/Cancelled job (new job id).
    pub async fn retry(self: &Arc<Self>, _id: &str) -> AppResult<TransferJob> {
        Err(AppError::Internal("not implemented".into()))
    }
    pub async fn clear_finished(&self) -> AppResult<()> {
        Ok(())
    }
    pub async fn history(&self, _limit: u32) -> AppResult<Vec<TransferHistoryEntry>> {
        Ok(vec![])
    }
    /// Bounded rolling buffer (≈ last 120 samples).
    pub fn speed_history(&self) -> Vec<ThroughputSample> {
        vec![]
    }

    /// Download into the temp area then open with the OS default app.
    pub async fn open_remote_file(
        self: &Arc<Self>,
        _location: RemotePath,
        _confirm_dangerous: bool,
    ) -> AppResult<OpenFileResult> {
        Err(AppError::Internal("not implemented".into()))
    }

    /// Stop polling; mark running jobs Interrupted in history.
    pub async fn shutdown(&self) {}
}
