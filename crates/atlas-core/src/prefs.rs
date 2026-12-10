//! Preferences and session state stored as JSON values in the `preferences`
//! table (key → JSON, `updated_at`), cached in memory so `get()` never
//! touches the database.

use std::sync::{Arc, RwLock};

use serde::de::DeserializeOwned;
use serde::Serialize;
use sqlx::SqlitePool;

use crate::error::{AppError, AppResult};
use crate::models::{now_ms, CacheTtl, Preferences, SessionState};
use crate::redact::redact;

const KEY_PREFERENCES: &str = "preferences";
const KEY_SESSION: &str = "session";

const MIN_CONCURRENCY: u32 = 1;
const MAX_CONCURRENCY: u32 = 8;
const MIN_TTL_SECONDS: u64 = 10;
const MAX_TTL_SECONDS: u64 = 7 * 24 * 60 * 60;
pub const MIN_TEMP_LIMIT_BYTES: u64 = 100 * 1024 * 1024;

pub struct PrefsService {
    pool: SqlitePool,
    current: RwLock<Preferences>,
}

/// Check every field of `prefs`; `InvalidInput` names the offending one.
pub fn validate(prefs: &Preferences) -> AppResult<()> {
    if !(MIN_CONCURRENCY..=MAX_CONCURRENCY).contains(&prefs.transfer_concurrency) {
        return Err(AppError::InvalidInput(format!(
            "transfer concurrency must be between {MIN_CONCURRENCY} and {MAX_CONCURRENCY}"
        )));
    }
    if let CacheTtl::After { seconds } = prefs.cache_ttl {
        if !(MIN_TTL_SECONDS..=MAX_TTL_SECONDS).contains(&seconds) {
            return Err(AppError::InvalidInput(format!(
                "cache expiry must be between {MIN_TTL_SECONDS} seconds and 7 days"
            )));
        }
    }
    if prefs.temp_limit_bytes < MIN_TEMP_LIMIT_BYTES {
        return Err(AppError::InvalidInput(
            "temporary file limit must be at least 100 MiB".into(),
        ));
    }
    for (name, value) in [
        ("rclone path", &prefs.rclone_path),
        ("rclone config path", &prefs.rclone_config_path),
        ("temporary directory", &prefs.temp_dir),
    ] {
        if matches!(value, Some(v) if v.trim().is_empty()) {
            return Err(AppError::InvalidInput(format!(
                "{name} must not be empty when set"
            )));
        }
    }
    Ok(())
}

async fn read_json<T: DeserializeOwned + Default>(pool: &SqlitePool, key: &str) -> AppResult<T> {
    let raw: Option<String> = sqlx::query_scalar("SELECT value FROM preferences WHERE key = ?")
        .bind(key)
        .fetch_optional(pool)
        .await?;
    Ok(match raw {
        None => T::default(),
        Some(raw) => serde_json::from_str(&raw).unwrap_or_else(|e| {
            tracing::warn!(
                key,
                error = %redact(&e.to_string()),
                "stored value is corrupt; using defaults"
            );
            T::default()
        }),
    })
}

async fn write_json<T: Serialize>(pool: &SqlitePool, key: &str, value: &T) -> AppResult<()> {
    let json = serde_json::to_string(value).map_err(|e| AppError::Internal(e.to_string()))?;
    sqlx::query(
        "INSERT INTO preferences (key, value, updated_at) VALUES (?, ?, ?)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
    )
    .bind(key)
    .bind(json)
    .bind(now_ms())
    .execute(pool)
    .await?;
    Ok(())
}

impl PrefsService {
    /// Load preferences (defaults for missing/invalid keys). A stored value
    /// that parses but violates the bounds is also replaced by defaults.
    pub async fn load(pool: SqlitePool) -> AppResult<Arc<Self>> {
        let mut prefs: Preferences = read_json(&pool, KEY_PREFERENCES).await?;
        if let Err(e) = validate(&prefs) {
            tracing::warn!(error = %redact(&e.to_string()), "stored preferences are invalid; using defaults");
            prefs = Preferences::default();
        }
        Ok(Arc::new(Self {
            pool,
            current: RwLock::new(prefs),
        }))
    }

    /// In-memory snapshot; cheap, never blocks on the database.
    pub fn get(&self) -> Preferences {
        self.current.read().unwrap().clone()
    }

    /// Validate, persist, then update memory (memory only changes on success).
    pub async fn set(&self, prefs: Preferences) -> AppResult<Preferences> {
        validate(&prefs)?;
        write_json(&self.pool, KEY_PREFERENCES, &prefs).await?;
        *self.current.write().unwrap() = prefs.clone();
        Ok(prefs)
    }

    pub async fn session(&self) -> AppResult<SessionState> {
        read_json(&self.pool, KEY_SESSION).await
    }

    pub async fn save_session(&self, session: SessionState) -> AppResult<()> {
        write_json(&self.pool, KEY_SESSION, &session).await
    }

    /// Test helper: a service over the given pool with given prefs (not persisted).
    pub fn with_prefs(pool: SqlitePool, prefs: Preferences) -> Arc<Self> {
        Arc::new(Self {
            pool,
            current: RwLock::new(prefs),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::models::TabSession;

    async fn svc() -> (SqlitePool, Arc<PrefsService>) {
        let pool = open_in_memory().await.unwrap();
        let s = PrefsService::load(pool.clone()).await.unwrap();
        (pool, s)
    }

    #[tokio::test]
    async fn defaults_when_empty() {
        let (_, s) = svc().await;
        assert_eq!(s.get(), Preferences::default());
        assert_eq!(s.session().await.unwrap(), SessionState::default());
    }

    #[tokio::test]
    async fn set_persists_and_reloads() {
        let (pool, s) = svc().await;
        let p = Preferences {
            transfer_concurrency: 5,
            show_hidden: false,
            temp_dir: Some("/tmp/x".into()),
            cache_ttl: CacheTtl::Manual,
            ..Preferences::default()
        };
        assert_eq!(s.set(p.clone()).await.unwrap(), p);
        assert_eq!(s.get(), p);
        let again = PrefsService::load(pool).await.unwrap();
        assert_eq!(again.get(), p);
    }

    #[tokio::test]
    async fn rejects_invalid_and_keeps_old() {
        let (_, s) = svc().await;
        let base = Preferences::default();
        let bad = [
            Preferences {
                transfer_concurrency: 0,
                ..base.clone()
            },
            Preferences {
                transfer_concurrency: 9,
                ..base.clone()
            },
            Preferences {
                cache_ttl: CacheTtl::After { seconds: 9 },
                ..base.clone()
            },
            Preferences {
                cache_ttl: CacheTtl::After {
                    seconds: 7 * 86400 + 1,
                },
                ..base.clone()
            },
            Preferences {
                temp_limit_bytes: MIN_TEMP_LIMIT_BYTES - 1,
                ..base.clone()
            },
            Preferences {
                rclone_path: Some("  ".into()),
                ..base.clone()
            },
            Preferences {
                rclone_config_path: Some(String::new()),
                ..base.clone()
            },
            Preferences {
                temp_dir: Some(String::new()),
                ..base.clone()
            },
        ];
        for p in bad {
            assert!(
                matches!(s.set(p.clone()).await, Err(AppError::InvalidInput(_))),
                "{p:?}"
            );
        }
        assert_eq!(s.get(), base);
    }

    #[tokio::test]
    async fn accepts_boundaries() {
        let (_, s) = svc().await;
        for (c, ttl) in [(1, 10), (8, 7 * 86400)] {
            let p = Preferences {
                transfer_concurrency: c,
                cache_ttl: CacheTtl::After { seconds: ttl },
                temp_limit_bytes: MIN_TEMP_LIMIT_BYTES,
                ..Preferences::default()
            };
            s.set(p).await.unwrap();
        }
    }

    #[tokio::test]
    async fn corrupt_or_invalid_values_fall_back_to_defaults() {
        let pool = open_in_memory().await.unwrap();
        for raw in ["not json", r#"{"transferConcurrency":99}"#] {
            sqlx::query("INSERT OR REPLACE INTO preferences (key, value, updated_at) VALUES ('preferences', ?, 0)")
                .bind(raw)
                .execute(&pool)
                .await
                .unwrap();
            let s = PrefsService::load(pool.clone()).await.unwrap();
            assert_eq!(s.get(), Preferences::default());
        }
        sqlx::query("INSERT OR REPLACE INTO preferences (key, value, updated_at) VALUES ('session', '[1', 0)")
            .execute(&pool)
            .await
            .unwrap();
        let s = PrefsService::load(pool).await.unwrap();
        assert_eq!(s.session().await.unwrap(), SessionState::default());
    }

    #[tokio::test]
    async fn session_roundtrip() {
        let (_, s) = svc().await;
        let st = SessionState {
            tabs: vec![TabSession {
                id: "t1".into(),
                location: crate::models::RemotePath::new("gd", "a/b").unwrap(),
            }],
            active_tab_id: Some("t1".into()),
        };
        s.save_session(st.clone()).await.unwrap();
        s.save_session(st.clone()).await.unwrap();
        assert_eq!(s.session().await.unwrap(), st);
    }
}
