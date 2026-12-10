use std::sync::Arc;

use sqlx::SqlitePool;

use crate::error::{AppError, AppResult};
use crate::events::{CacheInvalidator, EventSink, Mutation};
use crate::models::*;
use crate::prefs::PrefsService;
use crate::rclone::RcloneApi;

pub struct DirectoryService {
    _pool: SqlitePool,
    _api: Arc<dyn RcloneApi>,
    _events: Arc<dyn EventSink>,
    _prefs: Arc<PrefsService>,
}

impl DirectoryService {
    pub fn new(
        pool: SqlitePool,
        api: Arc<dyn RcloneApi>,
        events: Arc<dyn EventSink>,
        prefs: Arc<PrefsService>,
    ) -> Arc<Self> {
        Arc::new(Self {
            _pool: pool,
            _api: api,
            _events: events,
            _prefs: prefs,
        })
    }

    /// Cache-first: returns the cached snapshot immediately if one exists
    /// (scheduling a background revalidation per TTL / `force_refresh`, whose
    /// result arrives as `directory:listing` / `directory:status` events).
    /// With no snapshot, fetches (deduplicated), persists, and returns it.
    /// Errors only when there is no snapshot and the fetch fails.
    pub async fn get_directory(
        self: &Arc<Self>,
        _location: RemotePath,
        _force_refresh: bool,
    ) -> AppResult<DirectoryListing> {
        Err(AppError::Internal("not implemented".into()))
    }

    /// Schedule a background refresh (deduplicated). Returns immediately.
    pub fn refresh(self: &Arc<Self>, _location: RemotePath) {}

    pub async fn stats(&self) -> AppResult<CacheStats> {
        Err(AppError::Internal("not implemented".into()))
    }

    /// Delete cached metadata only. Never touches remote files, bookmarks or
    /// preferences. `All` requires `confirmed: true`.
    pub async fn clear(&self, _scope: CacheClearScope) -> AppResult<()> {
        Err(AppError::Internal("not implemented".into()))
    }

    /// Whether any directory of `remote` has a snapshot.
    pub async fn has_cache(&self, _remote: &str) -> AppResult<bool> {
        Ok(false)
    }
}

#[async_trait::async_trait]
impl CacheInvalidator for DirectoryService {
    async fn apply_mutation(&self, _mutation: Mutation) {}
}
