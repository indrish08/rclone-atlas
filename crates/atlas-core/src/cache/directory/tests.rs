use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use super::*;
use crate::cache::BookmarkStore;
use crate::events::RecordingEventSink;
use crate::rclone::{JobOp, RcGroupStats, RcJobHandle, RcJobStatus, RemoteSummary};
use crate::testing::FakeRclone;

/// Wraps `FakeRclone` so the listing is captured *before* the delay (like a
/// real server answering a request that is slow to arrive), and tracks the
/// peak number of concurrent `list_dir` calls.
struct Probe {
    inner: Arc<FakeRclone>,
    delay_ms: AtomicU64,
    cur: AtomicUsize,
    max: AtomicUsize,
}

impl Probe {
    fn new(inner: Arc<FakeRclone>, delay_ms: u64) -> Arc<Self> {
        Arc::new(Self {
            inner,
            delay_ms: AtomicU64::new(delay_ms),
            cur: AtomicUsize::new(0),
            max: AtomicUsize::new(0),
        })
    }
}

#[async_trait::async_trait]
impl RcloneApi for Probe {
    async fn list_remotes(&self) -> AppResult<Vec<RemoteSummary>> {
        self.inner.list_remotes().await
    }
    async fn fs_info(&self, remote: &str) -> AppResult<RemoteCapabilities> {
        self.inner.fs_info(remote).await
    }
    async fn list_dir(&self, dir: &RemotePath) -> AppResult<Vec<FileEntry>> {
        let now = self.cur.fetch_add(1, Ordering::SeqCst) + 1;
        self.max.fetch_max(now, Ordering::SeqCst);
        let r = self.inner.list_dir(dir).await;
        tokio::time::sleep(Duration::from_millis(self.delay_ms.load(Ordering::SeqCst))).await;
        self.cur.fetch_sub(1, Ordering::SeqCst);
        r
    }
    async fn stat(&self, l: &RemotePath) -> AppResult<Option<FileEntry>> {
        self.inner.stat(l).await
    }
    async fn mkdir(&self, l: &RemotePath) -> AppResult<()> {
        self.inner.mkdir(l).await
    }
    async fn delete_file(&self, l: &RemotePath) -> AppResult<()> {
        self.inner.delete_file(l).await
    }
    async fn purge(&self, l: &RemotePath) -> AppResult<()> {
        self.inner.purge(l).await
    }
    async fn start_job(&self, op: JobOp, group: &str) -> AppResult<RcJobHandle> {
        self.inner.start_job(op, group).await
    }
    async fn job_status(&self, j: RcJobHandle) -> AppResult<RcJobStatus> {
        self.inner.job_status(j).await
    }
    async fn stop_job(&self, j: RcJobHandle) -> AppResult<()> {
        self.inner.stop_job(j).await
    }
    async fn group_stats(&self, g: &str) -> AppResult<RcGroupStats> {
        self.inner.group_stats(g).await
    }
    async fn delete_group_stats(&self, g: &str) -> AppResult<()> {
        self.inner.delete_group_stats(g).await
    }
}

struct Env {
    pool: SqlitePool,
    fake: Arc<FakeRclone>,
    probe: Arc<Probe>,
    events: Arc<RecordingEventSink>,
    svc: Arc<DirectoryService>,
}

fn fast_cfg() -> RefreshConfig {
    RefreshConfig {
        background_concurrency: 4,
        backoff: Backoff {
            base_ms: 5,
            max_attempts: 3,
            max_retry_after_ms: 20,
        },
    }
}

async fn env_with(ttl: CacheTtl, delay_ms: u64, cfg: RefreshConfig) -> Env {
    let pool = db::open_in_memory().await.unwrap();
    let fake = Arc::new(FakeRclone::new());
    fake.add_remote("gd");
    let probe = Probe::new(fake.clone(), delay_ms);
    let events = Arc::new(RecordingEventSink::default());
    let prefs = PrefsService::with_prefs(
        pool.clone(),
        Preferences {
            cache_ttl: ttl,
            ..Default::default()
        },
    );
    let svc =
        DirectoryService::with_config(pool.clone(), probe.clone(), events.clone(), prefs, cfg);
    Env {
        pool,
        fake,
        probe,
        events,
        svc,
    }
}

async fn env(ttl: CacheTtl) -> Env {
    env_with(ttl, 0, fast_cfg()).await
}

fn loc(p: &str) -> RemotePath {
    RemotePath::new("gd", p).unwrap()
}

fn names(l: &DirectoryListing) -> Vec<&str> {
    l.entries.iter().map(|e| e.name.as_str()).collect()
}

async fn age_snapshot(pool: &SqlitePool, path: &str, by_ms: i64) {
    sqlx::query("UPDATE directories SET last_success_at = last_success_at - ? WHERE path = ?")
        .bind(by_ms)
        .bind(path)
        .execute(pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn first_open_fetches_persists_and_emits() {
    let e = env(CacheTtl::After { seconds: 900 }).await;
    e.fake.add_file("gd", "a.txt", 3);
    e.fake.add_dir("gd", "docs");
    let l = e.svc.get_directory(loc(""), false).await.unwrap();
    assert_eq!(l.state, CacheState::Fresh);
    assert_eq!(names(&l), ["docs", "a.txt"]);
    assert_eq!(l.generation, 1);
    assert!(l.last_refreshed_at.is_some());
    assert!(e.svc.has_cache("gd").await.unwrap());
    assert!(!e.svc.has_cache("other").await.unwrap());
    assert!(
        matches!(e.events.take().as_slice(), [AppEvent::RemotesUpdated(_), AppEvent::DirectoryListing(x)] if x.entries.len() == 2)
    );
    // Second open is served from the cache with no rclone traffic.
    let l = e.svc.get_directory(loc(""), false).await.unwrap();
    assert_eq!(l.state, CacheState::Fresh);
    e.svc.wait_idle().await;
    assert_eq!(e.fake.list_count(&loc("")), 1);
    let rows = db::remote_rows(&e.pool).await.unwrap();
    assert_eq!(rows[0].availability, "online");
}

#[tokio::test]
async fn empty_directory_is_indexed_but_missing_is_an_error() {
    let e = env(CacheTtl::After { seconds: 900 }).await;
    e.fake.add_dir("gd", "empty");
    let l = e.svc.get_directory(loc("empty"), false).await.unwrap();
    assert!(l.entries.is_empty());
    assert_eq!(l.state, CacheState::Fresh);
    assert!(l.last_refreshed_at.is_some());
    // Cached empty directory is served as a snapshot (not re-fetched).
    e.svc.get_directory(loc("empty"), false).await.unwrap();
    e.svc.wait_idle().await;
    assert_eq!(e.fake.list_count(&loc("empty")), 1);

    // Never listed + fetch fails => error, and the directory stays "not indexed".
    let err = e
        .svc
        .get_directory(loc("missing"), false)
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::NotFound(_)));
    assert!(store::read_snapshot(&e.pool, &loc("missing"))
        .await
        .unwrap()
        .is_none());
    let row = store::dir_row(&e.pool, &loc("missing"))
        .await
        .unwrap()
        .unwrap();
    assert!(row.failed() && !row.has_snapshot());
}

#[tokio::test]
async fn ttl_after_fresh_then_stale_revalidates() {
    let e = env(CacheTtl::After { seconds: 60 }).await;
    e.fake.add_file("gd", "a", 1);
    e.svc.get_directory(loc(""), false).await.unwrap();
    assert_eq!(
        e.svc.get_directory(loc(""), false).await.unwrap().state,
        CacheState::Fresh
    );
    e.svc.wait_idle().await;
    assert_eq!(e.fake.list_count(&loc("")), 1);

    age_snapshot(&e.pool, "", 120_000).await;
    e.fake.add_file("gd", "b", 1);
    e.events.take();
    let l = e.svc.get_directory(loc(""), false).await.unwrap();
    assert_eq!(l.state, CacheState::Refreshing);
    assert_eq!(names(&l), ["a"], "stale snapshot is returned immediately");
    e.svc.wait_idle().await;
    assert_eq!(e.fake.list_count(&loc("")), 2);
    let evs = e.events.take();
    assert!(matches!(&evs[0], AppEvent::DirectoryStatus(s) if s.state == CacheState::Refreshing));
    assert!(
        matches!(&evs[1], AppEvent::DirectoryListing(x) if x.entries.len() == 2 && x.state == CacheState::Fresh && x.generation == 2)
    );
}

#[tokio::test]
async fn ttl_always_and_manual() {
    let e = env(CacheTtl::Always).await;
    e.fake.add_file("gd", "a", 1);
    e.svc.get_directory(loc(""), false).await.unwrap();
    assert_eq!(
        e.svc.get_directory(loc(""), false).await.unwrap().state,
        CacheState::Refreshing
    );
    e.svc.wait_idle().await;
    assert_eq!(e.fake.list_count(&loc("")), 2);

    let e = env(CacheTtl::Manual).await;
    e.fake.add_file("gd", "a", 1);
    e.svc.get_directory(loc(""), false).await.unwrap();
    age_snapshot(&e.pool, "", 10 * 24 * 3600 * 1000).await;
    // Never revalidated automatically, however old; reported Stale.
    let l = e.svc.get_directory(loc(""), false).await.unwrap();
    assert_eq!(l.state, CacheState::Stale);
    e.svc.wait_idle().await;
    assert_eq!(e.fake.list_count(&loc("")), 1);
    // Explicit refresh works.
    let l = e.svc.get_directory(loc(""), true).await.unwrap();
    assert_eq!(l.state, CacheState::Refreshing);
    e.svc.wait_idle().await;
    assert_eq!(e.fake.list_count(&loc("")), 2);
    assert_eq!(
        e.svc.get_directory(loc(""), false).await.unwrap().state,
        CacheState::Fresh
    );
}

#[tokio::test]
async fn unchanged_refresh_emits_status_not_listing() {
    let e = env(CacheTtl::Manual).await;
    e.fake.add_file("gd", "a", 1);
    e.svc.get_directory(loc(""), false).await.unwrap();
    e.events.take();
    e.svc.get_directory(loc(""), true).await.unwrap();
    e.svc.wait_idle().await;
    let evs = e.events.take();
    assert_eq!(evs.len(), 2);
    assert!(
        matches!(&evs[1], AppEvent::DirectoryStatus(s) if s.state == CacheState::Fresh && s.generation == 2)
    );
}

#[tokio::test]
async fn failed_refresh_preserves_snapshot_and_reports_state() {
    let e = env(CacheTtl::Manual).await;
    e.fake.add_file("gd", "a", 1);
    let first = e.svc.get_directory(loc(""), false).await.unwrap();
    e.events.take();
    e.fake
        .fail_list(&loc(""), Some(AppError::PermissionDenied("denied".into())));
    let l = e.svc.get_directory(loc(""), true).await.unwrap();
    assert_eq!(l.state, CacheState::Refreshing);
    e.svc.wait_idle().await;
    assert_eq!(e.fake.list_count(&loc("")), 2, "non-retryable fails fast");
    let evs = e.events.take();
    assert!(matches!(&evs[1], AppEvent::DirectoryStatus(s)
        if s.state == CacheState::RefreshFailed && s.error.as_ref().unwrap().kind == ErrorKind::PermissionDenied));
    // Snapshot intact, last_success_at untouched, failure visible.
    let l = e.svc.get_directory(loc(""), false).await.unwrap();
    assert_eq!(l.state, CacheState::RefreshFailed);
    assert_eq!(names(&l), ["a"]);
    assert_eq!(l.last_refreshed_at, first.last_refreshed_at);
    assert!(l.last_attempt_at >= l.last_refreshed_at);
    assert_eq!(l.generation, 1);
    assert_eq!(l.error.unwrap().kind, ErrorKind::PermissionDenied);
    // Recovery.
    e.fake.fail_list(&loc(""), None);
    e.svc.get_directory(loc(""), true).await.unwrap();
    e.svc.wait_idle().await;
    let l = e.svc.get_directory(loc(""), false).await.unwrap();
    assert_eq!((l.state, l.generation), (CacheState::Fresh, 2));
    assert!(l.error.is_none());
}

fn remote_updates(evs: &[AppEvent]) -> Vec<&Vec<Remote>> {
    evs.iter()
        .filter_map(|ev| match ev {
            AppEvent::RemotesUpdated(r) => Some(r),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn remote_status_change_emits_remotes_updated_only_on_change() {
    let e = env(CacheTtl::Manual).await;
    e.fake.add_file("gd", "a", 1);
    // First success: unknown -> online.
    e.svc.get_directory(loc(""), false).await.unwrap();
    let evs = e.events.take();
    let ups = remote_updates(&evs);
    assert_eq!(ups.len(), 1);
    assert_eq!(ups[0][0].status, RemoteStatus::Online);
    // Another successful refresh: no change, no event.
    e.svc.get_directory(loc(""), true).await.unwrap();
    e.svc.wait_idle().await;
    assert!(remote_updates(&e.events.take()).is_empty());
    // online -> error.
    e.fake
        .fail_list(&loc(""), Some(AppError::AuthFailed("expired".into())));
    e.svc.get_directory(loc(""), true).await.unwrap();
    e.svc.wait_idle().await;
    let evs = e.events.take();
    let ups = remote_updates(&evs);
    assert_eq!(ups.len(), 1);
    assert_eq!(ups[0][0].status, RemoteStatus::Error);
    assert!(ups[0][0].last_error.is_some());
    // error -> online.
    e.fake.fail_list(&loc(""), None);
    e.svc.get_directory(loc(""), true).await.unwrap();
    e.svc.wait_idle().await;
    let evs = e.events.take();
    let ups = remote_updates(&evs);
    assert_eq!(ups.len(), 1);
    assert_eq!(ups[0][0].status, RemoteStatus::Online);
}

#[tokio::test]
async fn unreachable_remote_reports_offline_cached_and_retries_with_backoff() {
    let e = env(CacheTtl::Manual).await;
    e.fake.add_file("gd", "a", 1);
    e.svc.get_directory(loc(""), false).await.unwrap();
    e.events.take();
    e.fake
        .fail_list(&loc(""), Some(AppError::RemoteUnavailable("down".into())));
    e.svc.get_directory(loc(""), true).await.unwrap();
    e.svc.wait_idle().await;
    assert_eq!(
        e.fake.list_count(&loc("")),
        1 + 3,
        "3 attempts for a transient error"
    );
    let evs = e.events.take();
    assert!(evs.iter().any(
        |ev| matches!(ev, AppEvent::DirectoryStatus(s) if s.state == CacheState::OfflineCached)
    ));
    let l = e.svc.get_directory(loc(""), false).await.unwrap();
    assert_eq!(l.state, CacheState::OfflineCached);
    assert_eq!(names(&l), ["a"]);
    let rows = db::remote_rows(&e.pool).await.unwrap();
    assert_eq!(rows[0].availability, "error");
    assert!(rows[0].last_error.as_deref().unwrap().contains("down"));
}

#[tokio::test]
async fn transient_error_then_success_and_rate_limit_hint() {
    let e = env(CacheTtl::Manual).await;
    e.fake.add_file("gd", "a", 1);
    e.fake.fail_list(
        &loc(""),
        Some(AppError::RateLimited {
            message: "slow down".into(),
            retry_after_ms: Some(10),
        }),
    );
    let fake = e.fake.clone();
    let heal = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(15)).await;
        fake.fail_list(&RemotePath::root("gd").unwrap(), None);
    });
    let l = e.svc.get_directory(loc(""), false).await.unwrap();
    heal.await.unwrap();
    assert_eq!(names(&l), ["a"]);
    assert!(e.fake.list_count(&loc("")) >= 2);
}

#[tokio::test]
async fn concurrent_requests_share_one_listing() {
    let e = env_with(CacheTtl::Manual, 100, fast_cfg()).await;
    e.fake.add_file("gd", "a", 1);
    let mut hs = vec![];
    for _ in 0..10 {
        let svc = e.svc.clone();
        hs.push(tokio::spawn(async move {
            svc.get_directory(loc(""), false).await
        }));
    }
    for h in hs {
        let l = h.await.unwrap().unwrap();
        assert_eq!(names(&l), ["a"]);
        assert_eq!(l.generation, 1);
    }
    assert_eq!(e.fake.list_count(&loc("")), 1);
    // Background refreshes are deduplicated too.
    for _ in 0..5 {
        e.svc.refresh(loc(""));
    }
    e.svc.wait_idle().await;
    assert_eq!(e.fake.list_count(&loc("")), 2);
}

#[tokio::test]
async fn refresh_survives_caller_cancellation() {
    let e = env_with(CacheTtl::Manual, 60, fast_cfg()).await;
    e.fake.add_file("gd", "a", 1);
    let svc = e.svc.clone();
    let t = tokio::spawn(async move { svc.get_directory(loc(""), false).await });
    tokio::time::sleep(Duration::from_millis(20)).await;
    t.abort();
    e.svc.wait_idle().await;
    assert!(store::read_snapshot(&e.pool, &loc(""))
        .await
        .unwrap()
        .is_some());
    assert_eq!(e.fake.list_count(&loc("")), 1);
}

#[tokio::test]
async fn background_refreshes_are_bounded() {
    let cfg = RefreshConfig {
        background_concurrency: 2,
        ..fast_cfg()
    };
    let e = env_with(CacheTtl::Manual, 40, cfg).await;
    for i in 0..6 {
        e.fake.add_dir("gd", &format!("d{i}"));
    }
    for i in 0..6 {
        e.svc.refresh(loc(&format!("d{i}")));
    }
    e.svc.wait_idle().await;
    assert_eq!(e.probe.max.load(Ordering::SeqCst), 2);
    for i in 0..6 {
        assert!(store::has_snapshot(&e.pool, &loc(&format!("d{i}")))
            .await
            .unwrap());
    }
    // Foreground requests are not queued behind saturated background work.
    let cfg = RefreshConfig {
        background_concurrency: 1,
        ..fast_cfg()
    };
    let e = env_with(CacheTtl::Manual, 150, cfg).await;
    e.fake.add_dir("gd", "bg1");
    e.fake.add_dir("gd", "bg2");
    e.fake.add_dir("gd", "fg");
    e.svc.refresh(loc("bg1"));
    e.svc.refresh(loc("bg2"));
    tokio::time::sleep(Duration::from_millis(20)).await;
    let t = std::time::Instant::now();
    e.svc.get_directory(loc("fg"), false).await.unwrap();
    assert!(
        t.elapsed() < Duration::from_millis(280),
        "foreground waited for the background queue"
    );
    e.svc.wait_idle().await;
}

#[tokio::test]
async fn mutation_during_inflight_refresh_discards_stale_result() {
    let e = env_with(CacheTtl::Manual, 150, fast_cfg()).await;
    e.fake.add_file("gd", "a/x", 1);
    let svc = e.svc.clone();
    let t = tokio::spawn(async move { svc.get_directory(loc("a"), false).await });
    tokio::time::sleep(Duration::from_millis(40)).await;
    // rclone confirms a create while the first listing is still in flight;
    // that listing was captured before the file existed.
    e.fake.add_file("gd", "a/new", 2);
    e.svc
        .apply_mutation(Mutation::Created {
            location: loc("a/new"),
            is_dir: false,
        })
        .await;
    let l = t.await.unwrap().unwrap();
    assert_eq!(names(&l), ["new", "x"]);
    assert_eq!(
        e.fake.list_count(&loc("a")),
        2,
        "stale result discarded, re-fetched once"
    );
    assert_eq!(l.generation, 1, "the stale fetch never committed");
}

#[tokio::test]
async fn clear_during_inflight_background_refresh_does_not_repopulate() {
    let e = env_with(CacheTtl::Manual, 100, fast_cfg()).await;
    e.fake.add_file("gd", "a", 1);
    e.svc.refresh(loc(""));
    tokio::time::sleep(Duration::from_millis(30)).await;
    e.svc
        .clear(CacheClearScope::All { confirmed: true })
        .await
        .unwrap();
    e.svc.wait_idle().await;
    assert!(store::read_snapshot(&e.pool, &loc(""))
        .await
        .unwrap()
        .is_none());
}

async fn seed(e: &Env) {
    e.fake.add_file("gd", "a/x", 1);
    e.fake.add_file("gd", "a/b/y", 1);
    e.fake.add_file("gd", "a/b/c/z", 1);
    e.fake.add_dir("gd", "n/inner");
    e.fake.add_dir("gd", "ab");
    for p in ["", "a", "a/b", "a/b/c", "n", "n/inner", "ab"] {
        e.svc.get_directory(loc(p), false).await.unwrap();
    }
    e.svc.wait_idle().await;
}

async fn inval(e: &Env, p: &str) -> bool {
    store::dir_row(&e.pool, &loc(p))
        .await
        .unwrap()
        .unwrap()
        .invalidated
}

#[tokio::test]
async fn deleted_drops_subtree_and_refreshes_parent() {
    let e = env(CacheTtl::Manual).await;
    seed(&e).await;
    e.fake.remove("gd", "a/b");
    e.svc
        .apply_mutation(Mutation::Deleted {
            location: loc("a/b"),
            is_dir: true,
        })
        .await;
    // Unrelated "ab" (shared name prefix) survives.
    assert!(store::read_snapshot(&e.pool, &loc("a/b"))
        .await
        .unwrap()
        .is_none());
    assert!(store::read_snapshot(&e.pool, &loc("a/b/c"))
        .await
        .unwrap()
        .is_none());
    assert!(store::read_snapshot(&e.pool, &loc("ab"))
        .await
        .unwrap()
        .is_some());
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM entries WHERE path LIKE 'a/b%'")
        .fetch_one(&e.pool)
        .await
        .unwrap();
    assert_eq!(n, 0);
    e.svc.wait_idle().await;
    let l = e.svc.get_directory(loc("a"), false).await.unwrap();
    assert_eq!(names(&l), ["x"]);
    assert_eq!(
        l.state,
        CacheState::Fresh,
        "refresh cleared the invalidated flag"
    );
    assert_eq!(e.fake.list_count(&loc("a")), 2);
    assert_eq!(
        e.fake.list_count(&loc("a/b")),
        1,
        "dropped subtree is not re-listed"
    );
}

#[tokio::test]
async fn created_invalidates_parent_and_refreshes_only_if_cached() {
    let e = env(CacheTtl::Manual).await;
    seed(&e).await;
    e.fake.add_file("gd", "a/new", 1);
    e.svc
        .apply_mutation(Mutation::Created {
            location: loc("a/new"),
            is_dir: false,
        })
        .await;
    e.fake.add_dir("gd", "uncached");
    e.svc
        .apply_mutation(Mutation::Created {
            location: loc("uncached/f"),
            is_dir: false,
        })
        .await;
    e.svc.wait_idle().await;
    assert_eq!(e.fake.list_count(&loc("a")), 2);
    assert_eq!(
        e.fake.list_count(&loc("uncached")),
        0,
        "lazy indexing: no snapshot, no refresh"
    );
    assert!(!inval(&e, "a").await);
    let l = e.svc.get_directory(loc("a"), false).await.unwrap();
    assert!(names(&l).contains(&"new"));
}

#[tokio::test]
async fn moved_refreshes_both_parents_and_drops_old_and_new_subtrees() {
    let e = env(CacheTtl::Manual).await;
    seed(&e).await;
    // a/b -> n/b; n/b had cached data from before.
    e.fake.add_file("gd", "n/b/stale", 1);
    e.svc.get_directory(loc("n/b"), false).await.unwrap();
    e.fake.remove("gd", "a/b");
    e.fake.add_file("gd", "n/b/y", 1);
    e.svc
        .apply_mutation(Mutation::Moved {
            from: loc("a/b"),
            to: loc("n/b"),
            is_dir: true,
        })
        .await;
    assert!(store::read_snapshot(&e.pool, &loc("a/b"))
        .await
        .unwrap()
        .is_none());
    assert!(store::read_snapshot(&e.pool, &loc("a/b/c"))
        .await
        .unwrap()
        .is_none());
    assert!(
        store::read_snapshot(&e.pool, &loc("n/b"))
            .await
            .unwrap()
            .is_none(),
        "stale data at the new path dropped"
    );
    e.svc.wait_idle().await;
    assert_eq!(
        names(&e.svc.get_directory(loc("a"), false).await.unwrap()),
        ["x"]
    );
    let n = e.svc.get_directory(loc("n"), false).await.unwrap();
    assert_eq!(names(&n), ["b", "inner"]);
    assert_eq!(e.fake.list_count(&loc("a")), 2);
    assert_eq!(e.fake.list_count(&loc("n")), 2);
    // The new path is fetched fresh when opened.
    let nb = e.svc.get_directory(loc("n/b"), false).await.unwrap();
    assert_eq!(names(&nb), ["stale", "y"]);
}

#[tokio::test]
async fn directory_changed_invalidates_subtree() {
    let e = env(CacheTtl::Manual).await;
    seed(&e).await;
    e.svc
        .apply_mutation(Mutation::DirectoryChanged { location: loc("a") })
        .await;
    e.svc.wait_idle().await;
    assert!(!inval(&e, "a").await, "the directory itself was refreshed");
    assert!(inval(&e, "a/b").await);
    assert!(inval(&e, "a/b/c").await);
    assert!(!inval(&e, "ab").await && !inval(&e, "n").await && !inval(&e, "").await);
    // Invalidated snapshots revalidate on next access regardless of TTL.
    let l = e.svc.get_directory(loc("a/b"), false).await.unwrap();
    assert_eq!(l.state, CacheState::Refreshing);
    e.svc.wait_idle().await;
    assert!(!inval(&e, "a/b").await);
}

#[tokio::test]
async fn clear_removes_metadata_only() {
    let e = env(CacheTtl::Manual).await;
    seed(&e).await;
    let bm = BookmarkStore::new(e.pool.clone());
    bm.add(loc("a"), "A".into()).await.unwrap();
    sqlx::query("INSERT INTO preferences (key, value, updated_at) VALUES ('k', '1', 0)")
        .execute(&e.pool)
        .await
        .unwrap();
    assert!(matches!(
        e.svc.clear(CacheClearScope::All { confirmed: false }).await,
        Err(AppError::InvalidInput(_))
    ));
    assert!(store::has_snapshot(&e.pool, &loc("a")).await.unwrap());

    e.svc
        .clear(CacheClearScope::Directory {
            location: loc("a/b"),
        })
        .await
        .unwrap();
    assert!(store::has_snapshot(&e.pool, &loc("a")).await.unwrap());
    assert!(!store::has_snapshot(&e.pool, &loc("a/b/c")).await.unwrap());
    let st = e.svc.stats().await.unwrap();
    assert_eq!(st.directories, 5);
    e.svc
        .clear(CacheClearScope::Remote {
            remote: "gd".into(),
        })
        .await
        .unwrap();
    assert!(!e.svc.has_cache("gd").await.unwrap());
    seed(&e).await;
    e.svc
        .clear(CacheClearScope::All { confirmed: true })
        .await
        .unwrap();
    let st = e.svc.stats().await.unwrap();
    assert_eq!((st.directories, st.entries), (0, 0));
    assert_eq!(bm.list().await.unwrap().len(), 1);
    let p: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM preferences")
        .fetch_one(&e.pool)
        .await
        .unwrap();
    assert_eq!(p, 1);
}

#[tokio::test]
async fn stats_report_counts_per_remote() {
    let e = env(CacheTtl::Manual).await;
    seed(&e).await;
    let st = e.svc.stats().await.unwrap();
    assert_eq!(st.directories, 7);
    assert_eq!(st.remotes.len(), 1);
    assert_eq!(st.remotes[0].remote, "gd");
    assert_eq!(st.remotes[0].entries, st.entries);
    assert!(st.database_bytes > 0);
}

#[test]
fn decide_covers_ttl_matrix() {
    let now = 1_000_000_000;
    let row = |age: i64, failed: bool, inv: bool, kind: Option<&str>| DirRow {
        last_success_at: Some(now - age),
        last_attempt_at: Some(now - age),
        generation: 1,
        refresh_status: if failed { "failed" } else { "ok" }.into(),
        error_summary: failed.then(|| "x".to_string()),
        error_kind: kind.map(String::from),
        invalidated: inv,
    };
    let d = |ttl, r: &DirRow, f| decide(ttl, r, f, now);
    let after = CacheTtl::After { seconds: 10 };
    assert_eq!(
        d(after, &row(5_000, false, false, None), false).state,
        CacheState::Fresh
    );
    assert!(!d(after, &row(5_000, false, false, None), false).refresh);
    assert!(d(after, &row(11_000, false, false, None), false).refresh);
    assert!(d(after, &row(0, false, true, None), false).refresh);
    assert!(d(after, &row(0, false, false, None), true).refresh);
    assert!(d(after, &row(0, true, false, Some("timeout")), false).refresh);
    let m = CacheTtl::Manual;
    assert!(!d(m, &row(u32::MAX as i64, false, false, None), false).refresh);
    assert!(d(m, &row(0, false, true, None), false).refresh);
    assert_eq!(
        d(m, &row(0, true, false, Some("timeout")), false).state,
        CacheState::OfflineCached
    );
    assert_eq!(
        d(m, &row(0, true, false, Some("notFound")), false).state,
        CacheState::RefreshFailed
    );
    assert!(d(CacheTtl::Always, &row(0, false, false, None), false).refresh);
}

#[tokio::test]
async fn two_mutations_during_one_refresh_still_converge() {
    let e = env_with(CacheTtl::Manual, 150, fast_cfg()).await;
    e.fake.add_file("gd", "x", 1);
    e.svc.get_directory(loc(""), false).await.unwrap();
    e.events.take();
    e.svc.refresh(loc(""));
    // M1 lands during round 1 (listing 150 ms), M2 during the re-fetch.
    tokio::time::sleep(Duration::from_millis(50)).await;
    e.fake.add_file("gd", "n1", 1);
    e.svc
        .apply_mutation(Mutation::Created {
            location: loc("n1"),
            is_dir: false,
        })
        .await;
    tokio::time::sleep(Duration::from_millis(180)).await;
    e.fake.add_file("gd", "n2", 1);
    e.svc
        .apply_mutation(Mutation::Created {
            location: loc("n2"),
            is_dir: false,
        })
        .await;
    e.svc.wait_idle().await;
    let l = e.svc.get_directory(loc(""), false).await.unwrap();
    assert_eq!(names(&l), ["n1", "n2", "x"]);
    assert_eq!(
        l.state,
        CacheState::Fresh,
        "no refresh lost, dir not left invalidated"
    );
    // The UI always gets a terminal event after the last Refreshing one.
    let evs = e.events.take();
    assert!(matches!(
        evs.last().unwrap(),
        AppEvent::DirectoryListing(x) if x.entries.len() == 3 && x.state == CacheState::Fresh
    ));
}

#[tokio::test]
async fn generation_is_monotonic_across_clear_and_reopen() {
    let e = env(CacheTtl::Manual).await;
    e.fake.add_file("gd", "a", 1);
    e.svc.get_directory(loc(""), false).await.unwrap();
    let g1 = e.svc.get_directory(loc(""), true).await.unwrap().generation;
    e.svc.wait_idle().await;
    let g2 = e
        .svc
        .get_directory(loc(""), false)
        .await
        .unwrap()
        .generation;
    assert!(g2 > g1);
    e.svc
        .clear(CacheClearScope::All { confirmed: true })
        .await
        .unwrap();
    let g3 = e
        .svc
        .get_directory(loc(""), false)
        .await
        .unwrap()
        .generation;
    assert!(g3 > g2, "{g3} must exceed {g2} after clear + reopen");
}

#[tokio::test]
async fn foreground_caller_cancelled_by_clear_gets_a_listing() {
    let e = env_with(CacheTtl::Manual, 100, fast_cfg()).await;
    e.fake.add_file("gd", "a", 1);
    let svc = e.svc.clone();
    let first = tokio::spawn(async move { svc.get_directory(loc(""), false).await });
    tokio::time::sleep(Duration::from_millis(30)).await;
    e.svc
        .clear(CacheClearScope::All { confirmed: true })
        .await
        .unwrap();
    // Reopening right after the clear joins the cancelled refresh, then
    // transparently starts a fresh one.
    let l = e.svc.get_directory(loc(""), false).await.unwrap();
    assert_eq!(names(&l), ["a"]);
    assert_eq!(names(&first.await.unwrap().unwrap()), ["a"]);
}
