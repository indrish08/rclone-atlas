use std::sync::Arc;

use sqlx::SqlitePool;

use crate::error::{AppError, AppResult};
use crate::events::EventSink;
use crate::models::*;
use crate::rclone::RcloneApi;

pub struct SearchService {
    _pool: SqlitePool,
    _api: Arc<dyn RcloneApi>,
    _events: Arc<dyn EventSink>,
}

impl SearchService {
    pub fn new(pool: SqlitePool, api: Arc<dyn RcloneApi>, events: Arc<dyn EventSink>) -> Arc<Self> {
        Arc::new(Self {
            _pool: pool,
            _api: api,
            _events: events,
        })
    }

    /// Search the local index only. No network access.
    pub async fn search_cached(&self, _query: CacheSearchQuery) -> AppResult<Vec<SearchResult>> {
        Err(AppError::Internal("not implemented".into()))
    }

    /// Explicit user-initiated recursive search over the remote. Streams
    /// `search:live` events; bounded concurrency; cancellable. Results are
    /// never written as complete directory snapshots. Returns the search id.
    pub async fn start_live_search(
        self: &Arc<Self>,
        _scope: SearchScope,
        _text: String,
    ) -> AppResult<String> {
        Err(AppError::Internal("not implemented".into()))
    }

    pub fn cancel_live_search(&self, _search_id: &str) {}
}
