use std::collections::{HashSet, VecDeque};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sqlx::{Row, SqlitePool};
use tokio::sync::Notify;
use tokio::task::JoinHandle;

use super::classify::classify_rc_error;
use super::names::{dangerous_extension, human_bytes, keep_both_name, sanitize_file_name};
use super::temp::TempFiles;
use crate::error::{AppError, AppResult};
use crate::events::{AppEvent, CacheInvalidator, EventSink, FileOpener, Mutation};
use crate::models::*;
use crate::prefs::PrefsService;
use crate::rclone::{JobOp, RcGroupStats, RcJobHandle, RcJobStatus, RcloneApi};
use crate::redact::redact;

/// Progress poll interval while jobs are active.
const POLL_INTERVAL: Duration = Duration::from_secs(1);
/// Throughput samples kept for the speed chart.
const SAMPLE_CAPACITY: usize = 120;
/// Consecutive failed status polls before a job is given up as Interrupted.
const MAX_POLL_FAILURES: u32 = 5;
/// "name (n).ext" candidates tried before giving up.
const MAX_KEEP_BOTH: u32 = 9999;

pub struct TransferDeps {
    pub pool: SqlitePool,
    pub api: Arc<dyn RcloneApi>,
    pub events: Arc<dyn EventSink>,
    pub invalidator: Arc<dyn CacheInvalidator>,
    pub opener: Arc<dyn FileOpener>,
    pub prefs: Arc<PrefsService>,
    pub temp: Arc<TempFiles>,
}

/// What is persisted in `transfers.request_json`: one item of a request,
/// enough to create a fresh job on explicit retry.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredRequest {
    kind: TransferKind,
    source: Endpoint,
    /// Destination directory.
    destination: Endpoint,
    conflict: ConflictPolicy,
    /// Forced destination name (open-file temp downloads).
    #[serde(default)]
    dest_name: Option<String>,
}

struct JobEntry {
    job: TransferJob,
    group: String,
    handle: Option<RcJobHandle>,
    poll_failures: u32,
}

#[derive(Default)]
struct Inner {
    jobs: Vec<JobEntry>,
    samples: VecDeque<ThroughputSample>,
    poller_running: bool,
    poller: Option<JoinHandle<()>>,
    closed: bool,
}

struct DestInfo {
    is_dir: bool,
    size: Option<u64>,
    mod_time: Option<Timestamp>,
}

enum Outcome {
    Run,
    Skip,
    Fail(AppError),
}

struct Plan {
    dest: Endpoint,
    is_dir: bool,
    label: String,
    outcome: Outcome,
}

pub struct TransferManager {
    deps: TransferDeps,
    poll_interval: Duration,
    inner: Mutex<Inner>,
    wake: Notify,
    /// Serialises database writes so an older snapshot never lands last.
    persist_lock: tokio::sync::Mutex<()>,
    /// Job events in state-change order: pushed while the state lock is held,
    /// so queue order equals state order. See [`TransferManager::flush_events`].
    outbox: Mutex<VecDeque<AppEvent>>,
    /// Single-drainer baton for `outbox`; the sink is called holding only this.
    drain: Mutex<()>,
    /// Held across conflict check, reservation and registration of a job so
    /// concurrent enqueues cannot both claim one destination.
    enqueue_lock: tokio::sync::Mutex<()>,
}

impl TransferManager {
    pub fn new(deps: TransferDeps) -> Arc<Self> {
        Self::with_poll_interval(deps, POLL_INTERVAL)
    }

    /// Like [`TransferManager::new`] with a custom poll interval (tests).
    pub fn with_poll_interval(deps: TransferDeps, poll_interval: Duration) -> Arc<Self> {
        Arc::new(Self {
            deps,
            poll_interval,
            inner: Mutex::new(Inner::default()),
            wake: Notify::new(),
            persist_lock: tokio::sync::Mutex::new(()),
            outbox: Mutex::new(VecDeque::new()),
            drain: Mutex::new(()),
            enqueue_lock: tokio::sync::Mutex::new(()),
        })
    }

    /// Mark jobs left non-terminal by a previous run as `Interrupted`. They
    /// are never restarted. The scheduler/poller task starts on demand (when
    /// a job is queued) and stops when idle.
    pub async fn init(self: &Arc<Self>) -> AppResult<()> {
        let error =
            AppError::RcTerminated("the application closed before the transfer finished".into())
                .to_dto()
                .message;
        let res = sqlx::query(
            "UPDATE transfers SET state = 'interrupted', completed_at = ?, error = ? \
             WHERE state IN ('queued','starting','running','cancelling')",
        )
        .bind(now_ms())
        .bind(&error)
        .execute(&self.deps.pool)
        .await?;
        if res.rows_affected() > 0 {
            tracing::info!(
                count = res.rows_affected(),
                "marked stale transfers as interrupted"
            );
        }
        Ok(())
    }

    /// One job per source; conflicts are resolved per the request's policy
    /// (see `plan_item`). Items that fail up front (missing source,
    /// conflict under `Error`, ...) are returned as `Failed` jobs.
    pub async fn enqueue(
        self: &Arc<Self>,
        request: TransferRequest,
    ) -> AppResult<Vec<TransferJob>> {
        if request.kind == TransferKind::Open {
            return Err(AppError::InvalidInput(
                "open jobs are created with open_remote_file".into(),
            ));
        }
        let request = validate_request(request)?;
        self.ensure_open()?;
        let mut reserved = self.reserved_destinations();
        let mut jobs = Vec::with_capacity(request.sources.len());
        for source in &request.sources {
            let (job, _) = self
                .create_item(
                    request.kind,
                    source.clone(),
                    request.destination.clone(),
                    request.conflict,
                    None,
                    &mut reserved,
                )
                .await?;
            jobs.push(job);
        }
        Ok(jobs)
    }

    /// Destinations that already exist for `request` (uses `stat`).
    pub async fn check_conflicts(&self, request: &TransferRequest) -> AppResult<Vec<ConflictInfo>> {
        let request = validate_request(request.clone())?;
        let mut out = Vec::new();
        for source in &request.sources {
            let (_, dest) = derive_dest(source, &request.destination, None)?;
            if let Some(info) = self.dest_info(&dest).await? {
                out.push(ConflictInfo {
                    source: source.clone(),
                    destination: dest,
                    destination_is_dir: info.is_dir,
                    destination_size: info.size,
                    destination_mod_time: info.mod_time,
                });
            }
        }
        Ok(out)
    }

    pub fn list(&self) -> Vec<TransferJob> {
        self.inner
            .lock()
            .unwrap()
            .jobs
            .iter()
            .map(|e| e.job.clone())
            .collect()
    }

    /// Queued jobs are cancelled immediately; running jobs move to
    /// `Cancelling`, their rclone job is stopped, and the poller marks them
    /// `Cancelled` once rclone reports them finished. No-op for finished jobs.
    pub async fn cancel(&self, id: &str) -> AppResult<()> {
        let (stop, job) = {
            let mut g = self.inner.lock().unwrap();
            let e = g
                .jobs
                .iter_mut()
                .find(|e| e.job.id == id)
                .ok_or_else(|| AppError::NotFound(format!("transfer {id}")))?;
            let stop = match e.job.state {
                TransferState::Queued => {
                    finish_job(&mut e.job, TransferState::Cancelled, None);
                    None
                }
                TransferState::Starting | TransferState::Running => {
                    e.job.state = TransferState::Cancelling;
                    e.job.speed = None;
                    e.job.eta_secs = None;
                    // Without a handle start_job is still in flight; the
                    // scheduler stops the job as soon as it has one.
                    e.handle
                }
                _ => return Ok(()),
            };
            (stop, e.job.clone())
        };
        // The job may have settled while we were not holding the lock; a
        // stale Cancelling event must not follow a terminal one.
        let still_current = self
            .inner
            .lock()
            .unwrap()
            .jobs
            .iter()
            .find(|e| e.job.id == id)
            .is_some_and(|e| e.job.state == job.state);
        if still_current {
            self.publish(&job).await;
            if job.state.is_terminal() {
                self.after_terminal(&job);
            }
        }
        if let Some(h) = stop {
            if let Err(e) = self.deps.api.stop_job(h).await {
                // The poller will see the job (or its absence) and settle it.
                tracing::warn!(error = %e, "stop_job failed");
            }
        }
        self.wake.notify_one();
        Ok(())
    }

    /// Explicit retry of a Failed/Interrupted/Cancelled job (new job id).
    /// Works from the persisted request, so it also covers jobs cleared from
    /// the in-memory list. Never automatic.
    pub async fn retry(self: &Arc<Self>, id: &str) -> AppResult<TransferJob> {
        let row = sqlx::query("SELECT state, request_json FROM transfers WHERE id = ?")
            .bind(id)
            .fetch_optional(&self.deps.pool)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("transfer {id}")))?;
        let state: TransferState = from_db_enum(&row.get::<String, _>("state"))?;
        if !state.is_terminal() || state == TransferState::Completed {
            return Err(AppError::InvalidInput(
                "only failed, cancelled or interrupted transfers can be retried".into(),
            ));
        }
        let stored: StoredRequest = serde_json::from_str(&row.get::<String, _>("request_json"))
            .map_err(|e| AppError::Internal(format!("stored transfer request unreadable: {e}")))?;
        self.ensure_open()?;

        let (destination, dest_name, temp_dir) = if stored.kind == TransferKind::Open {
            // Fresh temp directory; never trust a stored local path.
            let name = stored.dest_name.clone().unwrap_or_else(|| "file".into());
            let temp = self.deps.temp.clone();
            let (dir, name) = blocking(move || temp.allocate(&name)).await??;
            (
                Endpoint::Local {
                    path: dir.to_string_lossy().into_owned(),
                },
                Some(name),
                Some(dir),
            )
        } else {
            (stored.destination.clone(), stored.dest_name.clone(), None)
        };
        let mut reserved = self.reserved_destinations();
        let res = self
            .create_item(
                stored.kind,
                stored.source.clone(),
                destination,
                stored.conflict,
                dest_name,
                &mut reserved,
            )
            .await;
        match res {
            Ok((job, _)) => Ok(job),
            Err(e) => {
                if let Some(d) = temp_dir {
                    self.deps.temp.discard(&d);
                }
                Err(e)
            }
        }
    }

    /// Remove finished jobs from the in-memory list (history rows stay).
    pub async fn clear_finished(&self) -> AppResult<()> {
        // Same lock as `persist`: a job that finished but has not been
        // written yet is written here before it leaves the list, so its
        // final state is never lost.
        let _g = self.persist_lock.lock().await;
        let finished: Vec<TransferJob> = self
            .inner
            .lock()
            .unwrap()
            .jobs
            .iter()
            .filter(|e| e.job.state.is_terminal())
            .map(|e| e.job.clone())
            .collect();
        for job in &finished {
            self.write_row(job).await;
        }
        let ids: HashSet<&str> = finished.iter().map(|j| j.id.as_str()).collect();
        self.inner
            .lock()
            .unwrap()
            .jobs
            .retain(|e| !ids.contains(e.job.id.as_str()));
        Ok(())
    }

    pub async fn history(&self, limit: u32) -> AppResult<Vec<TransferHistoryEntry>> {
        type Row = (
            String,
            String,
            String,
            String,
            String,
            i64,
            i64,
            Option<i64>,
            Option<i64>,
            Option<String>,
        );
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT id, kind, source, destination, state, bytes, created_at, started_at, \
             completed_at, error FROM transfers ORDER BY created_at DESC, rowid DESC LIMIT ?",
        )
        .bind(i64::from(limit))
        .fetch_all(&self.deps.pool)
        .await?;
        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            let (id, kind, source, destination, state, bytes) = (r.0, r.1, r.2, r.3, r.4, r.5);
            let (Ok(kind), Ok(state)) = (from_db_enum(&kind), from_db_enum(&state)) else {
                tracing::warn!(%id, "skipping transfer history row with unknown kind/state");
                continue;
            };
            out.push(TransferHistoryEntry {
                id,
                kind,
                source,
                destination,
                state,
                bytes: u64::try_from(bytes).unwrap_or(0),
                created_at: r.6,
                started_at: r.7,
                completed_at: r.8,
                error: r.9,
            });
        }
        Ok(out)
    }

    /// Bounded rolling buffer (last 120 samples).
    pub fn speed_history(&self) -> Vec<ThroughputSample> {
        self.inner.lock().unwrap().samples.iter().cloned().collect()
    }

    /// Download into the temp area then open with the OS default app.
    ///
    /// Folders are refused; potentially dangerous types need
    /// `confirm_dangerous`. The file is only ever handed to the OS handler,
    /// never executed by us, and nothing is uploaded back.
    pub async fn open_remote_file(
        self: &Arc<Self>,
        location: RemotePath,
        confirm_dangerous: bool,
    ) -> AppResult<OpenFileResult> {
        let location = location.validated()?;
        self.ensure_open()?;
        if location.is_root() {
            return Err(AppError::InvalidInput("cannot open a remote root".into()));
        }
        let entry = self
            .deps
            .api
            .stat(&location)
            .await?
            .ok_or_else(|| AppError::NotFound(location.display()))?;
        if entry.is_dir {
            return Err(AppError::InvalidInput(
                "folders cannot be opened; browse or download them instead".into(),
            ));
        }
        let safe_name = sanitize_file_name(location.name());
        if let Some(ext) = dangerous_extension(&safe_name) {
            if !confirm_dangerous {
                return Ok(OpenFileResult::NeedsConfirmation {
                    reason: format!(
                        ".{ext} files can run code when opened. Open only files you trust."
                    ),
                });
            }
        }
        let temp = self.deps.temp.clone();
        let usage = blocking(move || temp.usage()).await??;
        if let Some(size) = entry.size {
            if usage.bytes.saturating_add(size) > usage.limit_bytes {
                return Err(AppError::DiskFull(format!(
                    "opening this {} file would exceed the temporary files limit ({} used of {}); \
                     clear temporary files and try again",
                    human_bytes(size),
                    human_bytes(usage.bytes),
                    human_bytes(usage.limit_bytes),
                )));
            }
        }
        let temp = self.deps.temp.clone();
        let (dir, name) = blocking(move || temp.allocate(&safe_name)).await??;
        let mut reserved = HashSet::new();
        let res = self
            .create_item(
                TransferKind::Open,
                Endpoint::Remote { location },
                Endpoint::Local {
                    path: dir.to_string_lossy().into_owned(),
                },
                ConflictPolicy::Replace,
                Some(name),
                &mut reserved,
            )
            .await;
        match res {
            Ok((job, None)) => Ok(OpenFileResult::Started { job_id: job.id }),
            Ok((_, Some(err))) | Err(err) => {
                self.deps.temp.discard(&dir);
                Err(err)
            }
        }
    }

    /// Stop polling; mark unfinished jobs Interrupted (memory and history)
    /// and ask rclone to stop their jobs. The manager accepts no new work.
    pub async fn shutdown(&self) {
        let (jobs, poller) = {
            let mut g = self.inner.lock().unwrap();
            g.closed = true;
            g.poller_running = false;
            let poller = g.poller.take();
            let mut changed = Vec::new();
            for e in g.jobs.iter_mut().filter(|e| !e.job.state.is_terminal()) {
                let err = AppError::RcTerminated(
                    "the application closed before the transfer finished".into(),
                );
                finish_job(&mut e.job, TransferState::Interrupted, Some(err));
                changed.push((e.job.clone(), e.handle));
            }
            (changed, poller)
        };
        if let Some(p) = poller {
            p.abort();
        }
        for (job, handle) in jobs {
            if let Some(h) = handle {
                let _ =
                    tokio::time::timeout(Duration::from_secs(2), self.deps.api.stop_job(h)).await;
            }
            self.publish(&job).await;
            self.after_terminal(&job);
        }
    }

    // ------------------------------------------------------------------
    // Enqueue internals
    // ------------------------------------------------------------------

    fn ensure_open(&self) -> AppResult<()> {
        if self.inner.lock().unwrap().closed {
            Err(AppError::Internal(
                "the transfer manager is shut down".into(),
            ))
        } else {
            Ok(())
        }
    }

    /// Destinations of jobs that have not finished (they will exist soon).
    fn reserved_destinations(&self) -> HashSet<Endpoint> {
        self.inner
            .lock()
            .unwrap()
            .jobs
            .iter()
            .filter(|e| !e.job.state.is_terminal())
            .map(|e| e.job.destination.clone())
            .collect()
    }

    async fn dest_info(&self, dest: &Endpoint) -> AppResult<Option<DestInfo>> {
        match dest {
            Endpoint::Remote { location } => {
                Ok(self.deps.api.stat(location).await?.map(|e| DestInfo {
                    is_dir: e.is_dir,
                    size: e.size,
                    mod_time: e.mod_time,
                }))
            }
            Endpoint::Local { path } => {
                let path = PathBuf::from(path);
                let meta = blocking(move || std::fs::symlink_metadata(path)).await?;
                match meta {
                    Ok(m) => Ok(Some(DestInfo {
                        is_dir: m.is_dir(),
                        size: m.is_file().then_some(m.len()),
                        mod_time: m.modified().ok().map(system_time_ms),
                    })),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                    Err(e) => Err(e.into()),
                }
            }
        }
    }

    /// `is_dir` of an existing source.
    async fn stat_source(&self, source: &Endpoint) -> AppResult<bool> {
        match source {
            Endpoint::Remote { location } => self
                .deps
                .api
                .stat(location)
                .await?
                .map(|e| e.is_dir)
                .ok_or_else(|| AppError::NotFound(location.display())),
            Endpoint::Local { path } => {
                let path = PathBuf::from(path);
                let meta = blocking(move || std::fs::metadata(path)).await??;
                Ok(meta.is_dir())
            }
        }
    }

    /// Decide what to do with one source. Conflict policy:
    ///
    /// * `Error`: fail the item with `Conflict` when the destination exists
    ///   (or is already the destination of an unfinished job).
    /// * `Skip`: the item is recorded as `Completed` with 0 bytes and no
    ///   transfer is started (there is no separate "skipped" state).
    /// * `Replace`: proceed; rclone overwrites when the files differ.
    /// * `KeepBoth`: use the first free `name (n).ext`. The existence check
    ///   and the transfer are not atomic: a concurrent writer can still win.
    async fn plan_item(
        &self,
        source: &Endpoint,
        dest_dir: &Endpoint,
        conflict: ConflictPolicy,
        forced_name: Option<&str>,
        reserved: &mut HashSet<Endpoint>,
    ) -> Plan {
        let fail = |dest: Endpoint, is_dir: bool, label: String, e: AppError| Plan {
            dest,
            is_dir,
            label,
            outcome: Outcome::Fail(e),
        };
        let fallback_label = forced_name
            .map(str::to_string)
            .or_else(|| source_name(source).ok())
            .unwrap_or_default();
        let is_dir = match self.stat_source(source).await {
            Ok(d) => d,
            Err(e) => return fail(dest_dir.clone(), false, fallback_label, e),
        };
        let (name, mut dest) = match derive_dest(source, dest_dir, forced_name) {
            Ok(x) => x,
            Err(e) => return fail(dest_dir.clone(), is_dir, fallback_label, e),
        };
        let mut label = name.clone();

        let exists = if reserved.contains(&dest) {
            true
        } else {
            match self.dest_info(&dest).await {
                Ok(i) => i.is_some(),
                Err(e) => return fail(dest, is_dir, label, e),
            }
        };
        if exists {
            match conflict {
                ConflictPolicy::Error => {
                    let e = AppError::Conflict(endpoint_display(&dest));
                    return fail(dest, is_dir, label, e);
                }
                ConflictPolicy::Skip => {
                    return Plan {
                        dest,
                        is_dir,
                        label,
                        outcome: Outcome::Skip,
                    }
                }
                ConflictPolicy::Replace => {
                    if &dest == source {
                        let e = AppError::InvalidInput(
                            "source and destination are the same item".into(),
                        );
                        return fail(dest, is_dir, label, e);
                    }
                }
                ConflictPolicy::KeepBoth => {
                    let mut found = None;
                    for n in 1..=MAX_KEEP_BOTH {
                        let candidate = keep_both_name(&name, is_dir, n);
                        let (cname, cdest) = match derive_dest(source, dest_dir, Some(&candidate)) {
                            Ok(x) => x,
                            Err(e) => return fail(dest, is_dir, label, e),
                        };
                        if reserved.contains(&cdest) {
                            continue;
                        }
                        match self.dest_info(&cdest).await {
                            Ok(None) => {
                                found = Some((cname, cdest));
                                break;
                            }
                            Ok(Some(_)) => {}
                            Err(e) => return fail(dest, is_dir, label, e),
                        }
                    }
                    match found {
                        Some((cname, cdest)) => {
                            label = cname;
                            dest = cdest;
                        }
                        None => {
                            let e = AppError::Conflict(format!(
                                "no free name found for {}",
                                endpoint_display(&dest)
                            ));
                            return fail(dest, is_dir, label, e);
                        }
                    }
                }
            }
        }
        reserved.insert(dest.clone());
        Plan {
            dest,
            is_dir,
            label,
            outcome: Outcome::Run,
        }
    }

    /// Create, persist and announce one job. The second value is the error
    /// for items that failed up front (the job exists, as `Failed`).
    async fn create_item(
        self: &Arc<Self>,
        kind: TransferKind,
        source: Endpoint,
        dest_dir: Endpoint,
        conflict: ConflictPolicy,
        forced_name: Option<String>,
        reserved: &mut HashSet<Endpoint>,
    ) -> AppResult<(TransferJob, Option<AppError>)> {
        let _enqueue = self.enqueue_lock.lock().await;
        reserved.extend(self.reserved_destinations());
        let plan = self
            .plan_item(
                &source,
                &dest_dir,
                conflict,
                forced_name.as_deref(),
                reserved,
            )
            .await;
        let id = uuid::Uuid::new_v4().to_string();
        let mut job = TransferJob {
            id: id.clone(),
            kind,
            source: source.clone(),
            destination: plan.dest,
            label: plan.label,
            is_dir: plan.is_dir,
            state: TransferState::Queued,
            bytes: 0,
            total_bytes: None,
            speed: None,
            average_speed: None,
            eta_secs: None,
            elapsed_ms: None,
            current_file: None,
            files_done: None,
            files_total: None,
            error: None,
            created_at: now_ms(),
            started_at: None,
            completed_at: None,
            retryable: false,
        };
        let mut failure = None;
        match plan.outcome {
            Outcome::Run => {}
            Outcome::Skip => finish_job(&mut job, TransferState::Completed, None),
            Outcome::Fail(e) => {
                finish_job(&mut job, TransferState::Failed, Some(e.clone()));
                failure = Some(e);
            }
        }
        let stored = StoredRequest {
            kind,
            source,
            destination: dest_dir,
            conflict,
            dest_name: forced_name,
        };
        self.insert_row(&job, &stored).await?;
        let queued = job.state == TransferState::Queued;
        {
            let mut g = self.inner.lock().unwrap();
            g.jobs.push(JobEntry {
                job: job.clone(),
                group: format!("atlas-{id}"),
                handle: None,
                poll_failures: 0,
            });
            self.outbox
                .lock()
                .unwrap()
                .push_back(AppEvent::TransferJob(job.clone()));
        }
        self.flush_events();
        if queued {
            self.kick();
        } else {
            self.after_terminal(&job);
        }
        Ok((job, failure))
    }

    // ------------------------------------------------------------------
    // Persistence and events
    // ------------------------------------------------------------------

    async fn insert_row(&self, job: &TransferJob, stored: &StoredRequest) -> AppResult<()> {
        let request_json = serde_json::to_string(stored)
            .map_err(|e| AppError::Internal(format!("cannot serialise request: {e}")))?;
        sqlx::query(
            "INSERT INTO transfers (id, kind, source, destination, request_json, state, bytes, \
             total_bytes, error, created_at, started_at, completed_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&job.id)
        .bind(to_db_enum(&job.kind))
        .bind(endpoint_display(&job.source))
        .bind(endpoint_display(&job.destination))
        .bind(request_json)
        .bind(to_db_enum(&job.state))
        .bind(db_bytes(job.bytes))
        .bind(job.total_bytes.map(db_bytes))
        .bind(job.error.as_ref().map(|e| e.message.clone()))
        .bind(job.created_at)
        .bind(job.started_at)
        .bind(job.completed_at)
        .execute(&self.deps.pool)
        .await?;
        Ok(())
    }

    /// Emit the event and write the job's *current* state to the database.
    pub(super) async fn publish(&self, job: &TransferJob) {
        {
            let g = self.inner.lock().unwrap();
            // A snapshot whose state has since moved on is superseded: the
            // transition that moved it publishes its own (newer) event, so a
            // stale one (e.g. Cancelling after a terminal state) is dropped.
            let superseded = g
                .jobs
                .iter()
                .find(|e| e.job.id == job.id)
                .is_some_and(|e| e.job.state != job.state);
            if !superseded {
                self.outbox
                    .lock()
                    .unwrap()
                    .push_back(AppEvent::TransferJob(job.clone()));
            }
        }
        self.flush_events();
        self.persist(&job.id).await;
    }

    /// Deliver queued job events to the sink in order. Callers queue events
    /// while holding the state lock; the sink itself is never called under it.
    /// One drainer at a time keeps queue order == delivery order.
    fn flush_events(&self) {
        loop {
            let Ok(_baton) = self.drain.try_lock() else {
                return; // the active drainer re-checks the queue before leaving
            };
            while let Some(ev) = {
                let next = self.outbox.lock().unwrap().pop_front();
                next
            } {
                self.deps.events.emit(ev);
            }
            drop(_baton);
            if self.outbox.lock().unwrap().is_empty() {
                return;
            }
        }
    }

    async fn persist(&self, id: &str) {
        let _g = self.persist_lock.lock().await;
        let Some(job) = self
            .inner
            .lock()
            .unwrap()
            .jobs
            .iter()
            .find(|e| e.job.id == id)
            .map(|e| e.job.clone())
        else {
            return;
        };
        self.write_row(&job).await;
    }

    async fn write_row(&self, job: &TransferJob) {
        let res = sqlx::query(
            "UPDATE transfers SET state = ?, bytes = ?, total_bytes = ?, error = ?, \
             started_at = ?, completed_at = ? WHERE id = ?",
        )
        .bind(to_db_enum(&job.state))
        .bind(db_bytes(job.bytes))
        .bind(job.total_bytes.map(db_bytes))
        .bind(job.error.as_ref().map(|e| e.message.clone()))
        .bind(job.started_at)
        .bind(job.completed_at)
        .bind(&job.id)
        .execute(&self.deps.pool)
        .await;
        if let Err(e) = res {
            tracing::warn!(error = %e, "could not persist transfer state");
        }
    }

    /// Housekeeping once a job reached a terminal state.
    fn after_terminal(&self, job: &TransferJob) {
        if job.kind == TransferKind::Open {
            if let Endpoint::Local { path } = &job.destination {
                if let Some(dir) = Path::new(path).parent() {
                    self.deps.temp.release(dir);
                }
            }
        }
    }

    // ------------------------------------------------------------------
    // Scheduler and poller
    // ------------------------------------------------------------------

    /// Make sure the poller task runs (spawning it if needed) or wake it.
    fn kick(self: &Arc<Self>) {
        let mut g = self.inner.lock().unwrap();
        if g.closed {
            return;
        }
        if g.poller_running {
            self.wake.notify_one();
            return;
        }
        g.poller_running = true;
        let me = self.clone();
        g.poller = Some(tokio::spawn(async move { me.run_poller().await }));
    }

    fn has_work(g: &Inner) -> bool {
        g.jobs.iter().any(|e| !e.job.state.is_terminal())
    }

    async fn run_poller(self: Arc<Self>) {
        let mut last_poll: Option<tokio::time::Instant> = None;
        loop {
            self.schedule().await;
            if last_poll.map_or(true, |t| t.elapsed() >= self.poll_interval) {
                self.poll().await;
                last_poll = Some(tokio::time::Instant::now());
                // A finished job frees a slot.
                self.schedule().await;
            }
            {
                let mut g = self.inner.lock().unwrap();
                if g.closed || !Self::has_work(&g) {
                    g.poller_running = false;
                    g.poller = None;
                    return;
                }
            }
            let wait = self
                .poll_interval
                .saturating_sub(last_poll.map(|t| t.elapsed()).unwrap_or_default());
            tokio::select! {
                _ = tokio::time::sleep(wait) => {}
                _ = self.wake.notified() => {}
            }
        }
    }

    /// Start queued jobs while fewer than `transfer_concurrency` are active.
    /// The limit is re-read from preferences on every pass.
    async fn schedule(&self) {
        loop {
            let cap = self.deps.prefs.get().transfer_concurrency.clamp(1, 8) as usize;
            let next = {
                let mut g = self.inner.lock().unwrap();
                let active = g
                    .jobs
                    .iter()
                    .filter(|e| {
                        matches!(
                            e.job.state,
                            TransferState::Starting
                                | TransferState::Running
                                | TransferState::Cancelling
                        )
                    })
                    .count();
                if g.closed || active >= cap {
                    None
                } else {
                    g.jobs
                        .iter_mut()
                        .find(|e| e.job.state == TransferState::Queued)
                        .map(|e| {
                            e.job.state = TransferState::Starting;
                            e.job.started_at = Some(now_ms());
                            (e.job.clone(), job_op(&e.job), e.group.clone())
                        })
                }
            };
            let Some((job, op, group)) = next else { break };
            self.publish(&job).await;
            self.start_one(&job.id, op, &group).await;
        }
    }

    async fn start_one(&self, id: &str, op: JobOp, group: &str) {
        match self.deps.api.start_job(op, group).await {
            Ok(handle) => {
                let (job, cancel_now) = {
                    let mut g = self.inner.lock().unwrap();
                    let Some(e) = g.jobs.iter_mut().find(|e| e.job.id == id) else {
                        return;
                    };
                    e.handle = Some(handle);
                    let cancelling = e.job.state == TransferState::Cancelling;
                    if !cancelling {
                        e.job.state = TransferState::Running;
                    }
                    (e.job.clone(), cancelling)
                };
                self.publish(&job).await;
                if cancel_now {
                    if let Err(e) = self.deps.api.stop_job(handle).await {
                        tracing::warn!(error = %e, "stop_job failed");
                    }
                }
            }
            Err(err) => {
                let cancelling = self
                    .inner
                    .lock()
                    .unwrap()
                    .jobs
                    .iter()
                    .any(|e| e.job.id == id && e.job.state == TransferState::Cancelling);
                let (state, err) = if cancelling {
                    (TransferState::Cancelled, None)
                } else if matches!(err, AppError::RcTerminated(_)) {
                    (TransferState::Interrupted, Some(err))
                } else {
                    (TransferState::Failed, Some(err))
                };
                self.settle(id, state, err, None).await;
            }
        }
    }

    /// One poll pass over every started job, then one throughput sample.
    async fn poll(&self) {
        let targets: Vec<(String, RcJobHandle, String)> = {
            let g = self.inner.lock().unwrap();
            g.jobs
                .iter()
                .filter(|e| {
                    matches!(
                        e.job.state,
                        TransferState::Running | TransferState::Cancelling
                    )
                })
                .filter_map(|e| e.handle.map(|h| (e.job.id.clone(), h, e.group.clone())))
                .collect()
        };
        for (id, handle, group) in targets {
            match self.deps.api.job_status(handle).await {
                Ok(status) => {
                    // Stats failures are not job failures: keep what we have.
                    let stats = self.deps.api.group_stats(&group).await.ok();
                    if status.finished {
                        self.finalize(&id, &group, status, stats).await;
                    } else {
                        self.apply_progress(&id, stats.as_ref());
                    }
                }
                Err(e) => self.poll_error(&id, handle, e).await,
            }
        }
        self.record_sample();
    }

    async fn poll_error(&self, id: &str, handle: RcJobHandle, err: AppError) {
        let lost = matches!(err, AppError::RcTerminated(_) | AppError::NotFound(_));
        let give_up = lost || {
            let mut g = self.inner.lock().unwrap();
            match g.jobs.iter_mut().find(|e| e.job.id == id) {
                Some(e) => {
                    e.poll_failures += 1;
                    e.poll_failures >= MAX_POLL_FAILURES
                }
                None => return,
            }
        };
        if !give_up {
            tracing::debug!(error = %err, "job status poll failed; will retry");
            return;
        }
        if !lost {
            let _ = self.deps.api.stop_job(handle).await;
        }
        let cancelling = self
            .inner
            .lock()
            .unwrap()
            .jobs
            .iter()
            .any(|e| e.job.id == id && e.job.state == TransferState::Cancelling);
        if cancelling {
            // The user asked to stop it and it is gone: that is a cancel.
            self.settle(id, TransferState::Cancelled, None, None).await;
        } else {
            let err = if matches!(err, AppError::RcTerminated(_)) {
                err
            } else {
                AppError::RcTerminated(format!("lost contact with the transfer: {err}"))
            };
            self.settle(id, TransferState::Interrupted, Some(err), None)
                .await;
        }
    }

    fn apply_progress(&self, id: &str, stats: Option<&RcGroupStats>) {
        let Some(stats) = stats else { return };
        let changed = {
            let mut g = self.inner.lock().unwrap();
            let Some(e) = g.jobs.iter_mut().find(|e| e.job.id == id) else {
                return;
            };
            e.poll_failures = 0;
            if e.job.state == TransferState::Cancelling {
                return;
            }
            let before = e.job.clone();
            apply_stats(&mut e.job, stats, true);
            let changed = (e.job != before).then(|| e.job.clone());
            if let Some(job) = &changed {
                // Queued under the state lock so it cannot overtake a newer
                // state change. Progress is not persisted per tick.
                self.outbox
                    .lock()
                    .unwrap()
                    .push_back(AppEvent::TransferJob(job.clone()));
            }
            changed
        };
        if changed.is_some() {
            self.flush_events();
        }
    }

    /// The rclone job reported finished.
    async fn finalize(
        &self,
        id: &str,
        group: &str,
        status: RcJobStatus,
        stats: Option<RcGroupStats>,
    ) {
        let Some(state_now) = self
            .inner
            .lock()
            .unwrap()
            .jobs
            .iter()
            .find(|e| e.job.id == id)
            .map(|e| e.job.state)
        else {
            return;
        };
        let (state, error) = if status.success {
            (TransferState::Completed, None)
        } else if state_now == TransferState::Cancelling {
            (TransferState::Cancelled, None)
        } else {
            let message = status
                .error
                .clone()
                .filter(|m| !m.trim().is_empty())
                .or_else(|| stats.as_ref().and_then(|s| s.last_error.clone()))
                .unwrap_or_default();
            (TransferState::Failed, Some(classify_rc_error(&message)))
        };
        self.settle(id, state, error, stats.as_ref()).await;
        if let Err(e) = self.deps.api.delete_group_stats(group).await {
            tracing::debug!(error = %e, "delete_group_stats failed");
        }
    }

    /// Move a job to a terminal state: cache mutations first (so a UI
    /// refresh sees invalidated data), the open step for `Open` jobs, then
    /// state, persistence and the event.
    async fn settle(
        &self,
        id: &str,
        mut state: TransferState,
        mut error: Option<AppError>,
        stats: Option<&RcGroupStats>,
    ) {
        let Some((snapshot, had_handle)) = self
            .inner
            .lock()
            .unwrap()
            .jobs
            .iter()
            .find(|e| e.job.id == id)
            .map(|e| (e.job.clone(), e.handle.is_some()))
        else {
            return;
        };
        if snapshot.state.is_terminal() {
            return;
        }
        if state == TransferState::Completed {
            for m in success_mutations(&snapshot) {
                self.deps.invalidator.apply_mutation(m).await;
            }
            if snapshot.kind == TransferKind::Open {
                if let Err(e) = self.open_downloaded(&snapshot).await {
                    state = TransferState::Failed;
                    error = Some(e);
                }
            }
        } else if had_handle {
            // Part of the work may have been applied before it stopped.
            for m in partial_mutations(&snapshot) {
                self.deps.invalidator.apply_mutation(m).await;
            }
        }
        let job = {
            let mut g = self.inner.lock().unwrap();
            let Some(e) = g.jobs.iter_mut().find(|e| e.job.id == id) else {
                return;
            };
            if e.job.state.is_terminal() {
                return;
            }
            // A cancelled job keeps its last real stats; never invent more.
            if let Some(stats) = stats.filter(|_| state != TransferState::Cancelled) {
                apply_stats(&mut e.job, stats, false);
            }
            finish_job(&mut e.job, state, error);
            e.job.clone()
        };
        self.publish(&job).await;
        self.after_terminal(&job);
    }

    async fn open_downloaded(&self, job: &TransferJob) -> AppResult<()> {
        let Endpoint::Local { path } = &job.destination else {
            return Err(AppError::Internal("open job without a local file".into()));
        };
        let path = PathBuf::from(path);
        let opener = self.deps.opener.clone();
        blocking(move || opener.open_path(&path))
            .await?
            .map_err(|e| AppError::TempFile(redact(&e.to_string())))
    }

    pub(super) fn record_sample(&self) {
        let sample = {
            let mut g = self.inner.lock().unwrap();
            let mut s = ThroughputSample {
                at: now_ms(),
                upload_bps: 0.0,
                download_bps: 0.0,
                other_bps: 0.0,
                active_jobs: 0,
            };
            for e in g.jobs.iter().filter(|e| {
                matches!(
                    e.job.state,
                    TransferState::Starting | TransferState::Running | TransferState::Cancelling
                )
            }) {
                s.active_jobs += 1;
                let speed = e.job.speed.unwrap_or(0.0);
                match e.job.kind {
                    TransferKind::Upload => s.upload_bps += speed,
                    TransferKind::Download | TransferKind::Open => s.download_bps += speed,
                    TransferKind::Copy | TransferKind::Move => s.other_bps += speed,
                }
            }
            g.samples.push_back(s.clone());
            while g.samples.len() > SAMPLE_CAPACITY {
                g.samples.pop_front();
            }
            s
        };
        self.deps.events.emit(AppEvent::TransferStats(sample));
    }

    /// Test hook: finish a job in memory without persisting it.
    #[cfg(test)]
    pub(crate) fn force_terminal_unpersisted(&self, id: &str) {
        let mut g = self.inner.lock().unwrap();
        let e = g.jobs.iter_mut().find(|e| e.job.id == id).unwrap();
        finish_job(&mut e.job, TransferState::Completed, None);
    }

    #[cfg(test)]
    pub(crate) fn poller_running(&self) -> bool {
        self.inner.lock().unwrap().poller_running
    }
}

// ----------------------------------------------------------------------
// Free helpers
// ----------------------------------------------------------------------

/// Set a terminal state (and clear live-progress fields).
fn finish_job(job: &mut TransferJob, state: TransferState, error: Option<AppError>) {
    job.state = state;
    job.completed_at = Some(now_ms());
    job.speed = None;
    job.eta_secs = None;
    job.current_file = None;
    job.error = error.as_ref().map(AppError::to_dto);
    job.retryable = match state {
        TransferState::Failed => job.error.as_ref().is_some_and(|e| e.retryable),
        TransferState::Interrupted | TransferState::Cancelled => true,
        _ => false,
    };
}

/// Map rclone's group stats onto the job. Nothing is invented: values rclone
/// did not report stay `None`.
fn apply_stats(job: &mut TransferJob, stats: &RcGroupStats, live: bool) {
    job.bytes = stats.bytes;
    if stats.total_bytes.is_some() {
        job.total_bytes = stats.total_bytes;
    }
    let elapsed = (stats.elapsed_secs > 0.0).then_some(stats.elapsed_secs);
    job.elapsed_ms = elapsed.map(|s| (s * 1000.0) as i64);
    job.average_speed = elapsed
        .filter(|s| *s >= 1.0)
        .map(|s| stats.bytes as f64 / s);
    job.files_done = Some(stats.transfers);
    job.files_total = stats.total_transfers;
    if live {
        job.speed = Some(stats.speed);
        job.eta_secs = stats.eta_secs;
        job.current_file = stats.transferring.first().map(|t| t.name.clone());
    } else {
        job.speed = None;
        job.eta_secs = None;
        job.current_file = None;
    }
}

fn job_op(job: &TransferJob) -> JobOp {
    let (src, dst) = (job.source.clone(), job.destination.clone());
    match (job.kind, job.is_dir) {
        (TransferKind::Move, true) => JobOp::MoveDir { src, dst },
        (TransferKind::Move, false) => JobOp::MoveFile { src, dst },
        (_, true) => JobOp::CopyDir { src, dst },
        (_, false) => JobOp::CopyFile { src, dst },
    }
}

/// Cache mutations for a job rclone reported successful.
fn success_mutations(job: &TransferJob) -> Vec<Mutation> {
    match (job.kind, &job.source, &job.destination) {
        (TransferKind::Upload | TransferKind::Copy, _, Endpoint::Remote { location: dst }) => {
            vec![Mutation::Created {
                location: dst.clone(),
                is_dir: job.is_dir,
            }]
        }
        (
            TransferKind::Move,
            Endpoint::Remote { location: src },
            Endpoint::Remote { location: dst },
        ) => {
            if src.remote == dst.remote {
                vec![Mutation::Moved {
                    from: src.clone(),
                    to: dst.clone(),
                    is_dir: job.is_dir,
                }]
            } else {
                vec![
                    Mutation::Deleted {
                        location: src.clone(),
                        is_dir: job.is_dir,
                    },
                    Mutation::Created {
                        location: dst.clone(),
                        is_dir: job.is_dir,
                    },
                ]
            }
        }
        // Downloads only touch the local disk.
        _ => vec![],
    }
}

/// Invalidation for a job that started but did not complete.
fn partial_mutations(job: &TransferJob) -> Vec<Mutation> {
    let mut out = Vec::new();
    if let Endpoint::Remote { location } = &job.destination {
        out.push(Mutation::DirectoryChanged {
            location: location.parent().unwrap_or_else(|| location.clone()),
        });
    }
    if job.kind == TransferKind::Move {
        if let Endpoint::Remote { location } = &job.source {
            out.push(Mutation::DirectoryChanged {
                location: location.parent().unwrap_or_else(|| location.clone()),
            });
        }
    }
    out
}

/// Structural checks shared by `enqueue` and `check_conflicts`. Returns the
/// request with remote paths re-validated.
fn validate_request(request: TransferRequest) -> AppResult<TransferRequest> {
    if request.sources.is_empty() {
        return Err(AppError::InvalidInput("no sources to transfer".into()));
    }
    let all_local = request
        .sources
        .iter()
        .all(|s| matches!(s, Endpoint::Local { .. }));
    let all_remote = request
        .sources
        .iter()
        .all(|s| matches!(s, Endpoint::Remote { .. }));
    let dest_remote = matches!(request.destination, Endpoint::Remote { .. });
    let consistent = match request.kind {
        TransferKind::Upload => all_local && dest_remote,
        TransferKind::Download | TransferKind::Open => all_remote && !dest_remote,
        TransferKind::Copy | TransferKind::Move => all_remote && dest_remote,
    };
    if !consistent {
        return Err(AppError::InvalidInput(format!(
            "sources and destination do not match a {:?} transfer",
            request.kind
        )));
    }
    let sources = request
        .sources
        .into_iter()
        .map(validate_endpoint)
        .collect::<AppResult<Vec<_>>>()?;
    let destination = validate_endpoint(request.destination)?;
    for s in &sources {
        match s {
            Endpoint::Remote { location } if location.is_root() => {
                return Err(AppError::InvalidInput(
                    "a remote root cannot be transferred as an item".into(),
                ))
            }
            Endpoint::Local { path } if Path::new(path).file_name().is_none() => {
                return Err(AppError::InvalidInput(format!(
                    "{path:?} has no file name to transfer"
                )))
            }
            _ => {}
        }
        // Never copy or move a folder into itself.
        if let (Endpoint::Remote { location: s }, Endpoint::Remote { location: d }) =
            (s, &destination)
        {
            if s.is_ancestor_or_self(d) {
                return Err(AppError::InvalidInput(format!(
                    "cannot transfer {} into itself",
                    s.display()
                )));
            }
        }
    }
    Ok(TransferRequest {
        sources,
        destination,
        ..request
    })
}

fn validate_endpoint(e: Endpoint) -> AppResult<Endpoint> {
    match e {
        Endpoint::Remote { location } => Ok(Endpoint::Remote {
            location: location.validated()?,
        }),
        Endpoint::Local { path } => {
            let p = Path::new(&path);
            let bad = !p.is_absolute()
                || path.chars().any(|c| c.is_control())
                || p.components().any(|c| matches!(c, Component::ParentDir));
            if bad {
                return Err(AppError::InvalidInput(format!(
                    "local paths must be absolute and normalised: {path:?}"
                )));
            }
            Ok(Endpoint::Local { path })
        }
    }
}

fn source_name(source: &Endpoint) -> AppResult<String> {
    match source {
        Endpoint::Remote { location } if !location.is_root() => Ok(location.name().to_string()),
        Endpoint::Local { path } => Path::new(path)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .ok_or_else(|| AppError::InvalidInput(format!("{path:?} has no file name"))),
        _ => Err(AppError::InvalidInput("source has no name".into())),
    }
}

/// `destination/<name>` for a source (or for a forced name).
fn derive_dest(
    source: &Endpoint,
    dest_dir: &Endpoint,
    forced_name: Option<&str>,
) -> AppResult<(String, Endpoint)> {
    let name = match forced_name {
        Some(n) => n.to_string(),
        None => source_name(source)?,
    };
    let dest = match dest_dir {
        Endpoint::Remote { location } => Endpoint::Remote {
            location: location.join(&name)?,
        },
        Endpoint::Local { path } => {
            // A remote name must stay one component on this OS (e.g. a
            // backslash on Windows would otherwise escape the directory).
            let mut comps = Path::new(&name).components();
            let single = matches!(
                (comps.next(), comps.next()),
                (Some(Component::Normal(_)), None)
            );
            if !single {
                return Err(AppError::InvalidInput(format!(
                    "{name:?} cannot be used as a local file name"
                )));
            }
            // Reserved device names, ADS colons, trailing dots etc. are
            // neutralised exactly as for temp opens.
            let safe = sanitize_file_name(&name);
            return Ok((
                safe.clone(),
                Endpoint::Local {
                    path: Path::new(path).join(&safe).to_string_lossy().into_owned(),
                },
            ));
        }
    };
    Ok((name, dest))
}

fn endpoint_display(e: &Endpoint) -> String {
    match e {
        Endpoint::Local { path } => path.clone(),
        Endpoint::Remote { location } => location.display(),
    }
}

fn to_db_enum<T: Serialize>(v: &T) -> String {
    match serde_json::to_value(v) {
        Ok(serde_json::Value::String(s)) => s,
        _ => String::new(),
    }
}

fn from_db_enum<T: for<'de> Deserialize<'de>>(s: &str) -> AppResult<T> {
    serde_json::from_value(serde_json::Value::String(s.to_string()))
        .map_err(|_| AppError::Internal(format!("unknown stored value {s:?}")))
}

fn db_bytes(b: u64) -> i64 {
    i64::try_from(b).unwrap_or(i64::MAX)
}

fn system_time_ms(t: std::time::SystemTime) -> Timestamp {
    t.duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Run blocking filesystem work off the async executor.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> AppResult<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| AppError::Internal(format!("background task failed: {e}")))
}

#[cfg(test)]
mod derive_dest_tests {
    use super::*;

    fn local_dest(name: &str) -> AppResult<String> {
        let src = Endpoint::Remote {
            location: crate::models::RemotePath::new("r", "dir/file").unwrap(),
        };
        let dir = Endpoint::Local {
            path: "/dl".to_string(),
        };
        derive_dest(&src, &dir, Some(name)).map(|(_, d)| match d {
            Endpoint::Local { path } => path,
            Endpoint::Remote { .. } => unreachable!(),
        })
    }

    #[test]
    fn local_download_names_are_sanitised() {
        let p = |n: &str| Path::new("/dl").join(n).to_string_lossy().into_owned();
        assert_eq!(local_dest("a:stream").unwrap(), p("a_stream"));
        assert_eq!(local_dest("CON").unwrap(), p("_CON"));
        assert_eq!(local_dest("x.").unwrap(), p("x"));
        assert!(local_dest("../evil").is_err());
        assert_eq!(local_dest("ok.txt").unwrap(), p("ok.txt"));
    }
}
