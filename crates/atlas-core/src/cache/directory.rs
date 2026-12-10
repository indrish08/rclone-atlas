//! Cache-first directory listing with deduplicated, bounded, stale-safe
//! background revalidation.
//!
//! Concurrency model
//! * `registry`: one in-flight refresh per directory. Callers join it through a
//!   `watch` channel; the refresh runs in its own task, so it completes even
//!   if every caller goes away.
//! * `epochs`: a logical clock plus "last stamped" markers for in-flight
//!   directories. A refresh remembers the clock before calling rclone; a
//!   mutation or cache clear stamps affected in-flight directories. The commit
//!   (check + DB write + registry removal) runs while holding the `epochs`
//!   lock, and `apply_mutation` stamps + invalidates under the same lock, so a
//!   pre-mutation listing can never commit after the mutation was applied.
//!   Lock order is always `epochs` -> `registry`; the DB pool is only used
//!   inside `epochs`, never the other way round.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};

use sqlx::SqlitePool;
use tokio::sync::{watch, Mutex, MutexGuard, Semaphore};

use super::backoff::Backoff;
use super::store::{self, CommitResult, DirRow, InvalidationPlan, Snapshot};
use crate::db;
use crate::error::{AppError, AppResult, ErrorDto, ErrorKind};
use crate::events::{AppEvent, CacheInvalidator, EventSink, Mutation};
use crate::models::*;
use crate::prefs::PrefsService;
use crate::rclone::RcloneApi;
use crate::redact::redact;

/// With `CacheTtl::Manual` a snapshot older than this is reported `Stale`
/// (the UI may hint at it) but is never revalidated automatically.
const MANUAL_STALE_AFTER_MS: i64 = 15 * 60 * 1000;
/// Fetch attempts per refresh when a mutation lands mid-flight (re-fetch once).
const MAX_ROUNDS: usize = 2;

#[derive(Debug, Clone, Copy)]
pub struct RefreshConfig {
    /// Concurrent background refreshes.
    pub background_concurrency: usize,
    pub backoff: Backoff,
}

impl Default for RefreshConfig {
    fn default() -> Self {
        Self {
            background_concurrency: 4,
            backoff: Backoff::default(),
        }
    }
}

type Outcome = Option<AppResult<()>>;

struct Inflight {
    id: u64,
    rx: watch::Receiver<Outcome>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StampKind {
    Mutation,
    Clear,
}

#[derive(Default)]
struct EpochState {
    counter: u64,
    stamps: HashMap<RemotePath, (u64, StampKind)>,
}

impl EpochState {
    fn check(&self, key: &RemotePath, start: u64) -> Option<StampKind> {
        self.stamps
            .get(key)
            .filter(|(s, _)| *s > start)
            .map(|(_, k)| *k)
    }
}

struct Inner {
    pool: SqlitePool,
    api: Arc<dyn RcloneApi>,
    events: Arc<dyn EventSink>,
    prefs: Arc<PrefsService>,
    cfg: RefreshConfig,
    sem: Arc<Semaphore>,
    registry: StdMutex<HashMap<RemotePath, Inflight>>,
    next_id: AtomicU64,
    epochs: Mutex<EpochState>,
    /// Refresh tasks not yet fully finished (events emitted, result sent).
    #[cfg(test)]
    active: std::sync::atomic::AtomicUsize,
}

pub struct DirectoryService {
    inner: Arc<Inner>,
}

impl DirectoryService {
    pub fn new(
        pool: SqlitePool,
        api: Arc<dyn RcloneApi>,
        events: Arc<dyn EventSink>,
        prefs: Arc<PrefsService>,
    ) -> Arc<Self> {
        Self::with_config(pool, api, events, prefs, RefreshConfig::default())
    }

    pub fn with_config(
        pool: SqlitePool,
        api: Arc<dyn RcloneApi>,
        events: Arc<dyn EventSink>,
        prefs: Arc<PrefsService>,
        cfg: RefreshConfig,
    ) -> Arc<Self> {
        Arc::new(Self {
            inner: Arc::new(Inner {
                pool,
                api,
                events,
                prefs,
                sem: Arc::new(Semaphore::new(cfg.background_concurrency.max(1))),
                cfg,
                registry: StdMutex::new(HashMap::new()),
                next_id: AtomicU64::new(1),
                epochs: Mutex::new(EpochState::default()),
                #[cfg(test)]
                active: std::sync::atomic::AtomicUsize::new(0),
            }),
        })
    }

    /// Cache-first: returns the cached snapshot immediately if one exists
    /// (scheduling a background revalidation per TTL / `force_refresh`, whose
    /// result arrives as `directory:listing` / `directory:status` events).
    /// With no snapshot, fetches (deduplicated), persists, and returns it.
    /// Errors only when there is no snapshot and the fetch fails.
    pub async fn get_directory(
        self: &Arc<Self>,
        location: RemotePath,
        force_refresh: bool,
    ) -> AppResult<DirectoryListing> {
        let location = location.validated()?;
        self.inner.get_directory(location, force_refresh).await
    }

    /// Schedule a background refresh (deduplicated). Returns immediately.
    pub fn refresh(self: &Arc<Self>, location: RemotePath) {
        self.inner.start_or_join(location, false);
    }

    pub async fn stats(&self) -> AppResult<CacheStats> {
        store::stats(&self.inner.pool).await
    }

    /// Delete cached metadata only. Never touches remote files, bookmarks or
    /// preferences. `All` requires `confirmed: true`.
    pub async fn clear(&self, scope: CacheClearScope) -> AppResult<()> {
        if matches!(scope, CacheClearScope::All { confirmed: false }) {
            return Err(AppError::InvalidInput(
                "clearing the whole cache requires confirmation".into(),
            ));
        }
        let inner = &self.inner;
        let mut ep = inner.epochs.lock().await;
        // In-flight refreshes of cleared directories must not repopulate them.
        match &scope {
            CacheClearScope::All { .. } => inner.stamp_where(&mut ep, StampKind::Clear, |_| true),
            CacheClearScope::Remote { remote } => {
                inner.stamp_where(&mut ep, StampKind::Clear, |k| &k.remote == remote)
            }
            CacheClearScope::Directory { location } => {
                inner.stamp_where(&mut ep, StampKind::Clear, |k| {
                    location.is_ancestor_or_self(k)
                })
            }
        }
        store::clear(&inner.pool, &scope).await
    }

    /// Whether any directory of `remote` has a snapshot.
    pub async fn has_cache(&self, remote: &str) -> AppResult<bool> {
        store::has_cache(&self.inner.pool, remote).await
    }

    /// Test helper: wait until no refresh is in flight.
    #[cfg(test)]
    pub(crate) async fn wait_idle(&self) {
        for _ in 0..2000 {
            if self.inner.active.load(Ordering::SeqCst) == 0 {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        panic!("refreshes did not finish");
    }
}

#[async_trait::async_trait]
impl CacheInvalidator for DirectoryService {
    async fn apply_mutation(&self, mutation: Mutation) {
        let inner = &self.inner;
        let (plan, refresh) = plan_for(&mutation);
        let applied = {
            let mut ep = inner.epochs.lock().await;
            for loc in &plan.invalidate_exact {
                inner.stamp_where(&mut ep, StampKind::Mutation, |k| k == loc);
            }
            for loc in plan
                .invalidate_subtree
                .iter()
                .chain(&plan.drop_subtree)
                .chain(&plan.drop_data)
            {
                inner.stamp_where(&mut ep, StampKind::Mutation, |k| loc.is_ancestor_or_self(k));
            }
            store::apply_plan(&inner.pool, &plan).await
        };
        if let Err(e) = applied {
            tracing::warn!("cache invalidation failed: {e}");
        }
        for dir in refresh {
            match store::has_snapshot(&inner.pool, &dir).await {
                Ok(true) => {
                    inner.start_or_join(dir, false);
                }
                Ok(false) => {}
                Err(e) => tracing::warn!("cache lookup failed: {e}"),
            }
        }
    }
}

/// Mutation -> (cache invalidation, directories to refresh if cached).
fn plan_for(m: &Mutation) -> (InvalidationPlan, Vec<RemotePath>) {
    let mut plan = InvalidationPlan::default();
    let mut refresh: Vec<RemotePath> = Vec::new();
    let mut add_parent = |loc: &RemotePath, plan: &mut InvalidationPlan| {
        if let Some(p) = loc.parent() {
            plan.invalidate_exact.push(p.clone());
            if !refresh.contains(&p) {
                refresh.push(p);
            }
        }
    };
    match m {
        Mutation::Created { location, .. } => add_parent(location, &mut plan),
        Mutation::Deleted { location, .. } => {
            add_parent(location, &mut plan);
            plan.drop_subtree.push(location.clone());
        }
        Mutation::Moved { from, to, .. } => {
            add_parent(from, &mut plan);
            add_parent(to, &mut plan);
            plan.drop_subtree.push(from.clone());
            plan.drop_data.push(to.clone());
        }
        Mutation::DirectoryChanged { location } => {
            plan.invalidate_subtree.push(location.clone());
            refresh.push(location.clone());
        }
    }
    (plan, refresh)
}

fn is_offline(kind: ErrorKind) -> bool {
    matches!(
        kind,
        ErrorKind::RemoteUnavailable | ErrorKind::Timeout | ErrorKind::RcTerminated
    )
}

fn kind_retryable(kind: ErrorKind) -> bool {
    is_offline(kind) || kind == ErrorKind::RateLimited
}

/// Errors that say something about the remote's reachability/health.
fn affects_remote_health(e: &AppError) -> bool {
    matches!(
        e,
        AppError::RemoteUnavailable(_)
            | AppError::Timeout(_)
            | AppError::RcTerminated(_)
            | AppError::AuthFailed(_)
            | AppError::RateLimited { .. }
    ) || matches!(e, AppError::Rclone { status, .. } if *status >= 500)
}

fn row_error(row: &DirRow) -> Option<ErrorDto> {
    if !row.failed() {
        return None;
    }
    let kind = row.error_kind().unwrap_or(ErrorKind::Internal);
    Some(ErrorDto {
        kind,
        message: row.error_summary.clone().unwrap_or_default(),
        retryable: kind_retryable(kind),
        retry_after_ms: None,
    })
}

struct Decision {
    refresh: bool,
    state: CacheState,
}

fn decide(ttl: CacheTtl, row: &DirRow, force: bool, now: Timestamp) -> Decision {
    let age = now.saturating_sub(row.last_success_at.unwrap_or(now));
    let due = match ttl {
        CacheTtl::After { seconds } => age > (seconds.min(i64::MAX as u64 / 1000) as i64) * 1000,
        CacheTtl::Always => true,
        CacheTtl::Manual => false,
    };
    let retry_failed = row.failed() && ttl != CacheTtl::Manual;
    if force || row.invalidated || due || retry_failed {
        return Decision {
            refresh: true,
            state: CacheState::Refreshing,
        };
    }
    let state = if row.failed() {
        if row.error_kind().is_some_and(is_offline) {
            CacheState::OfflineCached
        } else {
            CacheState::RefreshFailed
        }
    } else if ttl == CacheTtl::Manual && age > MANUAL_STALE_AFTER_MS {
        CacheState::Stale
    } else {
        CacheState::Fresh
    };
    Decision {
        refresh: false,
        state,
    }
}

fn listing(location: &RemotePath, snap: Snapshot, state: CacheState) -> DirectoryListing {
    let error = match state {
        CacheState::Fresh | CacheState::Stale => None,
        _ => row_error(&snap.row),
    };
    DirectoryListing {
        location: location.clone(),
        entries: snap.entries,
        state,
        last_refreshed_at: snap.row.last_success_at,
        last_attempt_at: snap.row.last_attempt_at,
        generation: snap.row.generation,
        error,
    }
}

async fn wait_outcome(mut rx: watch::Receiver<Outcome>) -> AppResult<()> {
    loop {
        let cur = rx.borrow_and_update().clone();
        if let Some(r) = cur {
            return r;
        }
        if rx.changed().await.is_err() {
            let last = rx.borrow().clone();
            return last
                .unwrap_or_else(|| Err(AppError::Internal("refresh ended unexpectedly".into())));
        }
    }
}

impl Inner {
    async fn get_directory(
        self: &Arc<Self>,
        location: RemotePath,
        force: bool,
    ) -> AppResult<DirectoryListing> {
        let Some(snap) = store::read_snapshot(&self.pool, &location).await? else {
            // Not indexed: foreground fetch, no queueing behind background work.
            // A joined refresh may have been cancelled by a cache clear that
            // preceded this request; start a fresh one so the caller gets a listing.
            let mut attempts = 0;
            loop {
                match wait_outcome(self.start_or_join(location.clone(), true)).await {
                    Err(AppError::Cancelled) if attempts < 3 => attempts += 1,
                    other => break other?,
                }
            }
            let snap = store::read_snapshot(&self.pool, &location)
                .await?
                .ok_or_else(|| AppError::Internal("listing vanished after refresh".into()))?;
            return Ok(listing(&location, snap, CacheState::Fresh));
        };
        let d = decide(self.prefs.get().cache_ttl, &snap.row, force, now_ms());
        if d.refresh {
            self.start_or_join(location.clone(), false);
        }
        Ok(listing(&location, snap, d.state))
    }

    /// Join the in-flight refresh of `loc` or start one.
    fn start_or_join(
        self: &Arc<Self>,
        loc: RemotePath,
        foreground: bool,
    ) -> watch::Receiver<Outcome> {
        let mut reg = self.registry.lock().unwrap();
        if let Some(f) = reg.get(&loc) {
            return f.rx.clone();
        }
        let (tx, rx) = watch::channel(None);
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        reg.insert(loc.clone(), Inflight { id, rx: rx.clone() });
        drop(reg);

        #[cfg(test)]
        self.active.fetch_add(1, Ordering::SeqCst);
        let this = self.clone();
        tokio::spawn(async move {
            let worker = this.clone();
            let key = loc.clone();
            let handle = tokio::spawn(async move {
                let _permit = if foreground {
                    None
                } else {
                    Some(worker.sem.clone().acquire_owned().await)
                };
                worker.do_refresh(&key, id, foreground).await
            });
            let res = match handle.await {
                Ok(r) => r,
                Err(e) => Err(AppError::Internal(format!("refresh task failed: {e}"))),
            };
            // Normally already removed by the commit/failure path.
            this.remove_inflight(&loc, id);
            let _ = tx.send(Some(res));
            #[cfg(test)]
            this.active.fetch_sub(1, Ordering::SeqCst);
        });
        rx
    }

    fn remove_inflight(&self, loc: &RemotePath, id: u64) {
        let mut reg = self.registry.lock().unwrap();
        if reg.get(loc).is_some_and(|f| f.id == id) {
            reg.remove(loc);
        }
    }

    /// Final step of every refresh, under the epochs lock.
    fn finish(&self, ep: &mut EpochState, loc: &RemotePath, id: u64) {
        self.remove_inflight(loc, id);
        ep.stamps.remove(loc);
    }

    fn stamp_where(
        &self,
        ep: &mut MutexGuard<'_, EpochState>,
        kind: StampKind,
        pred: impl Fn(&RemotePath) -> bool,
    ) {
        let keys: Vec<RemotePath> = self
            .registry
            .lock()
            .unwrap()
            .keys()
            .filter(|k| pred(k))
            .cloned()
            .collect();
        for k in keys {
            ep.counter += 1;
            let c = ep.counter;
            ep.stamps.insert(k, (c, kind));
        }
    }

    async fn do_refresh(
        self: &Arc<Self>,
        loc: &RemotePath,
        id: u64,
        foreground: bool,
    ) -> AppResult<()> {
        self.announce_refreshing(loc).await;
        for _ in 0..MAX_ROUNDS {
            let start = self.epochs.lock().await.counter;
            let base_gen = match store::generation(&self.pool, loc).await {
                Ok(g) => g,
                Err(e) => return self.fail(loc, id, e).await,
            };
            let entries = match self.fetch(loc).await {
                Ok(v) => v,
                Err(e) => return self.fail(loc, id, e).await,
            };
            let mut ep = self.epochs.lock().await;
            match ep.check(loc, start) {
                Some(StampKind::Clear) => {
                    self.finish(&mut ep, loc, id);
                    return Err(AppError::Cancelled);
                }
                // A mutation landed while rclone was listing: the result may
                // pre-date it. Discard and fetch again.
                Some(StampKind::Mutation) => continue,
                None => {}
            }
            let res = store::commit_snapshot(&self.pool, loc, &entries, base_gen, now_ms()).await;
            self.finish(&mut ep, loc, id);
            drop(ep);
            return self.after_commit(loc, res?).await;
        }
        // Mutations kept landing (e.g. a bulk upload into this folder). Nothing
        // was committed and the directory stays invalidated, so hand over to a
        // fresh refresh once this one is out of the registry.
        let mut ep = self.epochs.lock().await;
        self.finish(&mut ep, loc, id);
        drop(ep);
        if let Ok(Some(row)) = store::dir_row(&self.pool, loc).await {
            if row.has_snapshot() {
                // Terminal status for this attempt: the snapshot is outdated.
                self.events.emit(AppEvent::DirectoryStatus(DirectoryStatus {
                    location: loc.clone(),
                    state: CacheState::Stale,
                    last_refreshed_at: row.last_success_at,
                    generation: row.generation,
                    error: None,
                }));
            }
        }
        let next = self.start_or_join(loc.clone(), foreground);
        if foreground {
            // Foreground callers need the listing; the follow-up is itself
            // foreground, so waiting here cannot starve on the semaphore.
            wait_outcome(next).await
        } else {
            Ok(())
        }
    }

    async fn fetch(&self, loc: &RemotePath) -> AppResult<Vec<FileEntry>> {
        self.cfg.backoff.run(|| self.api.list_dir(loc)).await
    }

    async fn announce_refreshing(&self, loc: &RemotePath) {
        if let Ok(Some(row)) = store::dir_row(&self.pool, loc).await {
            if row.has_snapshot() {
                self.events.emit(AppEvent::DirectoryStatus(DirectoryStatus {
                    location: loc.clone(),
                    state: CacheState::Refreshing,
                    last_refreshed_at: row.last_success_at,
                    generation: row.generation,
                    error: None,
                }));
            }
        }
    }

    /// Record a remote access and emit `remotes:updated` when its stored
    /// status actually changed (first success, ok <-> error).
    async fn record_access(&self, remote: &str, ok: bool, error: Option<&str>) {
        let before = match db::remote_rows(&self.pool).await {
            Ok(rows) => rows.into_iter().find(|r| r.name == remote),
            Err(_) => None,
        };
        if let Err(e) = db::record_remote_access(&self.pool, remote, now_ms(), ok, error).await {
            tracing::warn!("recording remote access failed: {e}");
            return;
        }
        let new_state = if ok { "online" } else { "error" };
        let changed = match &before {
            None => true,
            Some(r) => r.availability != new_state || (!ok && r.last_error.as_deref() != error),
        };
        if changed {
            match crate::rclone::stored_remotes(&self.pool).await {
                Ok(list) => self.events.emit(AppEvent::RemotesUpdated(list)),
                Err(e) => tracing::warn!("building remote list failed: {e}"),
            }
        }
    }

    async fn after_commit(&self, loc: &RemotePath, res: CommitResult) -> AppResult<()> {
        let CommitResult::Committed {
            generation,
            changed,
            had_snapshot,
        } = res
        else {
            return Ok(()); // a newer snapshot already exists
        };
        self.record_access(&loc.remote, true, None).await;
        if changed || !had_snapshot {
            match store::read_snapshot(&self.pool, loc).await {
                Ok(Some(snap)) => self.events.emit(AppEvent::DirectoryListing(listing(
                    loc,
                    snap,
                    CacheState::Fresh,
                ))),
                Ok(None) => {}
                Err(e) => tracing::warn!("reading committed snapshot failed: {e}"),
            }
        } else if let Ok(Some(row)) = store::dir_row(&self.pool, loc).await {
            self.events.emit(AppEvent::DirectoryStatus(DirectoryStatus {
                location: loc.clone(),
                state: CacheState::Fresh,
                last_refreshed_at: row.last_success_at,
                generation,
                error: None,
            }));
        }
        Ok(())
    }

    /// Record a failed refresh (snapshot and `last_success_at` preserved) and
    /// return the error to the callers.
    async fn fail(&self, loc: &RemotePath, id: u64, err: AppError) -> AppResult<()> {
        let summary = redact(&err.to_string());
        {
            let mut ep = self.epochs.lock().await;
            let rec = store::record_failure(&self.pool, loc, now_ms(), &summary, err.kind()).await;
            self.finish(&mut ep, loc, id);
            if let Err(e) = rec {
                tracing::warn!("recording refresh failure failed: {e}");
            }
        }
        if affects_remote_health(&err) {
            self.record_access(&loc.remote, false, Some(&summary)).await;
        }
        if let Ok(Some(row)) = store::dir_row(&self.pool, loc).await {
            if row.has_snapshot() {
                let state = if is_offline(err.kind()) {
                    CacheState::OfflineCached
                } else {
                    CacheState::RefreshFailed
                };
                self.events.emit(AppEvent::DirectoryStatus(DirectoryStatus {
                    location: loc.clone(),
                    state,
                    last_refreshed_at: row.last_success_at,
                    generation: row.generation,
                    error: row_error(&row),
                }));
            }
        }
        Err(err)
    }
}

#[cfg(test)]
mod tests;
