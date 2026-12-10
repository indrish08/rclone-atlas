use std::sync::Arc;

use crate::error::{AppError, AppResult};
use crate::events::CacheInvalidator;
use crate::models::*;
use crate::rclone::RcloneApi;

/// Immediate (non-queued) mutations: mkdir, rename, delete.
pub struct FileOps {
    _api: Arc<dyn RcloneApi>,
    _invalidator: Arc<dyn CacheInvalidator>,
}

impl FileOps {
    pub fn new(api: Arc<dyn RcloneApi>, invalidator: Arc<dyn CacheInvalidator>) -> Arc<Self> {
        Arc::new(Self {
            _api: api,
            _invalidator: invalidator,
        })
    }

    /// Fails with `Conflict` if `name` already exists in `parent`.
    pub async fn create_directory(
        &self,
        _parent: RemotePath,
        _name: String,
    ) -> AppResult<RemotePath> {
        Err(AppError::Internal("not implemented".into()))
    }

    /// Rename within the same parent. Fails with `Conflict` if the target exists.
    pub async fn rename(&self, _location: RemotePath, _new_name: String) -> AppResult<RemotePath> {
        Err(AppError::Internal("not implemented".into()))
    }

    /// Requires `confirmed`. Refuses any remote root. Per-item results.
    pub async fn delete(
        &self,
        _locations: Vec<RemotePath>,
        _confirmed: bool,
    ) -> AppResult<DeleteReport> {
        Err(AppError::Internal("not implemented".into()))
    }
}
