//! SQLite connection pool and the shared `remotes` table helpers.
//! Schema lives in `migrations/` (owned by Worker 3).

use std::path::Path;
use std::str::FromStr;
use std::time::Duration;

use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};
use sqlx::SqlitePool;

use crate::error::AppResult;
use crate::models::Timestamp;

pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

/// Open (creating if needed) the database at `path`, enable WAL, a busy
/// timeout and foreign keys, and run migrations.
pub async fn open(path: &Path) -> AppResult<SqlitePool> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let opts = SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Normal)
        .busy_timeout(Duration::from_secs(5))
        .foreign_keys(true);
    connect(opts, 4).await
}

/// In-memory database for tests (single connection so it is shared).
pub async fn open_in_memory() -> AppResult<SqlitePool> {
    let opts = SqliteConnectOptions::from_str("sqlite::memory:")?.foreign_keys(true);
    connect(opts, 1).await
}

async fn connect(opts: SqliteConnectOptions, max: u32) -> AppResult<SqlitePool> {
    let pool = SqlitePoolOptions::new()
        .max_connections(max)
        .connect_with(opts)
        .await?;
    MIGRATOR.run(&pool).await?;
    Ok(pool)
}

/// Get or create the internal id for a remote name.
pub async fn ensure_remote(pool: &SqlitePool, name: &str) -> AppResult<i64> {
    sqlx::query("INSERT INTO remotes (name) VALUES (?) ON CONFLICT(name) DO NOTHING")
        .bind(name)
        .execute(pool)
        .await?;
    let id: i64 = sqlx::query_scalar("SELECT id FROM remotes WHERE name = ?")
        .bind(name)
        .fetch_one(pool)
        .await?;
    Ok(id)
}

/// Look up a remote id without creating it.
pub async fn remote_id(pool: &SqlitePool, name: &str) -> AppResult<Option<i64>> {
    Ok(sqlx::query_scalar("SELECT id FROM remotes WHERE name = ?")
        .bind(name)
        .fetch_optional(pool)
        .await?)
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct RemoteRow {
    pub id: i64,
    pub name: String,
    pub backend_type: Option<String>,
    pub last_accessed_at: Option<Timestamp>,
    pub last_success_at: Option<Timestamp>,
    pub availability: String,
    pub last_error: Option<String>,
}

pub async fn remote_rows(pool: &SqlitePool) -> AppResult<Vec<RemoteRow>> {
    Ok(sqlx::query_as::<_, RemoteRow>(
        "SELECT id, name, backend_type, last_accessed_at, last_success_at, availability, last_error FROM remotes ORDER BY name",
    )
    .fetch_all(pool)
    .await?)
}

/// Record the outcome of talking to a remote. `error` must already be redacted.
pub async fn record_remote_access(
    pool: &SqlitePool,
    name: &str,
    at: Timestamp,
    ok: bool,
    error: Option<&str>,
) -> AppResult<()> {
    let id = ensure_remote(pool, name).await?;
    if ok {
        sqlx::query("UPDATE remotes SET last_accessed_at = ?, last_success_at = ?, availability = 'online', last_error = NULL WHERE id = ?")
            .bind(at).bind(at).bind(id).execute(pool).await?;
    } else {
        sqlx::query("UPDATE remotes SET last_accessed_at = ?, availability = 'error', last_error = ? WHERE id = ?")
            .bind(at).bind(error).bind(id).execute(pool).await?;
    }
    Ok(())
}

pub async fn set_remote_backend_type(
    pool: &SqlitePool,
    name: &str,
    backend_type: Option<&str>,
    config_identity: Option<&str>,
) -> AppResult<()> {
    let id = ensure_remote(pool, name).await?;
    sqlx::query("UPDATE remotes SET backend_type = ?, config_identity = ? WHERE id = ?")
        .bind(backend_type)
        .bind(config_identity)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn migrates_and_tracks_remotes() {
        let pool = open_in_memory().await.unwrap();
        let a = ensure_remote(&pool, "gd").await.unwrap();
        assert_eq!(a, ensure_remote(&pool, "gd").await.unwrap());
        record_remote_access(&pool, "gd", 10, true, None)
            .await
            .unwrap();
        let rows = remote_rows(&pool).await.unwrap();
        assert_eq!(rows[0].availability, "online");
        assert_eq!(rows[0].last_success_at, Some(10));
    }

    #[tokio::test]
    async fn file_db_uses_wal() {
        let dir = tempfile::tempdir().unwrap();
        let pool = open(&dir.path().join("a.db")).await.unwrap();
        let mode: String = sqlx::query_scalar("PRAGMA journal_mode")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(mode, "wal");
    }
}
