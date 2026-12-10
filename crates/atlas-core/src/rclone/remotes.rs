//! CONTRACT STUB — Worker 2. Merges configured remotes with persisted status.

use std::sync::Arc;

use sqlx::SqlitePool;

use super::api::RcloneApi;
use crate::error::{AppError, AppResult};
use crate::events::EventSink;
use crate::models::*;

pub struct RemoteService {
    _pool: SqlitePool,
    _api: Arc<dyn RcloneApi>,
    _events: Arc<dyn EventSink>,
}

impl RemoteService {
    pub fn new(pool: SqlitePool, api: Arc<dyn RcloneApi>, events: Arc<dyn EventSink>) -> Arc<Self> {
        Arc::new(Self {
            _pool: pool,
            _api: api,
            _events: events,
        })
    }

    /// Configured remotes (from rclone) merged with stored status. Emits
    /// `remotes:updated`. Falls back to stored rows when rclone is down so
    /// cached remotes stay browsable offline.
    pub async fn list(&self) -> AppResult<Vec<Remote>> {
        Err(AppError::Internal("not implemented".into()))
    }

    /// `operations/fsinfo`, memoised per remote for the daemon's lifetime.
    pub async fn capabilities(&self, _remote: &str) -> AppResult<RemoteCapabilities> {
        Err(AppError::Internal("not implemented".into()))
    }
}
