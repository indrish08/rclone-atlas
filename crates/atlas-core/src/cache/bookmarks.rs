use std::sync::Arc;

use sqlx::SqlitePool;

use crate::error::{AppError, AppResult};
use crate::models::*;

pub struct BookmarkStore {
    _pool: SqlitePool,
}

impl BookmarkStore {
    pub fn new(pool: SqlitePool) -> Arc<Self> {
        Arc::new(Self { _pool: pool })
    }
    pub async fn list(&self) -> AppResult<Vec<Bookmark>> {
        Ok(vec![])
    }
    /// Appends at the end. Adding an existing location returns the existing bookmark.
    pub async fn add(&self, _location: RemotePath, _name: String) -> AppResult<Bookmark> {
        Err(AppError::Internal("not implemented".into()))
    }
    pub async fn rename(&self, _id: i64, _name: String) -> AppResult<()> {
        Ok(())
    }
    pub async fn remove(&self, _id: i64) -> AppResult<()> {
        Ok(())
    }
    /// `ids` is the complete new order.
    pub async fn reorder(&self, _ids: Vec<i64>) -> AppResult<()> {
        Ok(())
    }
}
