//! Merges configured remotes (from rclone) with persisted status.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use sqlx::SqlitePool;

use super::api::RcloneApi;
use crate::db;
use crate::error::{AppError, AppResult, ErrorDto, ErrorKind};
use crate::events::{AppEvent, EventSink};
use crate::models::*;
use crate::redact;

/// Capabilities are cached per remote for at most this long, and dropped
/// explicitly by [`RemoteService::clear_capabilities`] (call it whenever the
/// RC daemon restarts, i.e. on `SetupStatus` transitions to `Ready`).
const CAPABILITY_TTL: Duration = Duration::from_secs(600);

pub struct RemoteService {
    pool: SqlitePool,
    api: Arc<dyn RcloneApi>,
    events: Arc<dyn EventSink>,
    config_identity: Mutex<Option<String>>,
    capabilities: Mutex<HashMap<String, (Instant, RemoteCapabilities)>>,
}

impl RemoteService {
    pub fn new(pool: SqlitePool, api: Arc<dyn RcloneApi>, events: Arc<dyn EventSink>) -> Arc<Self> {
        Arc::new(Self {
            pool,
            api,
            events,
            config_identity: Mutex::new(None),
            capabilities: Mutex::new(HashMap::new()),
        })
    }

    /// Record the effective rclone config path (`SetupStatus.config_path`) as
    /// the identity stored next to each remote's backend type.
    pub fn set_config_identity(&self, identity: Option<String>) {
        *self.config_identity.lock().unwrap() = identity;
    }

    /// Forget memoised capabilities (the daemon restarted or the config changed).
    pub fn clear_capabilities(&self) {
        self.capabilities.lock().unwrap().clear();
    }

    /// Configured remotes (from rclone) merged with stored status. Emits
    /// `remotes:updated`. Falls back to stored rows when rclone is down so
    /// cached remotes stay browsable offline.
    pub async fn list(&self) -> AppResult<Vec<Remote>> {
        let rows = db::remote_rows(&self.pool).await?;
        let cached: HashSet<i64> = sqlx::query_scalar(
            "SELECT DISTINCT remote_id FROM directories WHERE last_success_at IS NOT NULL",
        )
        .fetch_all(&self.pool)
        .await?
        .into_iter()
        .collect();

        let remotes = match self.api.list_remotes().await {
            Ok(configured) => {
                let identity = self.config_identity.lock().unwrap().clone();
                let by_name: HashMap<&str, &db::RemoteRow> =
                    rows.iter().map(|r| (r.name.as_str(), r)).collect();
                let mut out = Vec::with_capacity(configured.len());
                for summary in &configured {
                    db::set_remote_backend_type(
                        &self.pool,
                        &summary.name,
                        summary.backend_type.as_deref(),
                        identity.as_deref(),
                    )
                    .await?;
                    let row = by_name.get(summary.name.as_str()).copied();
                    out.push(Remote {
                        name: summary.name.clone(),
                        backend_type: summary.backend_type.clone(),
                        status: row.map_or(RemoteStatus::Unknown, |r| status_of(&r.availability)),
                        last_success_at: row.and_then(|r| r.last_success_at),
                        last_error: row.and_then(error_of),
                        has_cache: row.is_some_and(|r| cached.contains(&r.id)),
                        capabilities: self.memoised(&summary.name),
                    });
                }
                out
            }
            Err(e) if is_unavailable(&e) => rows
                .iter()
                .map(|r| Remote {
                    name: r.name.clone(),
                    backend_type: r.backend_type.clone(),
                    status: RemoteStatus::Offline,
                    last_success_at: r.last_success_at,
                    last_error: None,
                    has_cache: cached.contains(&r.id),
                    capabilities: self.memoised(&r.name),
                })
                .collect(),
            Err(e) => return Err(e),
        };
        self.events.emit(AppEvent::RemotesUpdated(remotes.clone()));
        Ok(remotes)
    }

    /// `operations/fsinfo`, memoised per remote for the daemon's lifetime.
    pub async fn capabilities(&self, remote: &str) -> AppResult<RemoteCapabilities> {
        validate_remote_name(remote)?;
        if let Some(c) = self.memoised(remote) {
            return Ok(c);
        }
        let caps = self.api.fs_info(remote).await?;
        self.capabilities
            .lock()
            .unwrap()
            .insert(remote.to_string(), (Instant::now(), caps.clone()));
        Ok(caps)
    }

    fn memoised(&self, remote: &str) -> Option<RemoteCapabilities> {
        let mut m = self.capabilities.lock().unwrap();
        match m.get(remote) {
            Some((at, c)) if at.elapsed() < CAPABILITY_TTL => Some(c.clone()),
            Some(_) => {
                m.remove(remote);
                None
            }
            None => None,
        }
    }
}

/// Errors meaning "rclone itself can't be reached right now".
fn is_unavailable(e: &AppError) -> bool {
    matches!(
        e,
        AppError::RcloneNotFound(_)
            | AppError::ConfigPasswordRequired
            | AppError::RcTerminated(_)
            | AppError::Timeout(_)
    )
}

/// Remotes known to the database with their stored status, without asking
/// rclone (so no capabilities). Used to refresh the sidebar when a directory
/// listing changes a remote's health.
pub async fn stored_remotes(pool: &SqlitePool) -> AppResult<Vec<Remote>> {
    let rows = db::remote_rows(pool).await?;
    let cached: HashSet<i64> = sqlx::query_scalar(
        "SELECT DISTINCT remote_id FROM directories WHERE last_success_at IS NOT NULL",
    )
    .fetch_all(pool)
    .await?
    .into_iter()
    .collect();
    Ok(rows
        .iter()
        .map(|r| Remote {
            name: r.name.clone(),
            backend_type: r.backend_type.clone(),
            status: status_of(&r.availability),
            last_success_at: r.last_success_at,
            last_error: error_of(r),
            has_cache: cached.contains(&r.id),
            capabilities: None,
        })
        .collect())
}

fn status_of(availability: &str) -> RemoteStatus {
    match availability {
        "online" => RemoteStatus::Online,
        "offline" => RemoteStatus::Offline,
        "error" => RemoteStatus::Error,
        _ => RemoteStatus::Unknown,
    }
}

fn error_of(row: &db::RemoteRow) -> Option<ErrorDto> {
    row.last_error.as_ref().map(|m| ErrorDto {
        kind: ErrorKind::RemoteUnavailable,
        message: redact::redact(m),
        retryable: true,
        retry_after_ms: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::RecordingEventSink;
    use crate::rclone::{RcloneManager, RcloneSettings};
    use crate::testing::FakeRclone;

    async fn pool() -> SqlitePool {
        db::open_in_memory().await.unwrap()
    }

    #[tokio::test]
    async fn merges_configured_remotes_with_stored_status() {
        let pool = pool().await;
        let fake = Arc::new(FakeRclone::new());
        fake.add_remote("gd");
        fake.add_remote("new");
        db::record_remote_access(&pool, "gd", 1000, true, None)
            .await
            .unwrap();
        db::record_remote_access(&pool, "gone", 5, false, Some("password=hunter2 failed"))
            .await
            .unwrap();
        let rid = db::remote_id(&pool, "gd").await.unwrap().unwrap();
        sqlx::query("INSERT INTO directories (remote_id, path, last_success_at, refresh_status) VALUES (?, '', 1000, 'ok')")
            .bind(rid)
            .execute(&pool)
            .await
            .unwrap();
        let events = Arc::new(RecordingEventSink::default());
        let svc = RemoteService::new(pool.clone(), fake, events.clone());
        svc.set_config_identity(Some("/c/rclone.conf".into()));

        let list = svc.list().await.unwrap();
        let names: Vec<_> = list.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(
            names,
            ["gd", "new"],
            "removed remotes are not listed while rclone is up"
        );
        let gd = &list[0];
        assert_eq!(gd.status, RemoteStatus::Online);
        assert_eq!(gd.last_success_at, Some(1000));
        assert!(gd.has_cache);
        assert_eq!(gd.backend_type.as_deref(), Some("local"));
        let new = &list[1];
        assert_eq!((new.status, new.has_cache), (RemoteStatus::Unknown, false));

        let rows = db::remote_rows(&pool).await.unwrap();
        let row = rows.iter().find(|r| r.name == "new").unwrap();
        assert_eq!(row.backend_type.as_deref(), Some("local"));
        let ident: Option<String> =
            sqlx::query_scalar("SELECT config_identity FROM remotes WHERE name='new'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(ident.as_deref(), Some("/c/rclone.conf"));
        assert!(matches!(events.take().last(), Some(AppEvent::RemotesUpdated(r)) if r.len() == 2));
    }

    #[tokio::test]
    async fn offline_fallback_returns_stored_rows() {
        let pool = pool().await;
        db::record_remote_access(&pool, "gd", 1000, true, None)
            .await
            .unwrap();
        db::set_remote_backend_type(&pool, "gd", Some("drive"), None)
            .await
            .unwrap();
        let rid = db::remote_id(&pool, "gd").await.unwrap().unwrap();
        sqlx::query("INSERT INTO directories (remote_id, path, last_success_at, refresh_status) VALUES (?, 'a', 1, 'ok')")
            .bind(rid)
            .execute(&pool)
            .await
            .unwrap();
        // A manager that was never started: every call fails as unavailable.
        let mgr = RcloneManager::new(
            RcloneSettings::default(),
            Arc::new(crate::events::NullEventSink),
        );
        let events = Arc::new(RecordingEventSink::default());
        let svc = RemoteService::new(pool, mgr, events.clone());
        let list = svc.list().await.unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].status, RemoteStatus::Offline);
        assert_eq!(list[0].backend_type.as_deref(), Some("drive"));
        assert_eq!(list[0].last_success_at, Some(1000));
        assert!(list[0].has_cache);
        assert_eq!(events.take().len(), 1);
    }

    #[tokio::test]
    async fn stored_error_is_redacted() {
        let pool = pool().await;
        let fake = Arc::new(FakeRclone::new());
        fake.add_remote("gone");
        db::record_remote_access(&pool, "gone", 5, false, Some("password=hunter2 failed"))
            .await
            .unwrap();
        let svc = RemoteService::new(pool, fake, Arc::new(crate::events::NullEventSink));
        let list = svc.list().await.unwrap();
        assert_eq!(list[0].status, RemoteStatus::Error);
        assert!(!list[0]
            .last_error
            .as_ref()
            .unwrap()
            .message
            .contains("hunter2"));
    }

    #[tokio::test]
    async fn capabilities_are_memoised_until_cleared() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        struct Counting(AtomicUsize, FakeRclone);
        #[async_trait::async_trait]
        impl RcloneApi for Counting {
            async fn list_remotes(&self) -> AppResult<Vec<crate::rclone::RemoteSummary>> {
                self.1.list_remotes().await
            }
            async fn fs_info(&self, r: &str) -> AppResult<RemoteCapabilities> {
                self.0.fetch_add(1, Ordering::SeqCst);
                self.1.fs_info(r).await
            }
            async fn list_dir(&self, d: &RemotePath) -> AppResult<Vec<FileEntry>> {
                self.1.list_dir(d).await
            }
            async fn stat(&self, l: &RemotePath) -> AppResult<Option<FileEntry>> {
                self.1.stat(l).await
            }
            async fn mkdir(&self, l: &RemotePath) -> AppResult<()> {
                self.1.mkdir(l).await
            }
            async fn delete_file(&self, l: &RemotePath) -> AppResult<()> {
                self.1.delete_file(l).await
            }
            async fn purge(&self, l: &RemotePath) -> AppResult<()> {
                self.1.purge(l).await
            }
            async fn start_job(
                &self,
                o: crate::rclone::JobOp,
                g: &str,
            ) -> AppResult<crate::rclone::RcJobHandle> {
                self.1.start_job(o, g).await
            }
            async fn job_status(
                &self,
                j: crate::rclone::RcJobHandle,
            ) -> AppResult<crate::rclone::RcJobStatus> {
                self.1.job_status(j).await
            }
            async fn stop_job(&self, j: crate::rclone::RcJobHandle) -> AppResult<()> {
                self.1.stop_job(j).await
            }
            async fn group_stats(&self, g: &str) -> AppResult<crate::rclone::RcGroupStats> {
                self.1.group_stats(g).await
            }
            async fn delete_group_stats(&self, g: &str) -> AppResult<()> {
                self.1.delete_group_stats(g).await
            }
        }
        let fake = FakeRclone::new();
        fake.add_remote("gd");
        let api = Arc::new(Counting(AtomicUsize::new(0), fake));
        let svc = RemoteService::new(
            pool().await,
            api.clone(),
            Arc::new(crate::events::NullEventSink),
        );
        svc.capabilities("gd").await.unwrap();
        svc.capabilities("gd").await.unwrap();
        assert_eq!(api.0.load(Ordering::SeqCst), 1);
        // Errors are not memoised.
        assert!(svc.capabilities("nope").await.is_err());
        assert!(svc.capabilities("nope").await.is_err());
        assert_eq!(api.0.load(Ordering::SeqCst), 3);
        // list() exposes memoised capabilities.
        let list = svc.list().await.unwrap();
        assert!(list[0].capabilities.is_some());
        svc.clear_capabilities();
        svc.capabilities("gd").await.unwrap();
        assert_eq!(api.0.load(Ordering::SeqCst), 4);
        assert!(svc.capabilities("bad:name").await.is_err());
    }
}
