//! SQLite repository for the metadata cache: snapshot read/commit, failure
//! bookkeeping, subtree invalidation and statistics. All functions are
//! self-contained (they acquire their own connection / transaction) and never
//! call back into the pool while holding one, so they are safe on the
//! single-connection in-memory test database.

use std::collections::{HashMap, HashSet};

use sqlx::sqlite::SqliteRow;
use sqlx::{Row, SqliteConnection, SqlitePool};

use crate::error::{AppError, AppResult, ErrorKind};
use crate::models::*;

const ENTRY_CHUNK: usize = 200;
const PATH_CHUNK: usize = 500;

#[derive(Debug, Clone)]
pub struct DirRow {
    pub last_success_at: Option<Timestamp>,
    pub last_attempt_at: Option<Timestamp>,
    pub generation: i64,
    pub refresh_status: String,
    pub error_summary: Option<String>,
    pub error_kind: Option<String>,
    pub invalidated: bool,
}

impl DirRow {
    /// A directory row without `last_success_at` is "not indexed" (e.g. only a
    /// failed attempt was recorded), never an empty directory.
    pub fn has_snapshot(&self) -> bool {
        self.last_success_at.is_some()
    }

    pub fn failed(&self) -> bool {
        self.refresh_status == "failed"
    }

    pub fn error_kind(&self) -> Option<ErrorKind> {
        let k = self.error_kind.as_deref()?;
        serde_json::from_value(serde_json::Value::String(k.to_string())).ok()
    }
}

#[derive(Debug, Clone)]
pub struct Snapshot {
    pub row: DirRow,
    pub entries: Vec<FileEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommitResult {
    Committed {
        generation: i64,
        /// Entry set differs from the previous snapshot.
        changed: bool,
        had_snapshot: bool,
    },
    /// The directory's generation moved (or the row vanished) since the fetch
    /// started; nothing was written.
    Superseded,
}

/// Cache invalidation produced from a [`crate::events::Mutation`].
#[derive(Debug, Default)]
pub struct InvalidationPlan {
    /// Flag exactly these directories `invalidated`.
    pub invalidate_exact: Vec<RemotePath>,
    /// Flag these directories and every cached descendant.
    pub invalidate_subtree: Vec<RemotePath>,
    /// Drop snapshots of the subtree and the entry row at the path itself.
    pub drop_subtree: Vec<RemotePath>,
    /// Drop snapshots of the subtree but keep the entry row at the path.
    pub drop_data: Vec<RemotePath>,
}

pub fn kind_to_string(kind: ErrorKind) -> String {
    match serde_json::to_value(kind) {
        Ok(serde_json::Value::String(s)) => s,
        _ => "internal".to_string(),
    }
}

fn to_i64(v: u64) -> i64 {
    i64::try_from(v).unwrap_or(i64::MAX)
}

/// `(exact, range_start, range_end)` such that a path `x` is in the subtree of
/// `p` iff `x = p OR (x >= p/ AND x < p0)` under BINARY collation (`'0'` is
/// the character after `'/'`). Exact and case-sensitive, unlike `LIKE`.
fn subtree_bounds(path: &str) -> (String, String, String) {
    (path.to_string(), format!("{path}/"), format!("{path}0"))
}

pub fn escape_like(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(c, '\\' | '%' | '_') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

async fn remote_id(conn: &mut SqliteConnection, name: &str) -> AppResult<Option<i64>> {
    Ok(sqlx::query_scalar("SELECT id FROM remotes WHERE name = ?")
        .bind(name)
        .fetch_optional(conn)
        .await?)
}

async fn ensure_remote(conn: &mut SqliteConnection, name: &str) -> AppResult<i64> {
    sqlx::query("INSERT INTO remotes (name) VALUES (?) ON CONFLICT(name) DO NOTHING")
        .bind(name)
        .execute(&mut *conn)
        .await?;
    remote_id(conn, name)
        .await?
        .ok_or_else(|| AppError::Internal("remote row missing".into()))
}

fn dir_row_from(r: &SqliteRow) -> DirRow {
    DirRow {
        last_success_at: r.get("last_success_at"),
        last_attempt_at: r.get("last_attempt_at"),
        generation: r.get("generation"),
        refresh_status: r.get("refresh_status"),
        error_summary: r.get("error_summary"),
        error_kind: r.get("error_kind"),
        invalidated: r.get::<i64, _>("invalidated") != 0,
    }
}

const DIR_COLS: &str = "last_success_at, last_attempt_at, generation, refresh_status, error_summary, error_kind, invalidated";

async fn dir_row_conn(
    conn: &mut SqliteConnection,
    remote_id: i64,
    path: &str,
) -> AppResult<Option<DirRow>> {
    let sql = format!("SELECT {DIR_COLS} FROM directories WHERE remote_id = ? AND path = ?");
    let row = sqlx::query(&sql)
        .bind(remote_id)
        .bind(path)
        .fetch_optional(conn)
        .await?;
    Ok(row.as_ref().map(dir_row_from))
}

pub async fn dir_row(pool: &SqlitePool, loc: &RemotePath) -> AppResult<Option<DirRow>> {
    let mut conn = pool.acquire().await?;
    let Some(rid) = remote_id(&mut conn, &loc.remote).await? else {
        return Ok(None);
    };
    dir_row_conn(&mut conn, rid, &loc.path).await
}

pub fn entry_from_row(r: &SqliteRow) -> FileEntry {
    FileEntry {
        name: r.get("name"),
        path: r.get("path"),
        is_dir: r.get::<i64, _>("is_dir") != 0,
        size: r.get::<Option<i64>, _>("size").map(|v| v.max(0) as u64),
        mod_time: r.get("mod_time"),
        mime_type: r.get("mime_type"),
        provider_id: r.get("provider_id"),
    }
}

/// The committed snapshot of `loc`, or `None` when it was never successfully
/// listed. Read inside one transaction so directory row and entries agree.
pub async fn read_snapshot(pool: &SqlitePool, loc: &RemotePath) -> AppResult<Option<Snapshot>> {
    let mut tx = pool.begin().await?;
    let Some(rid) = remote_id(&mut tx, &loc.remote).await? else {
        return Ok(None);
    };
    let Some(row) = dir_row_conn(&mut tx, rid, &loc.path).await? else {
        return Ok(None);
    };
    if !row.has_snapshot() {
        return Ok(None);
    }
    let rows = sqlx::query(
        "SELECT name, path, is_dir, size, mod_time, mime_type, provider_id FROM entries \
         WHERE remote_id = ? AND parent_path = ? \
         ORDER BY is_dir DESC, name COLLATE NOCASE, name",
    )
    .bind(rid)
    .bind(&loc.path)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Some(Snapshot {
        row,
        entries: rows.iter().map(entry_from_row).collect(),
    }))
}

/// Current committed generation (0 when there is no row).
pub async fn generation(pool: &SqlitePool, loc: &RemotePath) -> AppResult<i64> {
    Ok(dir_row(pool, loc).await?.map_or(0, |r| r.generation))
}

pub async fn has_snapshot(pool: &SqlitePool, loc: &RemotePath) -> AppResult<bool> {
    Ok(dir_row(pool, loc).await?.is_some_and(|r| r.has_snapshot()))
}

pub async fn has_cache(pool: &SqlitePool, remote: &str) -> AppResult<bool> {
    let n: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM directories d JOIN remotes r ON r.id = d.remote_id \
         WHERE r.name = ? AND d.last_success_at IS NOT NULL",
    )
    .bind(remote)
    .fetch_one(pool)
    .await?;
    Ok(n > 0)
}

#[derive(PartialEq)]
struct EntryKey {
    name: String,
    is_dir: bool,
    size: Option<i64>,
    mod_time: Option<i64>,
    mime_type: Option<String>,
    provider_id: Option<String>,
}

fn key_of(e: &FileEntry) -> EntryKey {
    EntryKey {
        name: e.name.clone(),
        is_dir: e.is_dir,
        size: e.size.map(to_i64),
        mod_time: e.mod_time,
        mime_type: e.mime_type.clone(),
        provider_id: e.provider_id.clone(),
    }
}

/// Atomically replace the snapshot of `loc` with `entries`.
///
/// Guarded by `expected_generation`: if the directory's committed generation
/// is not the one observed before the fetch started, a newer snapshot already
/// exists and this (older) result is discarded.
pub async fn commit_snapshot(
    pool: &SqlitePool,
    loc: &RemotePath,
    entries: &[FileEntry],
    expected_generation: i64,
    now: Timestamp,
) -> AppResult<CommitResult> {
    // Last occurrence wins for duplicate paths; keep only direct children.
    let mut unique: HashMap<&str, &FileEntry> = HashMap::with_capacity(entries.len());
    for e in entries {
        unique.insert(e.path.as_str(), e);
    }
    let mut tx = pool.begin().await?;
    let rid = ensure_remote(&mut tx, &loc.remote).await?;
    let existing = dir_row_conn(&mut tx, rid, &loc.path).await?;
    let current_gen = existing.as_ref().map_or(0, |r| r.generation);
    if current_gen != expected_generation {
        return Ok(CommitResult::Superseded);
    }
    let had_snapshot = existing.as_ref().is_some_and(|r| r.has_snapshot());

    let old_rows = sqlx::query(
        "SELECT name, path, is_dir, size, mod_time, mime_type, provider_id FROM entries \
         WHERE remote_id = ? AND parent_path = ?",
    )
    .bind(rid)
    .bind(&loc.path)
    .fetch_all(&mut *tx)
    .await?;
    let old: HashMap<String, FileEntry> = old_rows
        .iter()
        .map(entry_from_row)
        .map(|e| (e.path.clone(), e))
        .collect();

    let mut changed = old.len() != unique.len();
    if !changed {
        changed = unique.iter().any(|(p, e)| match old.get(*p) {
            Some(o) => key_of(o) != key_of(e),
            None => true,
        });
    }

    // Globally monotonic, so it also survives the row having been dropped.
    let generation: i64 = sqlx::query_scalar(
        "UPDATE generation_counter SET value = value + 1 WHERE id = 1 RETURNING value",
    )
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO directories \
            (remote_id, path, last_success_at, last_attempt_at, generation, entry_count, \
             refresh_status, error_summary, error_kind, invalidated) \
         VALUES (?, ?, ?, ?, ?, ?, 'ok', NULL, NULL, 0) \
         ON CONFLICT(remote_id, path) DO UPDATE SET \
            last_success_at = excluded.last_success_at, \
            last_attempt_at = excluded.last_attempt_at, \
            generation = excluded.generation, \
            entry_count = excluded.entry_count, \
            refresh_status = 'ok', error_summary = NULL, error_kind = NULL, invalidated = 0",
    )
    .bind(rid)
    .bind(&loc.path)
    .bind(now)
    .bind(now)
    .bind(generation)
    .bind(unique.len() as i64)
    .execute(&mut *tx)
    .await?;

    // Remove vanished entries and the cached subtrees of vanished (or
    // replaced-by-file) child directories.
    let gone: Vec<&String> = old
        .keys()
        .filter(|p| !unique.contains_key(p.as_str()))
        .collect();
    for chunk in gone.chunks(PATH_CHUNK) {
        let marks = vec!["?"; chunk.len()].join(",");
        let sql = format!("DELETE FROM entries WHERE remote_id = ? AND path IN ({marks})");
        let mut q = sqlx::query(&sql).bind(rid);
        for p in chunk {
            q = q.bind(p.as_str());
        }
        q.execute(&mut *tx).await?;
    }
    let still_dirs: HashSet<&str> = unique
        .values()
        .filter(|e| e.is_dir)
        .map(|e| e.path.as_str())
        .collect();
    for (path, e) in &old {
        if e.is_dir && !still_dirs.contains(path.as_str()) {
            drop_subtree_tx(&mut tx, rid, path, false).await?;
        }
    }

    let list: Vec<&FileEntry> = unique.values().copied().collect();
    for chunk in list.chunks(ENTRY_CHUNK) {
        let rows = vec!["(?,?,?,?,?,?,?,?,?,?,?)"; chunk.len()].join(",");
        let sql = format!(
            "INSERT INTO entries (remote_id, parent_path, path, name, is_dir, size, mod_time, \
                mime_type, provider_id, generation, last_seen_at) VALUES {rows} \
             ON CONFLICT(remote_id, path) DO UPDATE SET \
                parent_path = excluded.parent_path, name = excluded.name, \
                is_dir = excluded.is_dir, size = excluded.size, mod_time = excluded.mod_time, \
                mime_type = excluded.mime_type, provider_id = excluded.provider_id, \
                generation = excluded.generation, last_seen_at = excluded.last_seen_at"
        );
        let mut q = sqlx::query(&sql);
        for e in chunk {
            q = q
                .bind(rid)
                .bind(&loc.path)
                .bind(&e.path)
                .bind(&e.name)
                .bind(e.is_dir as i64)
                .bind(e.size.map(to_i64))
                .bind(e.mod_time)
                .bind(&e.mime_type)
                .bind(&e.provider_id)
                .bind(generation)
                .bind(now);
        }
        q.execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(CommitResult::Committed {
        generation,
        changed,
        had_snapshot,
    })
}

/// Record a failed refresh. Entries and `last_success_at` are untouched.
pub async fn record_failure(
    pool: &SqlitePool,
    loc: &RemotePath,
    now: Timestamp,
    summary: &str,
    kind: ErrorKind,
) -> AppResult<()> {
    let mut tx = pool.begin().await?;
    let rid = ensure_remote(&mut tx, &loc.remote).await?;
    sqlx::query(
        "INSERT INTO directories \
            (remote_id, path, last_attempt_at, refresh_status, error_summary, error_kind) \
         VALUES (?, ?, ?, 'failed', ?, ?) \
         ON CONFLICT(remote_id, path) DO UPDATE SET \
            last_attempt_at = excluded.last_attempt_at, refresh_status = 'failed', \
            error_summary = excluded.error_summary, error_kind = excluded.error_kind",
    )
    .bind(rid)
    .bind(&loc.path)
    .bind(now)
    .bind(summary)
    .bind(kind_to_string(kind))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

async fn drop_subtree_tx(
    conn: &mut SqliteConnection,
    rid: i64,
    path: &str,
    include_own_entry: bool,
) -> AppResult<()> {
    if path.is_empty() {
        sqlx::query("DELETE FROM directories WHERE remote_id = ?")
            .bind(rid)
            .execute(&mut *conn)
            .await?;
        sqlx::query("DELETE FROM entries WHERE remote_id = ?")
            .bind(rid)
            .execute(&mut *conn)
            .await?;
        return Ok(());
    }
    let (p, lo, hi) = subtree_bounds(path);
    sqlx::query(
        "DELETE FROM directories WHERE remote_id = ? AND (path = ? OR (path >= ? AND path < ?))",
    )
    .bind(rid)
    .bind(&p)
    .bind(&lo)
    .bind(&hi)
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "DELETE FROM entries WHERE remote_id = ? \
         AND (parent_path = ? OR (parent_path >= ? AND parent_path < ?))",
    )
    .bind(rid)
    .bind(&p)
    .bind(&lo)
    .bind(&hi)
    .execute(&mut *conn)
    .await?;
    if include_own_entry {
        sqlx::query("DELETE FROM entries WHERE remote_id = ? AND path = ?")
            .bind(rid)
            .bind(&p)
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}

async fn invalidate_tx(
    conn: &mut SqliteConnection,
    rid: i64,
    path: &str,
    subtree: bool,
) -> AppResult<()> {
    if subtree && path.is_empty() {
        sqlx::query("UPDATE directories SET invalidated = 1 WHERE remote_id = ?")
            .bind(rid)
            .execute(conn)
            .await?;
    } else if subtree {
        let (p, lo, hi) = subtree_bounds(path);
        sqlx::query(
            "UPDATE directories SET invalidated = 1 \
             WHERE remote_id = ? AND (path = ? OR (path >= ? AND path < ?))",
        )
        .bind(rid)
        .bind(&p)
        .bind(&lo)
        .bind(&hi)
        .execute(conn)
        .await?;
    } else {
        sqlx::query("UPDATE directories SET invalidated = 1 WHERE remote_id = ? AND path = ?")
            .bind(rid)
            .bind(path)
            .execute(conn)
            .await?;
    }
    Ok(())
}

/// Apply an [`InvalidationPlan`] in one transaction.
pub async fn apply_plan(pool: &SqlitePool, plan: &InvalidationPlan) -> AppResult<()> {
    let mut tx = pool.begin().await?;
    for loc in &plan.drop_subtree {
        if let Some(rid) = remote_id(&mut tx, &loc.remote).await? {
            drop_subtree_tx(&mut tx, rid, &loc.path, true).await?;
        }
    }
    for loc in &plan.drop_data {
        if let Some(rid) = remote_id(&mut tx, &loc.remote).await? {
            drop_subtree_tx(&mut tx, rid, &loc.path, false).await?;
        }
    }
    for loc in &plan.invalidate_exact {
        if let Some(rid) = remote_id(&mut tx, &loc.remote).await? {
            invalidate_tx(&mut tx, rid, &loc.path, false).await?;
        }
    }
    for loc in &plan.invalidate_subtree {
        if let Some(rid) = remote_id(&mut tx, &loc.remote).await? {
            invalidate_tx(&mut tx, rid, &loc.path, true).await?;
        }
    }
    tx.commit().await?;
    Ok(())
}

/// Delete cached metadata (directories + entries) only.
pub async fn clear(pool: &SqlitePool, scope: &CacheClearScope) -> AppResult<()> {
    let mut tx = pool.begin().await?;
    match scope {
        CacheClearScope::All { .. } => {
            sqlx::query("DELETE FROM entries").execute(&mut *tx).await?;
            sqlx::query("DELETE FROM directories")
                .execute(&mut *tx)
                .await?;
        }
        CacheClearScope::Remote { remote } => {
            if let Some(rid) = remote_id(&mut tx, remote).await? {
                drop_subtree_tx(&mut tx, rid, "", false).await?;
            }
        }
        CacheClearScope::Directory { location } => {
            if let Some(rid) = remote_id(&mut tx, &location.remote).await? {
                drop_subtree_tx(&mut tx, rid, &location.path, false).await?;
            }
        }
    }
    tx.commit().await?;
    Ok(())
}

pub async fn stats(pool: &SqlitePool) -> AppResult<CacheStats> {
    let mut tx = pool.begin().await?;
    let dirs = sqlx::query(
        "SELECT r.id AS id, r.name AS name, COUNT(*) AS n, MAX(d.last_success_at) AS last \
         FROM directories d JOIN remotes r ON r.id = d.remote_id \
         WHERE d.last_success_at IS NOT NULL GROUP BY r.id ORDER BY r.name",
    )
    .fetch_all(&mut *tx)
    .await?;
    let ents: HashMap<i64, i64> =
        sqlx::query("SELECT remote_id, COUNT(*) AS n FROM entries GROUP BY remote_id")
            .fetch_all(&mut *tx)
            .await?
            .iter()
            .map(|r| (r.get("remote_id"), r.get("n")))
            .collect();
    let page_count: i64 = sqlx::query_scalar("PRAGMA page_count")
        .fetch_one(&mut *tx)
        .await?;
    let page_size: i64 = sqlx::query_scalar("PRAGMA page_size")
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;

    let mut remotes = Vec::new();
    let (mut td, mut te) = (0u64, 0u64);
    for r in &dirs {
        let id: i64 = r.get("id");
        let directories = r.get::<i64, _>("n") as u64;
        let entries = ents.get(&id).copied().unwrap_or(0) as u64;
        td += directories;
        te += entries;
        remotes.push(RemoteCacheStats {
            remote: r.get("name"),
            directories,
            entries,
            last_refreshed_at: r.get("last"),
        });
    }
    Ok(CacheStats {
        directories: td,
        entries: te,
        database_bytes: (page_count.max(0) as u64) * (page_size.max(0) as u64),
        remotes,
    })
}

#[cfg(test)]
pub(crate) mod tests_support {
    use crate::models::FileEntry;

    pub fn file(parent: &str, name: &str, size: u64) -> FileEntry {
        FileEntry {
            name: name.into(),
            path: if parent.is_empty() {
                name.into()
            } else {
                format!("{parent}/{name}")
            },
            is_dir: false,
            size: Some(size),
            mod_time: Some(1000),
            mime_type: None,
            provider_id: None,
        }
    }

    pub fn dir(parent: &str, name: &str) -> FileEntry {
        FileEntry {
            is_dir: true,
            size: None,
            ..file(parent, name, 0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::tests_support::*;
    use super::*;
    use crate::db::open_in_memory;

    fn loc(p: &str) -> RemotePath {
        RemotePath::new("gd", p).unwrap()
    }

    #[tokio::test]
    async fn commit_read_and_ordering() {
        let pool = open_in_memory().await.unwrap();
        assert!(read_snapshot(&pool, &loc("")).await.unwrap().is_none());
        let es = vec![
            file("", "b.txt", 2),
            dir("", "Zed"),
            file("", "A.txt", 1),
            dir("", "alpha"),
        ];
        let r = commit_snapshot(&pool, &loc(""), &es, 0, 50).await.unwrap();
        assert_eq!(
            r,
            CommitResult::Committed {
                generation: 1,
                changed: true,
                had_snapshot: false
            }
        );
        let s = read_snapshot(&pool, &loc("")).await.unwrap().unwrap();
        let names: Vec<_> = s.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["alpha", "Zed", "A.txt", "b.txt"]);
        assert_eq!(s.row.generation, 1);
        assert_eq!(s.row.last_success_at, Some(50));
        assert!(!s.row.invalidated);
    }

    #[tokio::test]
    async fn empty_directory_is_distinct_from_not_indexed() {
        let pool = open_in_memory().await.unwrap();
        record_failure(&pool, &loc("x"), 5, "boom", ErrorKind::Timeout)
            .await
            .unwrap();
        // Only a failed attempt: still not indexed.
        assert!(read_snapshot(&pool, &loc("x")).await.unwrap().is_none());
        commit_snapshot(&pool, &loc("x"), &[], 0, 9).await.unwrap();
        let s = read_snapshot(&pool, &loc("x")).await.unwrap().unwrap();
        assert!(s.entries.is_empty());
        assert_eq!(s.row.last_success_at, Some(9));
        assert!(!s.row.failed());
    }

    #[tokio::test]
    async fn generation_guard_and_unchanged_detection() {
        let pool = open_in_memory().await.unwrap();
        let es = vec![file("", "a", 1)];
        commit_snapshot(&pool, &loc(""), &es, 0, 1).await.unwrap();
        // A fetch that started when generation was 0 must not overwrite gen 1.
        let r = commit_snapshot(&pool, &loc(""), &[], 0, 2).await.unwrap();
        assert_eq!(r, CommitResult::Superseded);
        assert_eq!(
            read_snapshot(&pool, &loc(""))
                .await
                .unwrap()
                .unwrap()
                .entries
                .len(),
            1
        );
        let r = commit_snapshot(&pool, &loc(""), &es, 1, 3).await.unwrap();
        assert_eq!(
            r,
            CommitResult::Committed {
                generation: 2,
                changed: false,
                had_snapshot: true
            }
        );
        let r = commit_snapshot(&pool, &loc(""), &[file("", "a", 9)], 2, 4)
            .await
            .unwrap();
        assert!(matches!(r, CommitResult::Committed { changed: true, .. }));
    }

    #[tokio::test]
    async fn failure_preserves_snapshot() {
        let pool = open_in_memory().await.unwrap();
        commit_snapshot(&pool, &loc(""), &[file("", "a", 1)], 0, 10)
            .await
            .unwrap();
        record_failure(&pool, &loc(""), 20, "nope", ErrorKind::RemoteUnavailable)
            .await
            .unwrap();
        let s = read_snapshot(&pool, &loc("")).await.unwrap().unwrap();
        assert_eq!(s.entries.len(), 1);
        assert_eq!(s.row.last_success_at, Some(10));
        assert_eq!(s.row.last_attempt_at, Some(20));
        assert!(s.row.failed());
        assert_eq!(s.row.error_kind(), Some(ErrorKind::RemoteUnavailable));
    }

    #[tokio::test]
    async fn vanished_child_directory_subtree_is_dropped() {
        let pool = open_in_memory().await.unwrap();
        commit_snapshot(
            &pool,
            &loc(""),
            &[dir("", "sub"), dir("", "sub2"), file("", "f", 1)],
            0,
            1,
        )
        .await
        .unwrap();
        commit_snapshot(
            &pool,
            &loc("sub"),
            &[dir("sub", "deep"), file("sub", "x", 1)],
            0,
            1,
        )
        .await
        .unwrap();
        commit_snapshot(&pool, &loc("sub/deep"), &[file("sub/deep", "y", 1)], 0, 1)
            .await
            .unwrap();
        commit_snapshot(&pool, &loc("sub2"), &[file("sub2", "z", 1)], 0, 1)
            .await
            .unwrap();
        // "sub" disappears; "sub2" (shares the prefix "sub") must survive.
        commit_snapshot(&pool, &loc(""), &[dir("", "sub2"), file("", "f", 1)], 1, 2)
            .await
            .unwrap();
        assert!(read_snapshot(&pool, &loc("sub")).await.unwrap().is_none());
        assert!(read_snapshot(&pool, &loc("sub/deep"))
            .await
            .unwrap()
            .is_none());
        assert!(read_snapshot(&pool, &loc("sub2")).await.unwrap().is_some());
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM entries WHERE path LIKE 'sub/%'")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(n, 0);
    }

    #[tokio::test]
    async fn large_snapshot_is_chunked() {
        let pool = open_in_memory().await.unwrap();
        let es: Vec<_> = (0..1234).map(|i| file("", &format!("f{i}"), i)).collect();
        commit_snapshot(&pool, &loc(""), &es, 0, 1).await.unwrap();
        let s = read_snapshot(&pool, &loc("")).await.unwrap().unwrap();
        assert_eq!(s.entries.len(), 1234);
        commit_snapshot(&pool, &loc(""), &es[..600], 1, 2)
            .await
            .unwrap();
        assert_eq!(
            read_snapshot(&pool, &loc(""))
                .await
                .unwrap()
                .unwrap()
                .entries
                .len(),
            600
        );
    }

    #[tokio::test]
    async fn clear_scopes_and_stats() {
        let pool = open_in_memory().await.unwrap();
        for r in ["a", "b"] {
            let root = RemotePath::root(r).unwrap();
            commit_snapshot(&pool, &root, &[dir("", "d"), file("", "f", 1)], 0, 7)
                .await
                .unwrap();
            let d = RemotePath::new(r, "d").unwrap();
            commit_snapshot(&pool, &d, &[file("d", "g", 1)], 0, 8)
                .await
                .unwrap();
        }
        let st = stats(&pool).await.unwrap();
        assert_eq!((st.directories, st.entries), (4, 6));
        assert_eq!(st.remotes.len(), 2);
        assert_eq!(st.remotes[0].last_refreshed_at, Some(8));
        assert!(st.database_bytes > 0);

        clear(
            &pool,
            &CacheClearScope::Directory {
                location: RemotePath::new("a", "d").unwrap(),
            },
        )
        .await
        .unwrap();
        assert!(!has_snapshot(&pool, &RemotePath::new("a", "d").unwrap())
            .await
            .unwrap());
        assert!(has_snapshot(&pool, &RemotePath::root("a").unwrap())
            .await
            .unwrap());
        clear(&pool, &CacheClearScope::Remote { remote: "a".into() })
            .await
            .unwrap();
        assert!(!has_cache(&pool, "a").await.unwrap());
        assert!(has_cache(&pool, "b").await.unwrap());
        clear(&pool, &CacheClearScope::All { confirmed: true })
            .await
            .unwrap();
        let st = stats(&pool).await.unwrap();
        assert_eq!((st.directories, st.entries), (0, 0));
        // The remotes table is not cache data.
        assert_eq!(crate::db::remote_rows(&pool).await.unwrap().len(), 2);
    }
}
