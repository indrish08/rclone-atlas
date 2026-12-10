//! Cached search over the local index (FTS5 trigram with a LIKE fallback) and
//! explicit, cancellable live recursive search over a remote.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use sqlx::sqlite::Sqlite;
use sqlx::{QueryBuilder, Row, SqlitePool};
use tokio::sync::{watch, OnceCell};
use tokio::task::JoinSet;

use super::backoff::Backoff;
use super::store::{entry_from_row, escape_like};
use crate::error::{AppError, AppResult};
use crate::events::{AppEvent, EventSink};
use crate::models::*;
use crate::rclone::RcloneApi;

const MAX_LIMIT: u32 = 1000;
const LIVE_CONCURRENCY: usize = 2;
/// The trigram tokenizer cannot match fewer than 3 characters.
const FTS_MIN_CHARS: usize = 3;

pub struct SearchService {
    pool: SqlitePool,
    api: Arc<dyn RcloneApi>,
    events: Arc<dyn EventSink>,
    fts: OnceCell<bool>,
    live: Mutex<HashMap<String, watch::Sender<bool>>>,
    backoff: Backoff,
}

impl SearchService {
    pub fn new(pool: SqlitePool, api: Arc<dyn RcloneApi>, events: Arc<dyn EventSink>) -> Arc<Self> {
        Self::with_backoff(pool, api, events, Backoff::default())
    }

    pub(crate) fn with_backoff(
        pool: SqlitePool,
        api: Arc<dyn RcloneApi>,
        events: Arc<dyn EventSink>,
        backoff: Backoff,
    ) -> Arc<Self> {
        Arc::new(Self {
            pool,
            api,
            events,
            fts: OnceCell::new(),
            live: Mutex::new(HashMap::new()),
            backoff,
        })
    }

    async fn fts_available(&self) -> bool {
        *self
            .fts
            .get_or_init(|| async {
                sqlx::query_scalar::<_, i64>(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'entries_fts'",
                )
                .fetch_one(&self.pool)
                .await
                .map(|n| n > 0)
                .unwrap_or(false)
            })
            .await
    }

    /// Search the local index only. No network access.
    pub async fn search_cached(&self, query: CacheSearchQuery) -> AppResult<Vec<SearchResult>> {
        let use_fts = self.fts_available().await;
        self.search_cached_with(query, use_fts).await
    }

    pub(crate) async fn search_cached_with(
        &self,
        query: CacheSearchQuery,
        use_fts: bool,
    ) -> AppResult<Vec<SearchResult>> {
        let limit = query.limit.clamp(1, MAX_LIMIT);
        let mut qb = QueryBuilder::<Sqlite>::new(
            "SELECT r.name AS remote, e.name, e.path, e.is_dir, e.size, e.mod_time, \
             e.mime_type, e.provider_id, d.last_success_at AS indexed_at \
             FROM entries e JOIN remotes r ON r.id = e.remote_id \
             LEFT JOIN directories d ON d.remote_id = e.remote_id AND d.path = e.parent_path \
             WHERE 1 = 1",
        );
        match &query.scope {
            SearchScope::All => {}
            SearchScope::Remote { remote } => {
                qb.push(" AND r.name = ").push_bind(remote.clone());
            }
            SearchScope::Directory { location } => {
                qb.push(" AND r.name = ").push_bind(location.remote.clone());
                if !location.is_root() {
                    // LIKE is ASCII-case-insensitive, so the exact prefix
                    // check keeps `Foo/` from matching `foo/`.
                    let prefix = format!("{}/", location.path);
                    qb.push(" AND (e.path = ")
                        .push_bind(location.path.clone())
                        .push(" OR (e.path LIKE ")
                        .push_bind(format!("{}%", escape_like(&prefix)))
                        .push(" ESCAPE '\\' AND substr(e.path, 1, ")
                        .push_bind(prefix.chars().count() as i64)
                        .push(") = ")
                        .push_bind(prefix)
                        .push("))");
                }
            }
        }
        let text = query.text.trim();
        if !text.is_empty() {
            if use_fts && text.chars().count() >= FTS_MIN_CHARS {
                let phrase = format!("\"{}\"", text.replace('"', "\"\""));
                qb.push(" AND e.id IN (SELECT rowid FROM entries_fts WHERE entries_fts MATCH ")
                    .push_bind(phrase)
                    .push(")");
            } else {
                qb.push(" AND e.name LIKE ")
                    .push_bind(format!("%{}%", escape_like(text)))
                    .push(" ESCAPE '\\'");
            }
        }
        match query.kind {
            EntryKindFilter::Any => {}
            EntryKindFilter::Files => {
                qb.push(" AND e.is_dir = 0");
            }
            EntryKindFilter::Directories => {
                qb.push(" AND e.is_dir = 1");
            }
        }
        let exts: Vec<String> = query
            .extensions
            .iter()
            .map(|e| e.trim().trim_start_matches('.').to_lowercase())
            .filter(|e| !e.is_empty())
            .collect();
        if !exts.is_empty() {
            qb.push(" AND e.is_dir = 0 AND (");
            for (i, ext) in exts.iter().enumerate() {
                if i > 0 {
                    qb.push(" OR ");
                }
                qb.push("e.name LIKE ")
                    .push_bind(format!("%.{}", escape_like(ext)))
                    .push(" ESCAPE '\\'");
            }
            qb.push(")");
        }
        if let Some(v) = query.min_size {
            qb.push(" AND e.size >= ")
                .push_bind(i64::try_from(v).unwrap_or(i64::MAX));
        }
        if let Some(v) = query.max_size {
            qb.push(" AND e.size <= ")
                .push_bind(i64::try_from(v).unwrap_or(i64::MAX));
        }
        if let Some(v) = query.modified_after {
            qb.push(" AND e.mod_time >= ").push_bind(v);
        }
        if let Some(v) = query.modified_before {
            qb.push(" AND e.mod_time <= ").push_bind(v);
        }
        qb.push(" ORDER BY e.name COLLATE NOCASE, r.name, e.path LIMIT ")
            .push_bind(limit as i64);
        let rows = qb.build().fetch_all(&self.pool).await?;
        Ok(rows
            .iter()
            .map(|r| SearchResult {
                remote: r.get("remote"),
                entry: entry_from_row(r),
                indexed_at: r.get("indexed_at"),
            })
            .collect())
    }

    /// Explicit user-initiated recursive search over the remote. Streams
    /// `search:live` events; bounded concurrency; cancellable. Results are
    /// never written as complete directory snapshots. Returns the search id.
    pub async fn start_live_search(
        self: &Arc<Self>,
        scope: SearchScope,
        text: String,
    ) -> AppResult<String> {
        let needle = text.trim().to_lowercase();
        if needle.is_empty() {
            return Err(AppError::InvalidInput("search text is empty".into()));
        }
        let roots: Vec<RemotePath> = match scope {
            SearchScope::All => self
                .api
                .list_remotes()
                .await?
                .into_iter()
                .filter_map(|r| RemotePath::root(r.name).ok())
                .collect(),
            SearchScope::Remote { remote } => vec![RemotePath::root(remote)?],
            SearchScope::Directory { location } => vec![location.validated()?],
        };
        let id = uuid::Uuid::new_v4().to_string();
        let (cancel_tx, cancel_rx) = watch::channel(false);
        self.live.lock().unwrap().insert(id.clone(), cancel_tx);
        let this = self.clone();
        let sid = id.clone();
        tokio::spawn(async move {
            let (cancelled, error) = this.run_live(&sid, roots, needle, cancel_rx).await;
            this.live.lock().unwrap().remove(&sid);
            this.events
                .emit(AppEvent::LiveSearch(LiveSearchEvent::Finished {
                    search_id: sid,
                    cancelled,
                    error: error.map(|e| e.to_dto()),
                }));
        });
        Ok(id)
    }

    pub fn cancel_live_search(&self, search_id: &str) {
        if let Some(tx) = self.live.lock().unwrap().get(search_id) {
            let _ = tx.send(true);
        }
    }

    /// BFS over directories, at most `LIVE_CONCURRENCY` listings in flight.
    /// Returns `(cancelled, error)`; `error` is set only when nothing could be
    /// listed at all (individual unreadable subdirectories are skipped).
    async fn run_live(
        &self,
        search_id: &str,
        roots: Vec<RemotePath>,
        needle: String,
        mut cancel: watch::Receiver<bool>,
    ) -> (bool, Option<AppError>) {
        let mut frontier: VecDeque<RemotePath> = roots.into();
        let mut tasks: JoinSet<(RemotePath, AppResult<Vec<FileEntry>>)> = JoinSet::new();
        let mut scanned = 0u64;
        let mut first_error: Option<AppError> = None;
        loop {
            while tasks.len() < LIVE_CONCURRENCY {
                let Some(dir) = frontier.pop_front() else {
                    break;
                };
                let api = self.api.clone();
                let backoff = self.backoff;
                tasks.spawn(async move {
                    let r = backoff.run(|| api.list_dir(&dir)).await;
                    (dir, r)
                });
            }
            if tasks.is_empty() {
                break;
            }
            let joined = tokio::select! {
                _ = cancel.wait_for(|c| *c) => {
                    tasks.abort_all();
                    return (true, None);
                }
                j = tasks.join_next() => j,
            };
            let Some(Ok((dir, result))) = joined else {
                continue;
            };
            match result {
                Ok(entries) => {
                    scanned += 1;
                    let mut hits = Vec::new();
                    for e in entries {
                        if e.is_dir {
                            if let Ok(child) = dir.join(&e.name) {
                                frontier.push_back(child);
                            }
                        }
                        if e.name.to_lowercase().contains(&needle) {
                            hits.push(SearchResult {
                                remote: dir.remote.clone(),
                                entry: e,
                                indexed_at: None,
                            });
                        }
                    }
                    if !hits.is_empty() {
                        self.events
                            .emit(AppEvent::LiveSearch(LiveSearchEvent::Results {
                                search_id: search_id.to_string(),
                                results: hits,
                            }));
                    }
                    self.events
                        .emit(AppEvent::LiveSearch(LiveSearchEvent::Progress {
                            search_id: search_id.to_string(),
                            directories_scanned: scanned,
                        }));
                }
                Err(e) => {
                    tracing::debug!(
                        "live search skipped {}: {}",
                        dir.display(),
                        crate::redact::redact(&e.to_string())
                    );
                    first_error.get_or_insert(e);
                }
            }
        }
        (false, if scanned == 0 { first_error } else { None })
    }
}

#[cfg(test)]
mod tests {
    use super::super::store::{commit_snapshot, tests_support::*};
    use super::*;
    use crate::db::open_in_memory;
    use crate::events::RecordingEventSink;
    use crate::testing::FakeRclone;
    use std::time::Duration;

    fn q(text: &str) -> CacheSearchQuery {
        CacheSearchQuery {
            text: text.into(),
            scope: SearchScope::All,
            kind: EntryKindFilter::Any,
            extensions: vec![],
            min_size: None,
            max_size: None,
            modified_after: None,
            modified_before: None,
            limit: 100,
        }
    }

    fn names(r: &[SearchResult]) -> Vec<String> {
        r.iter()
            .map(|x| format!("{}:{}", x.remote, x.entry.path))
            .collect()
    }

    async fn setup() -> Arc<SearchService> {
        let pool = open_in_memory().await.unwrap();
        let gd = RemotePath::root("gd").unwrap();
        let docs = RemotePath::new("gd", "My_Docs").unwrap();
        let other = RemotePath::new("gd", "MyXDocs").unwrap();
        let lower = RemotePath::new("gd", "my_docs").unwrap();
        let s3 = RemotePath::root("s3").unwrap();
        let mut report = file("My_Docs", "Report 100%.PDF", 5000);
        report.mod_time = Some(2_000);
        let mut old = file("My_Docs", "report_old.pdf", 10);
        old.mod_time = Some(500);
        commit_snapshot(
            &pool,
            &gd,
            &[
                dir("", "My_Docs"),
                dir("", "MyXDocs"),
                dir("", "my_docs"),
                file("", "readme.md", 1),
            ],
            0,
            100,
        )
        .await
        .unwrap();
        commit_snapshot(
            &pool,
            &docs,
            &[report, old, dir("My_Docs", "Reports")],
            0,
            200,
        )
        .await
        .unwrap();
        commit_snapshot(&pool, &other, &[file("MyXDocs", "report.pdf", 7)], 0, 300)
            .await
            .unwrap();
        commit_snapshot(
            &pool,
            &lower,
            &[file("my_docs", "report-lower.txt", 7)],
            0,
            400,
        )
        .await
        .unwrap();
        commit_snapshot(
            &pool,
            &s3,
            &[file("", "REPORT.txt", 9), file("", "Straße.TXT", 9)],
            0,
            500,
        )
        .await
        .unwrap();
        SearchService::new(
            pool,
            Arc::new(FakeRclone::new()),
            Arc::new(RecordingEventSink::default()),
        )
    }

    #[tokio::test]
    async fn fts5_trigram_is_available() {
        let s = setup().await;
        assert!(s.fts_available().await);
        let n: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM entries_fts WHERE entries_fts MATCH '\"eport\"'",
        )
        .fetch_one(&s.pool)
        .await
        .unwrap();
        assert!(n >= 4, "trigram substring match works, got {n}");
        // Index stays in sync through upsert/delete.
        let rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM entries")
            .fetch_one(&s.pool)
            .await
            .unwrap();
        let idx: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM entries_fts")
            .fetch_one(&s.pool)
            .await
            .unwrap();
        assert_eq!(rows, idx);
    }

    #[tokio::test]
    async fn text_is_case_insensitive_substring_and_reports_indexed_at() {
        let s = setup().await;
        let r = s.search_cached(q("REPORT")).await.unwrap();
        assert_eq!(r.len(), 6);
        let pdf = r
            .iter()
            .find(|x| x.entry.name == "Report 100%.PDF")
            .unwrap();
        assert_eq!(pdf.indexed_at, Some(200));
        assert_eq!(pdf.remote, "gd");
        let r = s.search_cached(q("100%")).await.unwrap();
        assert_eq!(names(&r), ["gd:My_Docs/Report 100%.PDF"]);
        // Quotes in the query must not break the FTS expression.
        assert!(s.search_cached(q("\"re\" OR x*")).await.unwrap().is_empty());
        // Empty text lists everything (subject to filters/limit).
        assert_eq!(s.search_cached(q("")).await.unwrap().len(), 11);
    }

    #[tokio::test]
    async fn fts_and_like_fallback_agree() {
        let s = setup().await;
        for text in [
            "report", "REPORT", "port", "100%", "_old", ".pdf", "my_", "docs", "re", "r", "x",
        ] {
            let a = s.search_cached_with(q(text), true).await.unwrap();
            let b = s.search_cached_with(q(text), false).await.unwrap();
            assert_eq!(names(&a), names(&b), "query {text:?}");
        }
        // Wildcards are literals in both paths.
        for fts in [true, false] {
            assert!(s
                .search_cached_with(q("%%%"), fts)
                .await
                .unwrap()
                .is_empty());
            assert!(s
                .search_cached_with(q("r_p"), fts)
                .await
                .unwrap()
                .is_empty());
            assert_eq!(s.search_cached_with(q("_old"), fts).await.unwrap().len(), 1);
        }
    }

    #[tokio::test]
    async fn scopes_and_escaping() {
        let s = setup().await;
        let mut query = q("report");
        query.scope = SearchScope::Remote {
            remote: "s3".into(),
        };
        assert_eq!(
            names(&s.search_cached(query.clone()).await.unwrap()),
            ["s3:REPORT.txt"]
        );
        // Directory scope: `My_Docs` must not match `MyXDocs` (`_` literal) or `my_docs` (case).
        query.scope = SearchScope::Directory {
            location: RemotePath::new("gd", "My_Docs").unwrap(),
        };
        let r = s.search_cached(query.clone()).await.unwrap();
        assert_eq!(
            names(&r),
            [
                "gd:My_Docs/Report 100%.PDF",
                "gd:My_Docs/report_old.pdf",
                "gd:My_Docs/Reports"
            ]
        );
        query.scope = SearchScope::Directory {
            location: RemotePath::root("gd").unwrap(),
        };
        assert_eq!(s.search_cached(query.clone()).await.unwrap().len(), 5);
        // The directory entry itself is part of its scope.
        let mut q2 = q("My_Docs");
        q2.scope = SearchScope::Directory {
            location: RemotePath::new("gd", "My_Docs").unwrap(),
        };
        assert_eq!(names(&s.search_cached(q2).await.unwrap()), ["gd:My_Docs"]);
    }

    #[tokio::test]
    async fn kind_extension_size_date_filters_and_limit() {
        let s = setup().await;
        let mut f = q("report");
        f.kind = EntryKindFilter::Directories;
        assert_eq!(
            names(&s.search_cached(f).await.unwrap()),
            ["gd:My_Docs/Reports"]
        );
        let mut f = q("report");
        f.kind = EntryKindFilter::Files;
        f.extensions = vec![".PDF".into()];
        assert_eq!(s.search_cached(f.clone()).await.unwrap().len(), 3);
        f.min_size = Some(100);
        assert_eq!(
            names(&s.search_cached(f.clone()).await.unwrap()),
            ["gd:My_Docs/Report 100%.PDF"]
        );
        f.min_size = None;
        f.max_size = Some(10);
        assert_eq!(s.search_cached(f.clone()).await.unwrap().len(), 2);
        f.max_size = None;
        f.modified_after = Some(1000);
        assert_eq!(s.search_cached(f.clone()).await.unwrap().len(), 2);
        f.modified_after = Some(1001);
        assert_eq!(
            names(&s.search_cached(f.clone()).await.unwrap()),
            ["gd:My_Docs/Report 100%.PDF"]
        );
        f.modified_after = None;
        f.modified_before = Some(999);
        assert_eq!(
            names(&s.search_cached(f).await.unwrap()),
            ["gd:My_Docs/report_old.pdf"]
        );
        let mut f = q("");
        f.limit = 0;
        assert_eq!(
            s.search_cached(f.clone()).await.unwrap().len(),
            1,
            "limit clamps to >= 1"
        );
        f.limit = 50_000;
        assert_eq!(s.search_cached(f).await.unwrap().len(), 11);
    }

    #[tokio::test]
    async fn index_follows_replaced_and_removed_entries() {
        let s = setup().await;
        let docs = RemotePath::new("gd", "My_Docs").unwrap();
        let gen = super::super::store::generation(&s.pool, &docs)
            .await
            .unwrap();
        commit_snapshot(&s.pool, &docs, &[file("My_Docs", "fresh.txt", 1)], gen, 900)
            .await
            .unwrap();
        assert!(s.search_cached(q("report_old")).await.unwrap().is_empty());
        assert!(s.search_cached(q("100%")).await.unwrap().is_empty());
        assert_eq!(
            names(&s.search_cached(q("fresh")).await.unwrap()),
            ["gd:My_Docs/fresh.txt"]
        );
    }

    async fn live_env(
        delay_ms: u64,
    ) -> (Arc<SearchService>, Arc<FakeRclone>, Arc<RecordingEventSink>) {
        let fake = Arc::new(FakeRclone::new());
        fake.add_remote("gd");
        fake.list_delay_ms
            .store(delay_ms, std::sync::atomic::Ordering::SeqCst);
        let ev = Arc::new(RecordingEventSink::default());
        let s = SearchService::with_backoff(
            open_in_memory().await.unwrap(),
            fake.clone(),
            ev.clone(),
            Backoff {
                base_ms: 1,
                max_attempts: 2,
                max_retry_after_ms: 5,
            },
        );
        (s, fake, ev)
    }

    async fn finished(ev: &RecordingEventSink, id: &str) -> Vec<LiveSearchEvent> {
        for _ in 0..400 {
            let all: Vec<LiveSearchEvent> =
                ev.0.lock()
                    .unwrap()
                    .iter()
                    .filter_map(|e| match e {
                        AppEvent::LiveSearch(l) => Some(l.clone()),
                        _ => None,
                    })
                    .collect();
            if all.iter().any(
                |e| matches!(e, LiveSearchEvent::Finished { search_id, .. } if search_id == id),
            ) {
                return all;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("live search did not finish");
    }

    #[tokio::test]
    async fn live_search_walks_the_tree_without_writing_snapshots() {
        let (s, fake, ev) = live_env(0).await;
        fake.add_file("gd", "a/b/Needle.txt", 1);
        fake.add_file("gd", "a/other", 1);
        fake.add_file("gd", "needle-root", 1);
        fake.add_dir("gd", "c/needle-dir");
        let id = s
            .start_live_search(
                SearchScope::Remote {
                    remote: "gd".into(),
                },
                " NEEDLE ".into(),
            )
            .await
            .unwrap();
        let evs = finished(&ev, &id).await;
        let mut found: Vec<String> = evs
            .iter()
            .flat_map(|e| match e {
                LiveSearchEvent::Results { results, .. } => {
                    results.iter().map(|r| r.entry.path.clone()).collect()
                }
                _ => vec![],
            })
            .collect();
        found.sort();
        assert_eq!(found, ["a/b/Needle.txt", "c/needle-dir", "needle-root"]);
        let progress = evs
            .iter()
            .filter_map(|e| match e {
                LiveSearchEvent::Progress {
                    directories_scanned,
                    ..
                } => Some(*directories_scanned),
                _ => None,
            })
            .max();
        assert_eq!(progress, Some(5)); // root, a, a/b, c, c/needle-dir
        assert!(matches!(
            evs.last().unwrap(),
            LiveSearchEvent::Finished {
                cancelled: false,
                error: None,
                ..
            }
        ));
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM directories")
            .fetch_one(&s.pool)
            .await
            .unwrap();
        assert_eq!(n, 0);
        assert!(s
            .start_live_search(SearchScope::All, "  ".into())
            .await
            .is_err());
    }

    #[tokio::test]
    async fn live_search_can_be_cancelled() {
        let (s, fake, ev) = live_env(50).await;
        for i in 0..20 {
            fake.add_file("gd", &format!("d{i}/f"), 1);
        }
        let id = s
            .start_live_search(SearchScope::All, "zzz".into())
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(80)).await;
        s.cancel_live_search(&id);
        let evs = finished(&ev, &id).await;
        assert!(matches!(
            evs.last().unwrap(),
            LiveSearchEvent::Finished {
                cancelled: true,
                ..
            }
        ));
        let scanned = evs
            .iter()
            .filter(|e| matches!(e, LiveSearchEvent::Progress { .. }))
            .count();
        assert!(scanned < 20, "stopped early, scanned {scanned}");
        // Exactly one Finished, id released.
        assert_eq!(
            evs.iter()
                .filter(|e| matches!(e, LiveSearchEvent::Finished { .. }))
                .count(),
            1
        );
        assert!(s.live.lock().unwrap().is_empty());
        s.cancel_live_search("nope");
    }

    #[tokio::test]
    async fn live_search_reports_error_only_when_nothing_was_listed() {
        let (s, fake, ev) = live_env(0).await;
        fake.add_file("gd", "ok/needle", 1);
        fake.fail_list(
            &RemotePath::new("gd", "ok").unwrap(),
            Some(AppError::PermissionDenied("no".into())),
        );
        let id = s
            .start_live_search(
                SearchScope::Remote {
                    remote: "gd".into(),
                },
                "needle".into(),
            )
            .await
            .unwrap();
        let evs = finished(&ev, &id).await;
        // Root listed fine; the unreadable subdirectory is skipped.
        assert!(matches!(
            evs.last().unwrap(),
            LiveSearchEvent::Finished { error: None, .. }
        ));

        let id = s
            .start_live_search(
                SearchScope::Directory {
                    location: RemotePath::new("gd", "ok").unwrap(),
                },
                "needle".into(),
            )
            .await
            .unwrap();
        let evs = finished(&ev, &id).await;
        let fin = evs
            .iter()
            .find_map(|e| match e {
                LiveSearchEvent::Finished {
                    search_id, error, ..
                } if *search_id == id => Some(error.clone()),
                _ => None,
            })
            .unwrap();
        assert_eq!(fin.unwrap().kind, crate::error::ErrorKind::PermissionDenied);
    }
}
