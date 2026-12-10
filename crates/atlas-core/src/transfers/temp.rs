use std::path::PathBuf;
use std::sync::Arc;

use crate::error::{AppError, AppResult};
use crate::models::TempUsage;

/// Application-managed temp area for opened remote files. Not a cache.
pub struct TempFiles {
    _dir: PathBuf,
    _limit_bytes: u64,
}

impl TempFiles {
    pub fn new(dir: PathBuf, limit_bytes: u64) -> Arc<Self> {
        Arc::new(Self {
            _dir: dir,
            _limit_bytes: limit_bytes,
        })
    }
    pub fn usage(&self) -> AppResult<TempUsage> {
        Err(AppError::Internal("not implemented".into()))
    }
    /// Remove files (all, or older than `max_age_hours`). Skips files that
    /// are in use (cannot be removed). Returns usage afterwards.
    pub fn clear(&self, _max_age_hours: Option<u32>) -> AppResult<TempUsage> {
        Err(AppError::Internal("not implemented".into()))
    }
}
