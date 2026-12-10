---
name: sqlite-cache
description: SQLite metadata cache rules for Rclone Atlas (snapshots, generations, invalidation, search). Use when editing cache/, db.rs or migrations.
---

# SQLite cache rules

* Metadata only: names, sizes, times, ids. Never file contents, tokens or config.
* Runtime queries via sqlx (no `query!` macros). New schema = new migration file; never edit `0001`.
* Snapshot commit is one transaction: upsert `directories` (bump `generation`, set `last_success_at`,
  clear error), delete missing entries, upsert new ones in chunks (stay under the SQLite variable limit),
  drop snapshots of vanished child directories.
* Empty directory = snapshot with 0 entries and `last_success_at` set. No snapshot = "not indexed".
  They must never look the same in the UI.
* Failed refresh: update `last_attempt_at`, `refresh_status='failed'`, redacted `error_summary`; leave
  entries and `last_success_at` alone. Unreachable remote + snapshot => `OfflineCached`.
* Expiry triggers revalidation, never deletion. Only "clear cache" deletes, and only `directories` and
  `entries` rows (never bookmarks, prefs, transfers). `All` needs `confirmed`.
* Concurrency: N concurrent opens of one directory => 1 `list_dir`. A mutation during an in-flight refresh
  must prevent the old result from committing (epoch/generation guard).
* Invalidation mapping: Created -> parent; Deleted -> parent (+subtree); Moved -> both parents, drop old
  subtree, invalidate new; DirectoryChanged -> dir + subtree.
* Search: escape `%`, `_`, `\` in LIKE with `ESCAPE '\'`; clamp limit 1..=1000; FTS5 trigram only if
  available, LIKE fallback for short queries.
* Bookmarks reference remotes by name so clearing the cache never removes them.
* Tests: `db::open_in_memory()` + `FakeRclone` (`list_delay_ms`, `list_count`, `fail_list`).
