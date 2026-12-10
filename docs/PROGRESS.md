# Progress

Nothing is marked "verified" unless a command was run and passed. State below
is as of integration commit after `ba014b9` (2026-12-10).

Legend: **contract** = signatures only (stubs return not-implemented);
**done** = implemented and tested on Linux; **unverified** = not run anywhere.

| Area | Owner | Status |
|---|---|---|
| Workspace, contracts (models/events/errors/api/migration) | controller | contract in place |
| Tauri shell, prefs, IPC commands, lifecycle | W1 | in progress: uncommitted in worktree, not reviewed |
| rclone discovery / daemon / RC client / RemoteService | W2 | implemented; review: 1 critical (Windows `as_raw_handle` compile), 2 important; fixes pending |
| SQLite cache, DirectoryService, search, bookmarks | W3 | implemented; review fix round in progress (overlapping-mutation refresh loss, generation monotonicity) |
| Transfers, FileOps, temp files | W4 | implemented; review fix round pending (persist vs clear_finished race, Error-policy bypass on concurrent enqueue) |
| Explorer, navigation, tabs | W5 | merged, reviewed |
| Design system, shell, settings, setup | W6 | merged, reviewed |
| Search/transfers/cache/info/bookmarks/remotes UI | W7 | merged, reviewed |
| Mock RC server (`tests/support/mock_rc.rs`) | W8 | done, 10 self-tests pass |
| Real `rclone rcd` behaviour tests | W8 | done, 11 tests pass (rclone 1.60.1, Linux) |
| RcClient integration tests vs mock | W8 | written, **not compiled** (`tests/pending/rc_client.rs.txt`) until W2 merges |
| Real-rclone service tests (`real_rclone.rs`) | W8 | compile; `#[ignore]` until W2/W4 merge, **never run** |
| Redaction (URL userinfo etc.) + tests | W8 | done, 9 tests pass |
| Rust<->TS contract fixtures | W8 | done; found real casing bug (see below) |
| Docs, Claude infra, CI workflow | W8 | written; CI **never run** |
| Windows (Job Object, CREATE_NO_WINDOW, paths, installer) | - | **unverified** |
| Real cloud providers (rate limits, auth errors, trash semantics) | - | **unverified** |

## Known issues

* Fixed (483c63f): tagged-enum struct-variant fields now serialise camelCase;
  the contract test runs with no known drift (ba014b9).
* Frontend verified on Linux after the W8 merge: tsc, eslint, vitest (163 tests), vite build.
