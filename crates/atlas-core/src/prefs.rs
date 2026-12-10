//! CONTRACT STUB — Worker 1 implements. Preferences and session state stored
//! as JSON values in the `preferences` table, cached in memory.

use std::sync::{Arc, RwLock};

use sqlx::SqlitePool;

use crate::error::AppResult;
use crate::models::{Preferences, SessionState};

pub struct PrefsService {
    _pool: SqlitePool,
    current: RwLock<Preferences>,
}

impl PrefsService {
    /// Load preferences (defaults for missing/invalid keys).
    pub async fn load(pool: SqlitePool) -> AppResult<Arc<Self>> {
        Ok(Arc::new(Self {
            _pool: pool,
            current: RwLock::new(Preferences::default()),
        }))
    }

    /// In-memory snapshot; cheap, never blocks on the database.
    pub fn get(&self) -> Preferences {
        self.current.read().unwrap().clone()
    }

    /// Validate (e.g. concurrency 1..=8, TTL bounds), persist, update memory.
    pub async fn set(&self, prefs: Preferences) -> AppResult<Preferences> {
        *self.current.write().unwrap() = prefs.clone();
        Ok(prefs)
    }

    pub async fn session(&self) -> AppResult<SessionState> {
        Ok(SessionState::default())
    }

    pub async fn save_session(&self, _session: SessionState) -> AppResult<()> {
        Ok(())
    }

    /// Test helper: a service over an in-memory DB with given prefs.
    pub fn with_prefs(pool: SqlitePool, prefs: Preferences) -> Arc<Self> {
        Arc::new(Self {
            _pool: pool,
            current: RwLock::new(prefs),
        })
    }
}
