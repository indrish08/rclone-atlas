//! Tests for the transfer engine, file operations and temp files. They run
//! against `FakeRclone` (optionally wrapped to inject stats/failures) and an
//! in-memory database, with a short real poll interval.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use sqlx::SqlitePool;

use super::names::{dangerous_extension, keep_both_name};
use super::*;
use crate::error::{AppError, AppResult, ErrorKind};
use crate::events::{AppEvent, CacheInvalidator, FileOpener, Mutation, RecordingEventSink};
use crate::models::*;
use crate::prefs::PrefsService;
use crate::rclone::*;
use crate::testing::FakeRclone;

// ---------------------------------------------------------------------
// Test doubles
// ---------------------------------------------------------------------

#[derive(Default)]
struct RecInvalidator(Mutex<Vec<Mutation>>);

#[async_trait]
impl CacheInvalidator for RecInvalidator {
    async fn apply_mutation(&self, m: Mutation) {
        self.0.lock().unwrap().push(m);
    }
}
impl RecInvalidator {
    fn take(&self) -> Vec<Mutation> {
        std::mem::take(&mut *self.0.lock().unwrap())
    }
}

#[derive(Default)]
struct RecOpener {
    opened: Mutex<Vec<PathBuf>>,
    fail: std::sync::atomic::AtomicBool,
}
impl FileOpener for RecOpener {
    fn open_path(&self, path: &Path) -> AppResult<()> {
        if self.fail.load(Ordering::SeqCst) {
            return Err(AppError::Internal("no handler".into()));
        }
        self.opened.lock().unwrap().push(path.to_path_buf());
        Ok(())
    }
}

/// `FakeRclone` plus injectable group stats and failures.
struct TestApi {
    inner: Arc<FakeRclone>,
    stats: Mutex<Option<RcGroupStats>>,
    start_error: Mutex<Option<AppError>>,
}

#[async_trait]
impl RcloneApi for TestApi {
    async fn list_remotes(&self) -> AppResult<Vec<RemoteSummary>> {
        self.inner.list_remotes().await
    }
    async fn fs_info(&self, remote: &str) -> AppResult<RemoteCapabilities> {
        self.inner.fs_info(remote).await
    }
    async fn list_dir(&self, dir: &RemotePath) -> AppResult<Vec<FileEntry>> {
        self.inner.list_dir(dir).await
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
        if let Some(e) = self.start_error.lock().unwrap().clone() {
            return Err(e);
        }
        self.inner.start_job(op, group).await
    }
    async fn job_status(&self, job: RcJobHandle) -> AppResult<RcJobStatus> {
        self.inner.job_status(job).await
    }
    async fn stop_job(&self, job: RcJobHandle) -> AppResult<()> {
        self.inner.stop_job(job).await
    }
    async fn group_stats(&self, group: &str) -> AppResult<RcGroupStats> {
        let over = self.stats.lock().unwrap().clone();
        match over {
            Some(s) => Ok(s),
            None => self.inner.group_stats(group).await,
        }
    }
    async fn delete_group_stats(&self, group: &str) -> AppResult<()> {
        self.inner.delete_group_stats(group).await
    }
}

struct H {
    fake: Arc<FakeRclone>,
    api: Arc<TestApi>,
    mgr: Arc<TransferManager>,
    events: Arc<RecordingEventSink>,
    inv: Arc<RecInvalidator>,
    opener: Arc<RecOpener>,
    prefs: Arc<PrefsService>,
    temp: Arc<TempFiles>,
    pool: SqlitePool,
    tmp: tempfile::TempDir,
}

async fn harness(concurrency: u32) -> H {
    harness_with(concurrency, Duration::from_millis(10), 1 << 30).await
}

async fn harness_with(concurrency: u32, poll: Duration, temp_limit: u64) -> H {
    let pool = crate::db::open_in_memory().await.unwrap();
    let fake = Arc::new(FakeRclone::new());
    fake.add_remote("r");
    fake.add_remote("s");
    let api = Arc::new(TestApi {
        inner: fake.clone(),
        stats: Mutex::new(None),
        start_error: Mutex::new(None),
    });
    let prefs = PrefsService::with_prefs(
        pool.clone(),
        Preferences {
            transfer_concurrency: concurrency,
            ..Default::default()
        },
    );
    let tmp = tempfile::tempdir().unwrap();
    let temp = TempFiles::new(tmp.path().join("temp"), temp_limit);
    let events = Arc::new(RecordingEventSink::default());
    let inv = Arc::new(RecInvalidator::default());
    let opener = Arc::new(RecOpener::default());
    let mgr = TransferManager::with_poll_interval(
        TransferDeps {
            pool: pool.clone(),
            api: api.clone(),
            events: events.clone(),
            invalidator: inv.clone(),
            opener: opener.clone(),
            prefs: prefs.clone(),
            temp: temp.clone(),
        },
        poll,
    );
    H {
        fake,
        api,
        mgr,
        events,
        inv,
        opener,
        prefs,
        temp,
        pool,
        tmp,
    }
}

async fn wait_for(what: &str, mut f: impl FnMut() -> bool) {
    for _ in 0..1000 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("timed out waiting for {what}");
}

fn rp(remote: &str, path: &str) -> RemotePath {
    RemotePath::new(remote, path).unwrap()
}
fn remote(remote: &str, path: &str) -> Endpoint {
    Endpoint::Remote {
        location: rp(remote, path),
    }
}
fn local(p: &Path) -> Endpoint {
    Endpoint::Local {
        path: p.to_string_lossy().into_owned(),
    }
}
fn req(
    kind: TransferKind,
    sources: Vec<Endpoint>,
    destination: Endpoint,
    conflict: ConflictPolicy,
) -> TransferRequest {
    TransferRequest {
        kind,
        sources,
        destination,
        conflict,
    }
}
fn copy_req(sources: &[&str], dest: &str, conflict: ConflictPolicy) -> TransferRequest {
    req(
        TransferKind::Copy,
        sources.iter().map(|p| remote("r", p)).collect(),
        remote("r", dest),
        conflict,
    )
}

impl H {
    fn job(&self, id: &str) -> TransferJob {
        self.mgr
            .list()
            .into_iter()
            .find(|j| j.id == id)
            .expect("job in list")
    }
    async fn wait_state(&self, id: &str, state: TransferState) {
        wait_for(&format!("{id} -> {state:?}"), || {
            self.job(id).state == state
        })
        .await;
    }
    fn count(&self, state: TransferState) -> usize {
        self.mgr.list().iter().filter(|j| j.state == state).count()
    }
}

fn err_kind(j: &TransferJob) -> ErrorKind {
    j.error.as_ref().expect("job has error").kind
}

// ---------------------------------------------------------------------
// Names
// ---------------------------------------------------------------------

#[test]
fn sanitises_file_names() {
    let s = sanitize_file_name;
    assert_eq!(s("report.pdf"), "report.pdf");
    assert_eq!(s("..\\..\\evil.txt"), "....evil.txt");
    assert_eq!(s("a/b/c.txt"), "abc.txt");
    assert_eq!(s("CON"), "_CON");
    assert_eq!(s("nul.txt"), "_nul.txt");
    assert_eq!(s("com1.tar.gz"), "_com1.tar.gz");
    assert_eq!(s("COM10.txt"), "COM10.txt");
    assert_eq!(s("name. . "), "name");
    assert_eq!(s("a\u{0}b\u{7}c"), "abc");
    assert_eq!(s("a<b>:c|d?e*f\"g"), "a_b__c_d_e_f_g");
    assert_eq!(s(".."), "file");
    assert_eq!(s(""), "file");
    assert_eq!(s("   "), "file");
    assert_eq!(s("///"), "file");
    let long = format!("{}.txt", "é".repeat(400));
    let out = s(&long);
    assert!(out.len() <= 200 && out.ends_with(".txt"), "{}", out.len());
    for n in ["x/../y", "C:\\Windows\\a.exe", "/etc/passwd"] {
        let out = s(n);
        assert!(!out.contains('/') && !out.contains('\\') && !out.contains(':'));
    }
}

#[test]
fn dangerous_extensions_are_detected() {
    for n in [
        "a.exe",
        "A.EXE",
        "x.ps1",
        "t.JS",
        "p.docx.lnk",
        "s.sh",
        "m.msi",
    ] {
        assert!(dangerous_extension(n).is_some(), "{n}");
    }
    for n in ["a.pdf", "exe", "notes.txt", "photo.jpeg", "archive.zip"] {
        assert!(dangerous_extension(n).is_none(), "{n}");
    }
}

#[test]
fn keep_both_naming() {
    assert_eq!(keep_both_name("a.txt", false, 1), "a (1).txt");
    assert_eq!(keep_both_name("a.tar.gz", false, 2), "a.tar (2).gz");
    assert_eq!(keep_both_name("noext", false, 1), "noext (1)");
    assert_eq!(keep_both_name(".bashrc", false, 1), ".bashrc (1)");
    assert_eq!(keep_both_name("dir.d", true, 3), "dir.d (3)");
    assert_eq!(keep_both_name("trailing.", false, 1), "trailing. (1)");
}

// ---------------------------------------------------------------------
// Basic flow
// ---------------------------------------------------------------------

#[tokio::test]
async fn upload_completes_persists_and_invalidates() {
    let h = harness(2).await;
    h.fake.add_dir("r", "dst");
    let src = h.tmp.path().join("f.txt");
    std::fs::write(&src, "hi").unwrap();
    let jobs = h
        .mgr
        .enqueue(req(
            TransferKind::Upload,
            vec![local(&src)],
            remote("r", "dst"),
            ConflictPolicy::Error,
        ))
        .await
        .unwrap();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].state, TransferState::Queued);
    assert_eq!(jobs[0].destination, remote("r", "dst/f.txt"));
    assert_eq!(jobs[0].label, "f.txt");
    let id = jobs[0].id.clone();
    h.wait_state(&id, TransferState::Completed).await;
    let j = h.job(&id);
    assert_eq!(j.bytes, 1024);
    assert!(j.completed_at.is_some() && j.started_at.is_some());
    assert!(j.error.is_none() && !j.retryable);
    assert!(h.fake.exists("r", "dst/f.txt"));
    assert_eq!(
        h.inv.take(),
        vec![Mutation::Created {
            location: rp("r", "dst/f.txt"),
            is_dir: false
        }]
    );
    let hist = h.mgr.history(10).await.unwrap();
    assert_eq!(hist.len(), 1);
    assert_eq!(hist[0].state, TransferState::Completed);
    assert_eq!(hist[0].bytes, 1024);
    assert_eq!(hist[0].destination, "r:dst/f.txt");
    // Events were emitted for the state changes.
    let states: Vec<TransferState> = h
        .events
        .take()
        .into_iter()
        .filter_map(|e| match e {
            AppEvent::TransferJob(j) => Some(j.state),
            _ => None,
        })
        .collect();
    assert_eq!(states.first(), Some(&TransferState::Queued));
    assert_eq!(states.last(), Some(&TransferState::Completed));
    assert!(states.contains(&TransferState::Running));
}

#[tokio::test]
async fn poller_stops_when_idle() {
    let h = harness(2).await;
    h.fake.add_file("r", "a.txt", 5);
    h.fake.add_dir("r", "d");
    let jobs = h
        .mgr
        .enqueue(copy_req(&["a.txt"], "d", ConflictPolicy::Error))
        .await
        .unwrap();
    h.wait_state(&jobs[0].id, TransferState::Completed).await;
    wait_for("poller to stop", || !h.mgr.poller_running()).await;
    // Idle: the sample count no longer grows.
    let n = h.mgr.speed_history().len();
    tokio::time::sleep(Duration::from_millis(60)).await;
    assert_eq!(h.mgr.speed_history().len(), n);
    // And it restarts on demand.
    h.fake.add_file("r", "b.txt", 5);
    let jobs = h
        .mgr
        .enqueue(copy_req(&["b.txt"], "d", ConflictPolicy::Error))
        .await
        .unwrap();
    h.wait_state(&jobs[0].id, TransferState::Completed).await;
}

#[tokio::test]
async fn validates_endpoints_and_kinds() {
    let h = harness(2).await;
    h.fake.add_file("r", "a.txt", 1);
    let abs = h.tmp.path().to_path_buf();
    let bad = [
        // upload must be local -> remote
        req(
            TransferKind::Upload,
            vec![remote("r", "a.txt")],
            remote("r", ""),
            ConflictPolicy::Error,
        ),
        // download must be remote -> local
        req(
            TransferKind::Download,
            vec![remote("r", "a.txt")],
            remote("r", ""),
            ConflictPolicy::Error,
        ),
        // copy cannot involve local
        req(
            TransferKind::Copy,
            vec![local(&abs)],
            remote("r", ""),
            ConflictPolicy::Error,
        ),
        // relative local path
        req(
            TransferKind::Upload,
            vec![Endpoint::Local {
                path: "relative/file".into(),
            }],
            remote("r", ""),
            ConflictPolicy::Error,
        ),
        // traversal in a local path
        req(
            TransferKind::Download,
            vec![remote("r", "a.txt")],
            Endpoint::Local {
                path: format!("{}/../x", abs.display()),
            },
            ConflictPolicy::Error,
        ),
        // non-canonical remote path
        req(
            TransferKind::Copy,
            vec![Endpoint::Remote {
                location: RemotePath {
                    remote: "r".into(),
                    path: "a//b".into(),
                },
            }],
            remote("r", ""),
            ConflictPolicy::Error,
        ),
        // remote root as a source
        req(
            TransferKind::Copy,
            vec![remote("r", "")],
            remote("s", ""),
            ConflictPolicy::Error,
        ),
        // no sources
        req(
            TransferKind::Copy,
            vec![],
            remote("r", ""),
            ConflictPolicy::Error,
        ),
        // Open is internal
        req(
            TransferKind::Open,
            vec![remote("r", "a.txt")],
            local(&abs),
            ConflictPolicy::Error,
        ),
    ];
    for r in bad {
        let e = h.mgr.enqueue(r.clone()).await.unwrap_err();
        assert!(matches!(e, AppError::InvalidInput(_)), "{r:?} -> {e:?}");
    }
    // A folder cannot go into itself.
    h.fake.add_dir("r", "f/sub");
    let e = h
        .mgr
        .enqueue(copy_req(&["f"], "f/sub", ConflictPolicy::Error))
        .await
        .unwrap_err();
    assert!(matches!(e, AppError::InvalidInput(_)));
    assert!(h.mgr.list().is_empty());
}

#[tokio::test]
async fn missing_source_becomes_failed_item() {
    let h = harness(2).await;
    h.fake.add_file("r", "ok.txt", 1);
    h.fake.add_dir("r", "d");
    let jobs = h
        .mgr
        .enqueue(copy_req(
            &["nope.txt", "ok.txt"],
            "d",
            ConflictPolicy::Error,
        ))
        .await
        .unwrap();
    assert_eq!(jobs[0].state, TransferState::Failed);
    assert_eq!(err_kind(&jobs[0]), ErrorKind::NotFound);
    h.wait_state(&jobs[1].id, TransferState::Completed).await;
}

#[tokio::test]
async fn directory_jobs_use_dir_operations() {
    let h = harness(2).await;
    h.fake.add_file("r", "photos/a.jpg", 5);
    h.fake.add_dir("s", "");
    let jobs = h
        .mgr
        .enqueue(req(
            TransferKind::Copy,
            vec![remote("r", "photos")],
            remote("s", ""),
            ConflictPolicy::Error,
        ))
        .await
        .unwrap();
    assert!(jobs[0].is_dir);
    h.wait_state(&jobs[0].id, TransferState::Completed).await;
    assert!(h.fake.exists("s", "photos/a.jpg"));
    assert_eq!(
        h.inv.take(),
        vec![Mutation::Created {
            location: rp("s", "photos"),
            is_dir: true
        }]
    );
}

// ---------------------------------------------------------------------
// Scheduler
// ---------------------------------------------------------------------

#[tokio::test]
async fn concurrency_cap_is_enforced_and_reread() {
    let h = harness(2).await;
    h.fake.hold_jobs.store(true, Ordering::SeqCst);
    for n in ["a", "b", "c"] {
        h.fake.add_file("r", &format!("{n}.txt"), 1);
    }
    h.fake.add_dir("r", "d");
    let jobs = h
        .mgr
        .enqueue(copy_req(
            &["a.txt", "b.txt", "c.txt"],
            "d",
            ConflictPolicy::Error,
        ))
        .await
        .unwrap();
    wait_for("two running", || h.fake.running_jobs().len() == 2).await;
    wait_for("states", || h.count(TransferState::Running) == 2).await;
    assert_eq!(h.count(TransferState::Queued), 1);
    assert_eq!(h.job(&jobs[2].id).state, TransferState::Queued);

    // Finishing one frees a slot for the queued job.
    let first = h.fake.running_jobs()[0];
    h.fake.finish_job(first, true, None);
    wait_for("third started", || {
        h.job(&jobs[2].id).state == TransferState::Running
    })
    .await;
    assert_eq!(h.fake.running_jobs().len(), 2);
    assert_eq!(h.job(&jobs[0].id).state, TransferState::Completed);

    // Raising the limit takes effect on the next pass without new enqueues.
    for n in ["d1", "d2"] {
        h.fake.add_file("r", &format!("{n}.txt"), 1);
    }
    let more = h
        .mgr
        .enqueue(copy_req(&["d1.txt", "d2.txt"], "d", ConflictPolicy::Error))
        .await
        .unwrap();
    wait_for("still capped", || h.fake.running_jobs().len() == 2).await;
    assert_eq!(h.job(&more[0].id).state, TransferState::Queued);
    let mut p = h.prefs.get();
    p.transfer_concurrency = 4;
    h.prefs.set(p).await.unwrap();
    wait_for("cap raised", || h.fake.running_jobs().len() == 4).await;
}

// ---------------------------------------------------------------------
// Cancel / retry / interruption
// ---------------------------------------------------------------------

#[tokio::test]
async fn cancel_queued_and_running() {
    // Slow poll so the intermediate Cancelling state is observable.
    let h = harness_with(1, Duration::from_millis(400), 1 << 30).await;
    h.fake.hold_jobs.store(true, Ordering::SeqCst);
    h.fake.add_file("r", "a.txt", 1);
    h.fake.add_file("r", "b.txt", 1);
    h.fake.add_dir("r", "d");
    let jobs = h
        .mgr
        .enqueue(copy_req(&["a.txt", "b.txt"], "d", ConflictPolicy::Error))
        .await
        .unwrap();
    wait_for("first running", || {
        h.job(&jobs[0].id).state == TransferState::Running
    })
    .await;
    assert_eq!(h.job(&jobs[1].id).state, TransferState::Queued);

    // Queued: cancelled at once, rclone never involved.
    h.mgr.cancel(&jobs[1].id).await.unwrap();
    let q = h.job(&jobs[1].id);
    assert_eq!(q.state, TransferState::Cancelled);
    assert!(q.completed_at.is_some());
    assert_eq!(h.fake.running_jobs().len(), 1);

    // Running: Cancelling, stop_job called, Cancelled once rclone finished.
    let rc_id = h.fake.running_jobs()[0];
    h.mgr.cancel(&jobs[0].id).await.unwrap();
    assert_eq!(h.job(&jobs[0].id).state, TransferState::Cancelling);
    assert!(h.fake.was_stopped(rc_id));
    h.wait_state(&jobs[0].id, TransferState::Cancelled).await;
    assert!(h.job(&jobs[0].id).retryable);
    assert!(!h.fake.exists("r", "d/a.txt"));
    // Cancelling again is a no-op; unknown ids are NotFound.
    h.mgr.cancel(&jobs[0].id).await.unwrap();
    assert!(matches!(
        h.mgr.cancel("missing").await,
        Err(AppError::NotFound(_))
    ));
    let hist = h.mgr.history(10).await.unwrap();
    assert!(hist.iter().all(|e| e.state == TransferState::Cancelled));
}

#[tokio::test]
async fn stale_cancelling_event_never_follows_a_terminal_event() {
    let h = harness(1).await;
    h.fake.hold_jobs.store(true, Ordering::SeqCst);
    h.fake.add_file("r", "a.txt", 1);
    h.fake.add_dir("r", "d");
    let jobs = h
        .mgr
        .enqueue(copy_req(&["a.txt"], "d", ConflictPolicy::Error))
        .await
        .unwrap();
    wait_for("running", || {
        h.job(&jobs[0].id).state == TransferState::Running
    })
    .await;
    // The Cancelling snapshot cancel() took before the job settled...
    let mut stale = h.job(&jobs[0].id);
    stale.state = TransferState::Cancelling;
    // ...the job then reaches a terminal state...
    h.fake.finish_job(h.fake.running_jobs()[0], true, None);
    h.wait_state(&jobs[0].id, TransferState::Completed).await;
    // ...and only afterwards is the stale snapshot published.
    h.mgr.publish(&stale).await;

    let states: Vec<TransferState> = h
        .events
        .take()
        .into_iter()
        .filter_map(|e| match e {
            AppEvent::TransferJob(j) if j.id == jobs[0].id => Some(j.state),
            _ => None,
        })
        .collect();
    let terminal = states
        .iter()
        .position(|s| s.is_terminal())
        .expect("terminal event emitted");
    assert!(
        states[terminal..].iter().all(|s| s.is_terminal()),
        "no non-terminal event after the terminal one: {states:?}"
    );
    assert!(!states.contains(&TransferState::Cancelling));
}

#[tokio::test]
async fn failed_job_error_is_classified_and_redacted() {
    let h = harness(2).await;
    h.fake.hold_jobs.store(true, Ordering::SeqCst);
    for n in ["a", "b", "c"] {
        h.fake.add_file("r", &format!("{n}.txt"), 1);
    }
    h.fake.add_dir("r", "d");
    let jobs = h
        .mgr
        .enqueue(copy_req(&["a.txt", "b.txt"], "d", ConflictPolicy::Error))
        .await
        .unwrap();
    wait_for("running", || h.fake.running_jobs().len() == 2).await;
    let ids = h.fake.running_jobs();
    h.fake.finish_job(
        ids[0],
        false,
        Some("Failed to copy: password=hunter2 rejected by server"),
    );
    h.fake
        .finish_job(ids[1], false, Some("dial tcp: connection refused"));
    h.wait_state(&jobs[0].id, TransferState::Failed).await;
    h.wait_state(&jobs[1].id, TransferState::Failed).await;
    let a = h.job(&jobs[0].id);
    let msg = &a.error.as_ref().unwrap().message;
    assert!(!msg.contains("hunter2") && msg.contains("***"), "{msg}");
    assert!(!a.retryable);
    let b = h.job(&jobs[1].id);
    assert_eq!(err_kind(&b), ErrorKind::RemoteUnavailable);
    assert!(b.retryable);
    // Failure invalidates the destination directory (partial effects).
    let muts = h.inv.take();
    assert!(muts.contains(&Mutation::DirectoryChanged {
        location: rp("r", "d")
    }));
    // History carries the redacted text only.
    let hist = h.mgr.history(10).await.unwrap();
    assert!(hist
        .iter()
        .all(|e| !e.error.clone().unwrap_or_default().contains("hunter2")));
}

#[tokio::test]
async fn retry_creates_a_new_job_only_for_failed_cancelled_interrupted() {
    let h = harness(2).await;
    h.fake.hold_jobs.store(true, Ordering::SeqCst);
    h.fake.add_file("r", "a.txt", 1);
    h.fake.add_dir("r", "d");
    let jobs = h
        .mgr
        .enqueue(copy_req(&["a.txt"], "d", ConflictPolicy::Error))
        .await
        .unwrap();
    let old = jobs[0].id.clone();
    wait_for("running", || h.fake.running_jobs().len() == 1).await;
    // Running: not retryable.
    assert!(matches!(
        h.mgr.retry(&old).await,
        Err(AppError::InvalidInput(_))
    ));
    h.fake
        .finish_job(h.fake.running_jobs()[0], false, Some("permission denied"));
    h.wait_state(&old, TransferState::Failed).await;
    assert_eq!(err_kind(&h.job(&old)), ErrorKind::PermissionDenied);

    let new = h.mgr.retry(&old).await.unwrap();
    assert_ne!(new.id, old);
    assert_eq!(new.source, remote("r", "a.txt"));
    assert_eq!(new.destination, remote("r", "d/a.txt"));
    // The original stays as it was; nothing retried on its own.
    assert_eq!(h.job(&old).state, TransferState::Failed);
    wait_for("retry running", || h.fake.running_jobs().len() == 1).await;
    h.fake.finish_job(h.fake.running_jobs()[0], true, None);
    h.wait_state(&new.id, TransferState::Completed).await;

    // Completed jobs cannot be retried; unknown ids are NotFound.
    assert!(matches!(
        h.mgr.retry(&new.id).await,
        Err(AppError::InvalidInput(_))
    ));
    assert!(matches!(
        h.mgr.retry("nope").await,
        Err(AppError::NotFound(_))
    ));
    // Retry works from history after the list was cleared.
    h.mgr.clear_finished().await.unwrap();
    assert!(h.mgr.list().is_empty());
    h.fake.hold_jobs.store(false, Ordering::SeqCst);
    let again = h.mgr.retry(&old).await.unwrap();
    // d/a.txt exists now (the retried copy), so Error policy reports a conflict.
    assert_eq!(again.state, TransferState::Failed);
    assert_eq!(err_kind(&again), ErrorKind::Conflict);
}

#[tokio::test]
async fn rc_restart_marks_running_jobs_interrupted() {
    let h = harness(2).await;
    h.fake.hold_jobs.store(true, Ordering::SeqCst);
    h.fake.add_file("r", "a.txt", 1);
    h.fake.add_dir("r", "d");
    let jobs = h
        .mgr
        .enqueue(copy_req(&["a.txt"], "d", ConflictPolicy::Error))
        .await
        .unwrap();
    wait_for("running", || {
        h.job(&jobs[0].id).state == TransferState::Running
    })
    .await;
    h.fake.restart();
    h.wait_state(&jobs[0].id, TransferState::Interrupted).await;
    let j = h.job(&jobs[0].id);
    assert_eq!(err_kind(&j), ErrorKind::RcTerminated);
    assert!(j.retryable);
    let hist = h.mgr.history(5).await.unwrap();
    assert_eq!(hist[0].state, TransferState::Interrupted);
    // Never restarted automatically.
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(h.fake.running_jobs().is_empty());
    assert_eq!(h.count(TransferState::Running), 0);
}

#[tokio::test]
async fn start_failure_is_failed_or_interrupted() {
    let h = harness(2).await;
    h.fake.add_file("r", "a.txt", 1);
    h.fake.add_dir("r", "d");
    *h.api.start_error.lock().unwrap() = Some(AppError::RemoteUnavailable("down".into()));
    let a = h
        .mgr
        .enqueue(copy_req(&["a.txt"], "d", ConflictPolicy::Error))
        .await
        .unwrap();
    h.wait_state(&a[0].id, TransferState::Failed).await;
    assert!(h.job(&a[0].id).retryable);
    *h.api.start_error.lock().unwrap() = Some(AppError::RcTerminated("gone".into()));
    let b = h
        .mgr
        .enqueue(copy_req(&["a.txt"], "d", ConflictPolicy::Error))
        .await
        .unwrap();
    h.wait_state(&b[0].id, TransferState::Interrupted).await;
}

#[tokio::test]
async fn init_interrupts_stale_rows() {
    let h = harness(2).await;
    for (id, state) in [
        ("q", "queued"),
        ("s", "starting"),
        ("r", "running"),
        ("c", "cancelling"),
        ("done", "completed"),
        ("bad", "failed"),
    ] {
        sqlx::query(
            "INSERT INTO transfers (id, kind, source, destination, request_json, state, created_at) \
             VALUES (?, 'copy', 'r:a', 'r:b', '{}', ?, 1)",
        )
        .bind(id)
        .bind(state)
        .execute(&h.pool)
        .await
        .unwrap();
    }
    h.mgr.init().await.unwrap();
    let rows: Vec<(String, String, Option<String>)> =
        sqlx::query_as("SELECT id, state, error FROM transfers ORDER BY id")
            .fetch_all(&h.pool)
            .await
            .unwrap();
    for (id, state, error) in rows {
        match id.as_str() {
            "done" => assert_eq!(state, "completed"),
            "bad" => assert_eq!(state, "failed"),
            _ => {
                assert_eq!(state, "interrupted", "{id}");
                assert!(error.is_some());
            }
        }
    }
    assert!(h.fake.running_jobs().is_empty());
    assert!(!h.mgr.poller_running());
}

#[tokio::test]
async fn shutdown_interrupts_active_jobs() {
    let h = harness(1).await;
    h.fake.hold_jobs.store(true, Ordering::SeqCst);
    h.fake.add_file("r", "a.txt", 1);
    h.fake.add_file("r", "b.txt", 1);
    h.fake.add_dir("r", "d");
    let jobs = h
        .mgr
        .enqueue(copy_req(&["a.txt", "b.txt"], "d", ConflictPolicy::Error))
        .await
        .unwrap();
    wait_for("running", || {
        h.job(&jobs[0].id).state == TransferState::Running
    })
    .await;
    let rc = h.fake.running_jobs()[0];
    h.mgr.shutdown().await;
    for j in &jobs {
        assert_eq!(h.job(&j.id).state, TransferState::Interrupted);
    }
    assert!(h.fake.was_stopped(rc));
    let hist = h.mgr.history(10).await.unwrap();
    assert!(hist.iter().all(|e| e.state == TransferState::Interrupted));
    wait_for("poller gone", || !h.mgr.poller_running()).await;
    assert!(h
        .mgr
        .enqueue(copy_req(&["a.txt"], "d", ConflictPolicy::Error))
        .await
        .is_err());
}

// ---------------------------------------------------------------------
// Conflict policies
// ---------------------------------------------------------------------

async fn conflict_harness() -> H {
    let h = harness(4).await;
    h.fake.hold_jobs.store(true, Ordering::SeqCst); // a started job stays visible
    h.fake.add_file("r", "src/a.txt", 5);
    h.fake.add_file("r", "dst/a.txt", 9);
    h
}

#[tokio::test]
async fn conflict_error_fails_item_without_starting() {
    let h = conflict_harness().await;
    let r = copy_req(&["src/a.txt"], "dst", ConflictPolicy::Error);
    let infos = h.mgr.check_conflicts(&r).await.unwrap();
    assert_eq!(infos.len(), 1);
    assert_eq!(infos[0].destination, remote("r", "dst/a.txt"));
    assert_eq!(infos[0].destination_size, Some(9));
    assert!(!infos[0].destination_is_dir);
    let jobs = h.mgr.enqueue(r).await.unwrap();
    assert_eq!(jobs[0].state, TransferState::Failed);
    assert_eq!(err_kind(&jobs[0]), ErrorKind::Conflict);
    assert!(!jobs[0].retryable);
    tokio::time::sleep(Duration::from_millis(40)).await;
    assert!(h.fake.running_jobs().is_empty());
    assert!(h.inv.take().is_empty());
}

#[tokio::test]
async fn conflict_skip_completes_with_zero_bytes_and_no_transfer() {
    let h = conflict_harness().await;
    let jobs = h
        .mgr
        .enqueue(copy_req(&["src/a.txt"], "dst", ConflictPolicy::Skip))
        .await
        .unwrap();
    assert_eq!(jobs[0].state, TransferState::Completed);
    assert_eq!(jobs[0].bytes, 0);
    assert!(jobs[0].error.is_none());
    tokio::time::sleep(Duration::from_millis(40)).await;
    assert!(h.fake.running_jobs().is_empty());
    assert!(h.inv.take().is_empty());
    let hist = h.mgr.history(5).await.unwrap();
    assert_eq!(hist[0].state, TransferState::Completed);
    assert_eq!(hist[0].bytes, 0);
}

#[tokio::test]
async fn conflict_replace_proceeds() {
    let h = conflict_harness().await;
    let jobs = h
        .mgr
        .enqueue(copy_req(&["src/a.txt"], "dst", ConflictPolicy::Replace))
        .await
        .unwrap();
    assert_eq!(jobs[0].destination, remote("r", "dst/a.txt"));
    wait_for("started", || h.fake.running_jobs().len() == 1).await;
    // Replacing an item with itself is refused.
    let e = h
        .mgr
        .enqueue(copy_req(&["dst/a.txt"], "dst", ConflictPolicy::Replace))
        .await
        .unwrap();
    assert_eq!(e[0].state, TransferState::Failed);
    assert_eq!(err_kind(&e[0]), ErrorKind::InvalidInput);
}

#[tokio::test]
async fn conflict_keep_both_picks_free_names() {
    let h = conflict_harness().await;
    h.fake.add_file("r", "dst/a (1).txt", 1);
    h.fake.add_file("r", "other/a.txt", 1);
    h.fake.add_dir("r", "src/folder");
    h.fake.add_dir("r", "dst/folder");
    let jobs = h
        .mgr
        .enqueue(copy_req(
            &["src/a.txt", "other/a.txt", "src/folder"],
            "dst",
            ConflictPolicy::KeepBoth,
        ))
        .await
        .unwrap();
    // (1) exists, so (2); the second source in the same batch must not
    // collide with the first one's reserved name.
    assert_eq!(jobs[0].destination, remote("r", "dst/a (2).txt"));
    assert_eq!(jobs[1].destination, remote("r", "dst/a (3).txt"));
    assert_eq!(jobs[2].destination, remote("r", "dst/folder (1)"));
    assert_eq!(jobs[0].label, "a (2).txt");
    // Without a conflict the plain name is used.
    let plain = h
        .mgr
        .enqueue(copy_req(
            &["src/a.txt"],
            "src/folder",
            ConflictPolicy::KeepBoth,
        ))
        .await
        .unwrap();
    assert_eq!(plain[0].destination, remote("r", "src/folder/a.txt"));
}

#[tokio::test]
async fn queued_destinations_count_as_existing() {
    let h = harness(1).await;
    h.fake.hold_jobs.store(true, Ordering::SeqCst);
    h.fake.add_file("r", "x/a.txt", 1);
    h.fake.add_dir("r", "d");
    let first = h
        .mgr
        .enqueue(copy_req(&["x/a.txt"], "d", ConflictPolicy::Error))
        .await
        .unwrap();
    assert_eq!(first[0].state, TransferState::Queued);
    let second = h
        .mgr
        .enqueue(copy_req(&["x/a.txt"], "d", ConflictPolicy::Error))
        .await
        .unwrap();
    assert_eq!(second[0].state, TransferState::Failed);
    assert_eq!(err_kind(&second[0]), ErrorKind::Conflict);
}

#[tokio::test]
async fn local_destination_conflicts_use_the_filesystem() {
    let h = harness(2).await;
    h.fake.add_file("r", "doc.txt", 5);
    let dest = h.tmp.path().join("downloads");
    std::fs::create_dir_all(&dest).unwrap();
    std::fs::write(dest.join("doc.txt"), "old").unwrap();
    let mk = |c| {
        req(
            TransferKind::Download,
            vec![remote("r", "doc.txt")],
            local(&dest),
            c,
        )
    };
    let infos = h
        .mgr
        .check_conflicts(&mk(ConflictPolicy::Error))
        .await
        .unwrap();
    assert_eq!(infos.len(), 1);
    assert_eq!(infos[0].destination_size, Some(3));

    let e = h.mgr.enqueue(mk(ConflictPolicy::Error)).await.unwrap();
    assert_eq!(err_kind(&e[0]), ErrorKind::Conflict);
    let k = h.mgr.enqueue(mk(ConflictPolicy::KeepBoth)).await.unwrap();
    assert_eq!(k[0].destination, local(&dest.join("doc (1).txt")));
    h.wait_state(&k[0].id, TransferState::Completed).await;
    // Downloads do not touch the remote cache.
    assert!(h.inv.take().is_empty());
}

// ---------------------------------------------------------------------
// Stats mapping and throughput samples
// ---------------------------------------------------------------------

#[tokio::test]
async fn stats_are_mapped_without_fabrication() {
    let h = harness(2).await;
    h.fake.hold_jobs.store(true, Ordering::SeqCst);
    h.fake.add_file("r", "a.txt", 1000);
    h.fake.add_dir("r", "d");
    // Early stats: no total, no ETA, under a second elapsed.
    *h.api.stats.lock().unwrap() = Some(RcGroupStats {
        bytes: 100,
        total_bytes: None,
        speed: 40.0,
        eta_secs: None,
        elapsed_secs: 0.5,
        transfers: 0,
        total_transfers: None,
        transferring: vec![RcTransferring {
            name: "a.txt".into(),
            bytes: 100,
            size: None,
            speed: 40.0,
        }],
        ..Default::default()
    });
    let jobs = h
        .mgr
        .enqueue(copy_req(&["a.txt"], "d", ConflictPolicy::Error))
        .await
        .unwrap();
    let id = jobs[0].id.clone();
    wait_for("early stats", || h.job(&id).bytes == 100).await;
    let j = h.job(&id);
    assert_eq!(j.state, TransferState::Running);
    assert_eq!(j.total_bytes, None);
    assert_eq!(j.eta_secs, None);
    assert_eq!(j.average_speed, None);
    assert_eq!(j.speed, Some(40.0));
    assert_eq!(j.elapsed_ms, Some(500));
    assert_eq!(j.current_file.as_deref(), Some("a.txt"));
    assert_eq!(j.files_done, Some(0));
    assert_eq!(j.files_total, None);

    // Later stats: everything known.
    *h.api.stats.lock().unwrap() = Some(RcGroupStats {
        bytes: 400,
        total_bytes: Some(1000),
        speed: 100.0,
        eta_secs: Some(6.0),
        elapsed_secs: 4.0,
        transfers: 1,
        total_transfers: Some(3),
        transferring: vec![],
        ..Default::default()
    });
    wait_for("late stats", || h.job(&id).bytes == 400).await;
    let j = h.job(&id);
    assert_eq!(j.total_bytes, Some(1000));
    assert_eq!(j.eta_secs, Some(6.0));
    assert_eq!(j.average_speed, Some(100.0));
    assert_eq!(j.current_file, None);
    assert_eq!((j.files_done, j.files_total), (Some(1), Some(3)));

    // On completion live fields are cleared; bytes stay.
    h.fake.finish_job(h.fake.running_jobs()[0], true, None);
    h.wait_state(&id, TransferState::Completed).await;
    let j = h.job(&id);
    assert_eq!((j.speed, j.eta_secs, j.current_file), (None, None, None));
    assert_eq!(j.bytes, 400);
}

#[tokio::test]
async fn throughput_samples_sum_by_direction_and_stay_bounded() {
    let h = harness(4).await;
    h.fake.hold_jobs.store(true, Ordering::SeqCst);
    h.fake.add_file("r", "a.txt", 1);
    h.fake.add_dir("r", "d");
    let local_file = h.tmp.path().join("u.bin");
    std::fs::write(&local_file, "x").unwrap();
    *h.api.stats.lock().unwrap() = Some(RcGroupStats {
        speed: 100.0,
        elapsed_secs: 1.0,
        ..Default::default()
    });
    h.mgr
        .enqueue(copy_req(&["a.txt"], "d", ConflictPolicy::Error))
        .await
        .unwrap();
    h.mgr
        .enqueue(req(
            TransferKind::Upload,
            vec![local(&local_file)],
            remote("r", "d"),
            ConflictPolicy::Error,
        ))
        .await
        .unwrap();
    h.mgr
        .enqueue(req(
            TransferKind::Download,
            vec![remote("r", "a.txt")],
            local(h.tmp.path()),
            ConflictPolicy::Error,
        ))
        .await
        .unwrap();
    wait_for("direction sums", || {
        h.mgr.speed_history().last().is_some_and(|s| {
            s.upload_bps == 100.0 && s.download_bps == 100.0 && s.other_bps == 100.0
        })
    })
    .await;
    assert_eq!(h.mgr.speed_history().last().unwrap().active_jobs, 3);
    let stats_events = h
        .events
        .take()
        .into_iter()
        .filter(|e| matches!(e, AppEvent::TransferStats(_)))
        .count();
    assert!(stats_events > 0);
    for _ in 0..150 {
        h.mgr.record_sample();
    }
    assert_eq!(h.mgr.speed_history().len(), 120);
}

// ---------------------------------------------------------------------
// Cache invalidation
// ---------------------------------------------------------------------

#[tokio::test]
async fn move_mutations_follow_remote_topology() {
    let h = harness(4).await;
    h.fake.add_file("r", "a.txt", 1);
    h.fake.add_file("r", "b.txt", 1);
    h.fake.add_dir("r", "d");
    h.fake.add_dir("s", "d");
    let same = h
        .mgr
        .enqueue(req(
            TransferKind::Move,
            vec![remote("r", "a.txt")],
            remote("r", "d"),
            ConflictPolicy::Error,
        ))
        .await
        .unwrap();
    h.wait_state(&same[0].id, TransferState::Completed).await;
    assert_eq!(
        h.inv.take(),
        vec![Mutation::Moved {
            from: rp("r", "a.txt"),
            to: rp("r", "d/a.txt"),
            is_dir: false
        }]
    );
    let cross = h
        .mgr
        .enqueue(req(
            TransferKind::Move,
            vec![remote("r", "b.txt")],
            remote("s", "d"),
            ConflictPolicy::Error,
        ))
        .await
        .unwrap();
    h.wait_state(&cross[0].id, TransferState::Completed).await;
    assert_eq!(
        h.inv.take(),
        vec![
            Mutation::Deleted {
                location: rp("r", "b.txt"),
                is_dir: false
            },
            Mutation::Created {
                location: rp("s", "d/b.txt"),
                is_dir: false
            }
        ]
    );
    assert!(h.fake.exists("s", "d/b.txt") && !h.fake.exists("r", "b.txt"));
}

// ---------------------------------------------------------------------
// Open remote file and temp files
// ---------------------------------------------------------------------

#[tokio::test]
async fn open_downloads_to_temp_then_opens() {
    let h = harness(2).await;
    h.fake.add_file("r", "docs/CON.txt", 100);
    let res = h
        .mgr
        .open_remote_file(rp("r", "docs/CON.txt"), false)
        .await
        .unwrap();
    let OpenFileResult::Started { job_id } = res else {
        panic!("expected Started");
    };
    h.wait_state(&job_id, TransferState::Completed).await;
    let job = h.job(&job_id);
    assert_eq!(job.kind, TransferKind::Open);
    let opened = h.opener.opened.lock().unwrap().clone();
    assert_eq!(opened.len(), 1);
    let root = std::fs::canonicalize(h.temp.dir()).unwrap();
    assert!(opened[0].starts_with(&root));
    assert_eq!(opened[0].file_name().unwrap(), "_CON.txt");
    assert_eq!(opened[0].parent().unwrap().parent().unwrap(), root);
    // Opening never writes to the remote (no mutations).
    assert!(h.inv.take().is_empty());
    // The per-download directory is no longer protected from clearing.
    let dir = opened[0].parent().unwrap();
    assert!(dir.is_dir());
    h.temp.clear(None).unwrap();
    assert!(!dir.exists());
}

#[tokio::test]
async fn open_refuses_folders_and_missing_files() {
    let h = harness(2).await;
    h.fake.add_dir("r", "folder");
    assert!(matches!(
        h.mgr.open_remote_file(rp("r", "folder"), true).await,
        Err(AppError::InvalidInput(_))
    ));
    assert!(matches!(
        h.mgr.open_remote_file(rp("r", "nope.txt"), true).await,
        Err(AppError::NotFound(_))
    ));
    assert!(matches!(
        h.mgr.open_remote_file(rp("r", ""), true).await,
        Err(AppError::InvalidInput(_))
    ));
    assert!(h.mgr.list().is_empty());
}

#[tokio::test]
async fn open_dangerous_needs_confirmation() {
    let h = harness(2).await;
    h.fake.add_file("r", "tools/setup.EXE", 10);
    let res = h
        .mgr
        .open_remote_file(rp("r", "tools/setup.EXE"), false)
        .await
        .unwrap();
    let OpenFileResult::NeedsConfirmation { reason } = res else {
        panic!("expected NeedsConfirmation");
    };
    assert!(reason.contains(".exe"));
    // Nothing was queued or created.
    assert!(h.mgr.list().is_empty());
    assert!(h.fake.running_jobs().is_empty());
    assert_eq!(h.temp.usage().unwrap().files, 0);
    // Confirmed: proceeds (handed to the OS handler, never executed here).
    let res = h
        .mgr
        .open_remote_file(rp("r", "tools/setup.EXE"), true)
        .await
        .unwrap();
    let OpenFileResult::Started { job_id } = res else {
        panic!("expected Started");
    };
    h.wait_state(&job_id, TransferState::Completed).await;
    assert_eq!(h.opener.opened.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn open_respects_temp_limit() {
    let h = harness_with(2, Duration::from_millis(10), 50).await;
    h.fake.add_file("r", "big.bin", 100);
    let e = h
        .mgr
        .open_remote_file(rp("r", "big.bin"), true)
        .await
        .unwrap_err();
    assert!(matches!(e, AppError::DiskFull(_)), "{e:?}");
    assert!(h.mgr.list().is_empty());
}

#[tokio::test]
async fn open_failure_and_retry() {
    let h = harness(2).await;
    h.fake.add_file("r", "a.pdf", 10);
    h.opener.fail.store(true, Ordering::SeqCst);
    let OpenFileResult::Started { job_id } = h
        .mgr
        .open_remote_file(rp("r", "a.pdf"), false)
        .await
        .unwrap()
    else {
        panic!()
    };
    h.wait_state(&job_id, TransferState::Failed).await;
    assert_eq!(err_kind(&h.job(&job_id)), ErrorKind::TempFile);
    h.opener.fail.store(false, Ordering::SeqCst);
    let new = h.mgr.retry(&job_id).await.unwrap();
    assert_eq!(new.kind, TransferKind::Open);
    assert_ne!(new.destination, h.job(&job_id).destination);
    h.wait_state(&new.id, TransferState::Completed).await;
    let opened = h.opener.opened.lock().unwrap().clone();
    assert_eq!(opened.len(), 1);
    assert_eq!(opened[0].file_name().unwrap(), "a.pdf");
}

#[test]
fn temp_usage_and_clear() {
    const U1: &str = "00000000-0000-4000-8000-000000000001";
    const U2: &str = "00000000-0000-4000-8000-000000000002";
    const E: &str = "00000000-0000-4000-8000-000000000003";
    let tmp = tempfile::tempdir().unwrap();
    let chosen = tmp.path().join("t");
    let dir = chosen.join("rclone-atlas-temp");
    let temp = TempFiles::new(chosen.clone(), 1000);
    // Missing directory: empty usage, not an error.
    let u = temp.usage().unwrap();
    assert_eq!((u.bytes, u.files, u.limit_bytes), (0, 0, 1000));
    temp.clear(None).unwrap();

    std::fs::create_dir_all(dir.join(U1).join("sub")).unwrap();
    std::fs::create_dir_all(dir.join(U2)).unwrap();
    std::fs::create_dir_all(dir.join(E)).unwrap();
    std::fs::write(dir.join(U1).join("a.bin"), vec![0u8; 10]).unwrap();
    std::fs::write(dir.join(U1).join("sub/b.bin"), vec![0u8; 5]).unwrap();
    std::fs::write(dir.join(U2).join("c.bin"), vec![0u8; 7]).unwrap();
    let u = temp.usage().unwrap();
    assert_eq!((u.bytes, u.files), (22, 3));

    // Age-based: make U1 contents and empty dir old; keep U2 fresh.
    let old = std::time::SystemTime::now() - Duration::from_secs(3 * 3600);
    for p in [
        format!("{U1}/a.bin"),
        format!("{U1}/sub/b.bin"),
        format!("{U1}/sub"),
        U1.to_string(),
        E.to_string(),
    ] {
        let f = std::fs::File::open(dir.join(p)).unwrap();
        f.set_modified(old).unwrap();
    }
    let u = temp.clear(Some(1)).unwrap();
    assert_eq!((u.bytes, u.files), (7, 1));
    assert!(!dir.join(U1).exists(), "old empty uuid dir removed");
    assert!(!dir.join(E).exists());
    assert!(dir.join(U2).join("c.bin").exists(), "fresh file kept");
    assert!(dir.is_dir(), "the temp root itself is never removed");

    let u = temp.clear(None).unwrap();
    assert_eq!((u.bytes, u.files), (0, 0));
    assert!(!dir.join(U2).exists());
}

#[test]
fn temp_clear_only_touches_uuid_children_of_the_dedicated_subdir() {
    let tmp = tempfile::tempdir().unwrap();
    let chosen = tmp.path().join("Documents");
    std::fs::create_dir_all(chosen.join("work")).unwrap();
    std::fs::write(chosen.join("report.txt"), "mine").unwrap();
    std::fs::write(chosen.join("work/x.txt"), "mine").unwrap();
    let temp = TempFiles::new(chosen.clone(), 1000);
    let (d, name) = temp.allocate("f.bin").unwrap();
    std::fs::write(d.join(&name), "x").unwrap();
    temp.release(&d);
    let root = chosen.join("rclone-atlas-temp");
    assert!(d.starts_with(std::fs::canonicalize(&root).unwrap()));
    // Foreign entries inside the root.
    std::fs::write(root.join("foreign.txt"), "keep").unwrap();
    std::fs::create_dir_all(root.join("not-a-uuid")).unwrap();
    std::fs::write(root.join("not-a-uuid/y.txt"), "keep").unwrap();

    let u = temp.usage().unwrap();
    assert_eq!(
        (u.bytes, u.files),
        (1, 1),
        "foreign entries are not counted"
    );
    temp.clear(None).unwrap();
    assert!(!d.exists(), "own per-open dir removed");
    assert!(root.join("foreign.txt").exists());
    assert!(root.join("not-a-uuid/y.txt").exists());
    // The chosen directory's own content is untouched.
    assert!(chosen.join("report.txt").exists());
    assert!(chosen.join("work/x.txt").exists());
}

#[test]
fn temp_clear_skips_active_downloads() {
    let tmp = tempfile::tempdir().unwrap();
    let temp = TempFiles::new(tmp.path().join("t"), 1000);
    let (active, name) = temp.allocate("movie.mkv").unwrap();
    assert_eq!(name, "movie.mkv");
    std::fs::write(active.join(&name), "partial").unwrap();
    temp.clear(None).unwrap();
    assert!(active.join(&name).exists(), "in-flight download untouched");
    temp.release(&active);
    temp.clear(None).unwrap();
    assert!(!active.exists());
}

#[test]
fn temp_guard_refuses_dangerous_directories() {
    for dir in [PathBuf::from("/"), PathBuf::from("relative/dir")] {
        let temp = TempFiles::new(dir, 10);
        assert!(matches!(temp.clear(None), Err(AppError::TempFile(_))));
        assert!(matches!(temp.usage(), Err(AppError::TempFile(_))));
        assert!(matches!(temp.allocate("x"), Err(AppError::TempFile(_))));
    }
    // The home directory and its ancestors (read-only call only!).
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        if home.is_dir() {
            let temp = TempFiles::new(home.clone(), 10);
            assert!(matches!(temp.usage(), Err(AppError::TempFile(_))));
            if let Some(parent) = home.parent() {
                let temp = TempFiles::new(parent.to_path_buf(), 10);
                assert!(matches!(temp.usage(), Err(AppError::TempFile(_))));
            }
        }
    }
}

#[cfg(unix)]
#[test]
fn temp_clear_never_follows_symlinks_out_of_the_temp_dir() {
    let tmp = tempfile::tempdir().unwrap();
    let outside = tmp.path().join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("precious.txt"), "keep").unwrap();
    let dir = tmp.path().join("t/rclone-atlas-temp");
    let u = "00000000-0000-4000-8000-000000000009";
    std::fs::create_dir_all(dir.join(u)).unwrap();
    std::os::unix::fs::symlink(&outside, dir.join(u).join("link")).unwrap();
    let temp = TempFiles::new(tmp.path().join("t"), 100);
    temp.clear(None).unwrap();
    assert!(outside.join("precious.txt").exists());
    assert!(
        !dir.join(u).join("link").exists(),
        "the link itself is removed"
    );
}

// ---------------------------------------------------------------------
// FileOps
// ---------------------------------------------------------------------

fn ops(h: &H) -> Arc<FileOps> {
    FileOps::new(h.api.clone(), h.inv.clone())
}

#[tokio::test]
async fn create_directory_checks_conflicts_and_invalidates() {
    let h = harness(2).await;
    h.fake.add_dir("r", "p");
    h.fake.add_file("r", "p/file", 1);
    let ops = ops(&h);
    let made = ops
        .create_directory(rp("r", "p"), "new".into())
        .await
        .unwrap();
    assert_eq!(made, rp("r", "p/new"));
    assert!(h.fake.exists("r", "p/new"));
    assert_eq!(
        h.inv.take(),
        vec![Mutation::Created {
            location: rp("r", "p/new"),
            is_dir: true
        }]
    );
    assert!(matches!(
        ops.create_directory(rp("r", "p"), "new".into()).await,
        Err(AppError::Conflict(_))
    ));
    assert!(matches!(
        ops.create_directory(rp("r", "p"), "file".into()).await,
        Err(AppError::Conflict(_))
    ));
    for bad in ["", "  ", "a/b", "..", "x\u{0}y"] {
        assert!(
            matches!(
                ops.create_directory(rp("r", "p"), bad.into()).await,
                Err(AppError::InvalidInput(_))
            ),
            "{bad:?}"
        );
    }
    assert!(matches!(
        ops.create_directory(rp("r", "missing"), "x".into()).await,
        Err(AppError::NotFound(_))
    ));
    assert!(matches!(
        ops.create_directory(rp("r", "p/file"), "x".into()).await,
        Err(AppError::InvalidInput(_))
    ));
    // Root parent works.
    ops.create_directory(rp("r", ""), "top".into())
        .await
        .unwrap();
    assert!(h.fake.exists("r", "top"));
    assert!(h.inv.take().len() == 1);
}

#[tokio::test]
async fn rename_file_and_directory() {
    let h = harness(2).await;
    h.fake.add_file("r", "p/a.txt", 1);
    h.fake.add_file("r", "p/b.txt", 1);
    h.fake.add_file("r", "p/dir/inner.txt", 1);
    let ops = ops(&h);
    let to = ops
        .rename(rp("r", "p/a.txt"), "c.txt".into())
        .await
        .unwrap();
    assert_eq!(to, rp("r", "p/c.txt"));
    assert!(h.fake.exists("r", "p/c.txt") && !h.fake.exists("r", "p/a.txt"));
    assert_eq!(
        h.inv.take(),
        vec![Mutation::Moved {
            from: rp("r", "p/a.txt"),
            to: rp("r", "p/c.txt"),
            is_dir: false
        }]
    );
    let to = ops.rename(rp("r", "p/dir"), "dir2".into()).await.unwrap();
    assert_eq!(to, rp("r", "p/dir2"));
    assert!(h.fake.exists("r", "p/dir2/inner.txt"));
    assert_eq!(
        h.inv.take(),
        vec![Mutation::Moved {
            from: rp("r", "p/dir"),
            to: rp("r", "p/dir2"),
            is_dir: true
        }]
    );
    assert!(matches!(
        ops.rename(rp("r", "p/b.txt"), "c.txt".into()).await,
        Err(AppError::Conflict(_))
    ));
    assert!(matches!(
        ops.rename(rp("r", "p/b.txt"), "b.txt".into()).await,
        Err(AppError::InvalidInput(_))
    ));
    assert!(matches!(
        ops.rename(rp("r", "p/b.txt"), "x/y".into()).await,
        Err(AppError::InvalidInput(_))
    ));
    assert!(matches!(
        ops.rename(rp("r", ""), "x".into()).await,
        Err(AppError::InvalidInput(_))
    ));
    assert!(matches!(
        ops.rename(rp("r", "p/none"), "x".into()).await,
        Err(AppError::NotFound(_))
    ));
    assert!(h.inv.take().is_empty());
}

#[tokio::test]
async fn rename_times_out_and_stops_the_job() {
    let h = harness(2).await;
    h.fake.hold_jobs.store(true, Ordering::SeqCst);
    h.fake.add_file("r", "p/dir/x.txt", 1);
    let ops =
        FileOps::with_rename_timeout(h.api.clone(), h.inv.clone(), Duration::from_millis(120));
    let e = ops
        .rename(rp("r", "p/dir"), "dir2".into())
        .await
        .unwrap_err();
    assert!(matches!(e, AppError::Timeout(_)), "{e:?}");
    assert!(
        h.fake
            .was_stopped(h.fake.running_jobs().first().copied().unwrap_or(1))
            || h.fake.running_jobs().is_empty()
    );
    // No Moved mutation; the (possibly partial) directory move invalidates the parent.
    assert_eq!(
        h.inv.take(),
        vec![Mutation::DirectoryChanged {
            location: rp("r", "p")
        }]
    );
}

#[tokio::test]
async fn rename_reports_job_failure() {
    let h = harness(2).await;
    h.fake.add_file("r", "p/a.txt", 1);
    // Make the move fail: a task finishes the held job with an error.
    h.fake.hold_jobs.store(true, Ordering::SeqCst);
    let fake = h.fake.clone();
    let failer = tokio::spawn(async move {
        loop {
            if let Some(id) = fake.running_jobs().first().copied() {
                fake.finish_job(id, false, Some("permission denied"));
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    });
    let e = ops(&h)
        .rename(rp("r", "p/a.txt"), "b.txt".into())
        .await
        .unwrap_err();
    failer.await.unwrap();
    assert!(matches!(e, AppError::PermissionDenied(_)), "{e:?}");
    assert!(h.fake.exists("r", "p/a.txt"));
    assert!(h.inv.take().is_empty());
}

#[tokio::test]
async fn delete_requires_confirmation_and_refuses_roots() {
    let h = harness(2).await;
    h.fake.add_file("r", "a.txt", 1);
    h.fake.add_file("r", "dir/x.txt", 1);
    let ops = ops(&h);
    assert!(matches!(
        ops.delete(vec![rp("r", "a.txt")], false).await,
        Err(AppError::InvalidInput(_))
    ));
    assert!(h.fake.exists("r", "a.txt"));
    // A root anywhere in the selection aborts the whole call.
    let e = ops
        .delete(vec![rp("r", "a.txt"), rp("r", "")], true)
        .await
        .unwrap_err();
    assert!(matches!(e, AppError::InvalidInput(_)));
    assert!(h.fake.exists("r", "a.txt"), "nothing deleted");
    assert!(h.inv.take().is_empty());
    // Empty selection: nothing to do.
    let rep = ops.delete(vec![], true).await.unwrap();
    assert!(rep.deleted.is_empty() && rep.failed.is_empty());
}

#[tokio::test]
async fn delete_reports_partial_failure_and_only_confirmed_mutations() {
    let h = harness(2).await;
    h.fake.add_file("r", "a.txt", 1);
    h.fake.add_file("r", "dir/x.txt", 1);
    let rep = ops(&h)
        .delete(
            vec![
                rp("r", "a.txt"),
                rp("r", "ghost.txt"),
                rp("r", "dir"),
                rp("r", "a.txt"), // duplicate
            ],
            true,
        )
        .await
        .unwrap();
    assert_eq!(rep.deleted, vec![rp("r", "a.txt"), rp("r", "dir")]);
    assert_eq!(rep.failed.len(), 1);
    assert_eq!(rep.failed[0].location, rp("r", "ghost.txt"));
    assert_eq!(rep.failed[0].error.kind, ErrorKind::NotFound);
    assert!(!h.fake.exists("r", "a.txt") && !h.fake.exists("r", "dir"));
    assert_eq!(
        h.inv.take(),
        vec![
            Mutation::Deleted {
                location: rp("r", "a.txt"),
                is_dir: false
            },
            Mutation::Deleted {
                location: rp("r", "dir"),
                is_dir: true
            }
        ]
    );
}

#[tokio::test]
async fn delete_handles_nested_selection_once() {
    let h = harness(2).await;
    h.fake.add_file("r", "dir/sub/x.txt", 1);
    let rep = ops(&h)
        .delete(
            vec![rp("r", "dir/sub/x.txt"), rp("r", "dir"), rp("r", "dir/sub")],
            true,
        )
        .await
        .unwrap();
    assert_eq!(rep.deleted.len(), 3);
    assert!(rep.failed.is_empty());
    let muts = h.inv.take();
    assert_eq!(
        muts,
        vec![Mutation::Deleted {
            location: rp("r", "dir"),
            is_dir: true
        }]
    );
}

// ---------------------------------------------------------------------
// Review fixes: clear/persist race, atomic reservation, cancel display
// ---------------------------------------------------------------------

#[tokio::test]
async fn clear_finished_persists_unwritten_final_state() {
    let h = harness(1).await;
    h.fake.hold_jobs.store(true, Ordering::SeqCst);
    h.fake.add_file("r", "a.txt", 1);
    h.fake.add_dir("r", "d");
    let jobs = h
        .mgr
        .enqueue(copy_req(&["a.txt"], "d", ConflictPolicy::Error))
        .await
        .unwrap();
    // Finished in memory, final row not written yet (the race window).
    h.mgr.force_terminal_unpersisted(&jobs[0].id);
    h.mgr.clear_finished().await.unwrap();
    assert!(h.mgr.list().is_empty());
    let hist = h.mgr.history(10).await.unwrap();
    assert_eq!(hist.len(), 1);
    assert_eq!(hist[0].state, TransferState::Completed);
}

#[tokio::test]
async fn concurrent_enqueues_to_one_destination_conflict() {
    let h = harness(1).await;
    h.fake.hold_jobs.store(true, Ordering::SeqCst);
    h.fake.add_file("r", "a.txt", 1);
    h.fake.add_dir("r", "d");
    let (a, b) = tokio::join!(
        h.mgr
            .enqueue(copy_req(&["a.txt"], "d", ConflictPolicy::Error)),
        h.mgr
            .enqueue(copy_req(&["a.txt"], "d", ConflictPolicy::Error)),
    );
    let all: Vec<TransferJob> = [a.unwrap(), b.unwrap()].concat();
    assert_eq!(all.len(), 2);
    let failed: Vec<_> = all
        .iter()
        .filter(|j| j.state == TransferState::Failed)
        .collect();
    assert_eq!(failed.len(), 1);
    assert_eq!(err_kind(failed[0]), ErrorKind::Conflict);
    assert_eq!(
        all.iter()
            .filter(|j| j.state != TransferState::Failed)
            .count(),
        1
    );
}

#[tokio::test]
async fn cancelled_job_keeps_last_real_stats() {
    let h = harness_with(1, Duration::from_millis(100), 1 << 30).await;
    h.fake.hold_jobs.store(true, Ordering::SeqCst);
    h.fake.add_file("r", "a.txt", 1000);
    h.fake.add_dir("r", "d");
    let stats = |bytes| RcGroupStats {
        bytes,
        total_bytes: Some(1000),
        speed: 10.0,
        elapsed_secs: 2.0,
        ..Default::default()
    };
    *h.api.stats.lock().unwrap() = Some(stats(400));
    let jobs = h
        .mgr
        .enqueue(copy_req(&["a.txt"], "d", ConflictPolicy::Error))
        .await
        .unwrap();
    let id = jobs[0].id.clone();
    wait_for("progress", || h.job(&id).bytes == 400).await;
    h.mgr.cancel(&id).await.unwrap();
    *h.api.stats.lock().unwrap() = Some(stats(1000));
    h.wait_state(&id, TransferState::Cancelled).await;
    let j = h.job(&id);
    assert_eq!(j.bytes, 400);
    assert_eq!(j.total_bytes, Some(1000));
}

#[test]
fn temp_limit_updates_live() {
    let tmp = tempfile::tempdir().unwrap();
    let temp = TempFiles::new(tmp.path().join("t"), 1000);
    assert_eq!(temp.limit_bytes(), 1000);
    temp.set_limit_bytes(5000);
    assert_eq!(temp.limit_bytes(), 5000);
    assert_eq!(temp.usage().unwrap().limit_bytes, 5000);
}

#[test]
fn temp_dir_change_uses_new_root_and_sweeps_only_idle_old_uuid_dirs() {
    let tmp = tempfile::tempdir().unwrap();
    let (a, b) = (tmp.path().join("a"), tmp.path().join("b"));
    let temp = TempFiles::new(a.clone(), 1000);
    let (busy, bn) = temp.allocate("busy.bin").unwrap();
    std::fs::write(busy.join(&bn), "x").unwrap();
    let (idle, iname) = temp.allocate("idle.bin").unwrap();
    std::fs::write(idle.join(&iname), "x").unwrap();
    temp.release(&idle);
    let stranger = a.join("rclone-atlas-temp").join("not-a-uuid");
    std::fs::create_dir_all(&stranger).unwrap();
    let outside = a.join("keep.txt");
    std::fs::write(&outside, "keep").unwrap();

    temp.set_dir(b.clone()).unwrap();

    assert!(!idle.exists(), "idle old open removed");
    assert!(busy.join(&bn).exists(), "running open untouched");
    assert!(
        stranger.exists() && outside.exists(),
        "foreign data untouched"
    );
    let (new_dir, _) = temp.allocate("n.bin").unwrap();
    assert!(new_dir.starts_with(std::fs::canonicalize(&b).unwrap()));
    assert!(temp.dir().starts_with(&b));
}

#[test]
fn temp_invalid_dir_change_is_rejected_without_state_change() {
    let tmp = tempfile::tempdir().unwrap();
    let a = tmp.path().join("a");
    let temp = TempFiles::new(a.clone(), 1000);
    let (d, n) = temp.allocate("f").unwrap();
    temp.release(&d);
    std::fs::write(d.join(&n), "x").unwrap();
    for bad in [PathBuf::from("/"), PathBuf::from("relative/dir")] {
        assert!(matches!(
            temp.set_dir(bad.clone()),
            Err(AppError::TempFile(_))
        ));
        assert!(matches!(
            TempFiles::check_dir(&bad),
            Err(AppError::TempFile(_))
        ));
    }
    assert!(temp.dir().starts_with(&a));
    assert!(d.join(&n).exists(), "nothing swept");
}
