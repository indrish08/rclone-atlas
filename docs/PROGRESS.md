# Progress

Nothing is marked "verified" unless a command was run and passed. State below
is as of the W8 branch (`w8-tests-docs`) before merging the other workers; the
controller updates this table after the merge.

Legend: **contract** = signatures only (stubs return not-implemented);
**done** = implemented and tested on Linux; **unverified** = not run anywhere.

| Area | Owner | Status |
|---|---|---|
| Workspace, contracts (models/events/errors/api/migration) | controller | contract in place |
| Tauri shell, prefs, IPC commands, lifecycle | W1 | pending merge |
| rclone discovery / daemon / RC client / RemoteService | W2 | pending merge |
| SQLite cache, DirectoryService, search, bookmarks | W3 | pending merge |
| Transfers, FileOps, temp files | W4 | pending merge |
| Explorer, navigation, tabs | W5 | pending merge |
| Design system, shell, settings, setup | W6 | pending merge |
| Search/transfers/cache/info/bookmarks/remotes UI | W7 | pending merge |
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

* `models.rs`: enum struct-variant fields (`OpenFileResult::Started.job_id`,
  `LiveSearchEvent.*` fields) serialise snake_case; `ipc.ts` expects camelCase.
  Needs `#[serde(rename_all_fields = "camelCase")]` (controller-owned file).
  Tracked by `it.fails` cases in `tests/contract/models.test.ts`.
