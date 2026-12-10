# Architecture

Rclone Atlas is a cache-first desktop file manager for rclone: Tauri 2 shell,
a Rust core, and a React UI. rclone itself does all provider work; the app
drives a **managed `rclone rcd`** over authenticated loopback HTTP (RC API).
Status of each piece: see `docs/PROGRESS.md`.

```
React UI (Vite, TS)  <-- typed IPC (src/lib/ipc.ts) -->  src-tauri (commands, state, lifecycle)
                                                              |
                                                       crates/atlas-core
   RemoteService  DirectoryService  SearchService  BookmarkStore  TransferManager  FileOps  PrefsService
        \________________ Arc<dyn RcloneApi> ________________/            |            SQLite (sqlx)
                              |                                           |
                        RcloneManager (daemon + RcClient)            metadata cache,
                              |  HTTP 127.0.0.1:<port>, Basic auth     transfers, prefs
                        rclone rcd  ->  remotes (cloud, sftp, local, ...)
```

## Crates and layout

* `crates/atlas-core` — all logic, no Tauri dependency (`cargo test -p atlas-core`).
  * `models.rs`, `error.rs`, `events.rs`, `rclone/api.rs` — fixed contracts.
  * `rclone/` — discovery, daemon supervision, RC client, `RemoteService`.
  * `cache/` — snapshots, cache-first `DirectoryService`, search, bookmarks.
  * `transfers/` — queue/poller (`TransferManager`), `FileOps`, `TempFiles`.
  * `db.rs` + `migrations/` — SQLite; `redact.rs` — secret scrubbing;
    `testing.rs` — `FakeRclone` (feature `testing`).
* `src-tauri` — Tauri 2 commands (one per entry of `src/lib/ipc.ts`), event
  sink, opener, startup/shutdown.
* `src` — React 19 UI: `features/*` (explorer, navigation, remotes, search,
  transfers, info, cache, bookmarks, settings, setup), `components/ui`,
  `stores` (Zustand), TanStack Query + Virtual, Zod.
* `tests`, `crates/atlas-core/tests` — mock RC server, real-rclone tests,
  Rust<->TS contract fixtures.

## Key flows

* **Browsing (cache-first):** `get_directory` returns the SQLite snapshot
  immediately when present and revalidates in the background (TTL setting);
  results arrive as `directory:listing` / `directory:status` events. "Not
  indexed" is never shown as "empty"; a failed refresh keeps the snapshot
  (`offlineCached` / `refreshFailed`). Indexing is lazy: only opened directories.
* **Transfers:** `TransferManager` queues app-level jobs, starts each as an RC
  async job (`_async`, `_group`), polls `job/status` + `core/stats{group}`,
  persists history, and marks jobs `Interrupted` after a crash or daemon
  restart (via `RcJobHandle.instance`). Nothing is auto-retried destructively.
* **Mutations:** `FileOps` (mkdir/rename/delete) call RC, then tell the
  `CacheInvalidator` which paths changed so snapshots revalidate and in-flight
  stale refreshes cannot commit.
* **Offline:** with rclone unavailable, `RemoteService` returns stored remotes
  as `Offline`; cached directories stay browsable.
* **Errors:** `AppError` -> `ErrorDto {kind, message(redacted), retryable}`
  across IPC. **Events:** `AppEvent::name()` strings are part of the contract.

## Constraints that shape the design

Remote paths are canonical `RemotePath` (never OS-normalised); rclone args are
structured JSON; secrets only in memory/env; all rclone text is redacted; byte
counts follow D5. Detailed rclone behaviour: `docs/RCLONE_RC_NOTES.md`.
Security: `docs/SECURITY.md`. Windows: `docs/WINDOWS.md`. Decisions:
`docs/DECISIONS.md`. Original plan: `docs/PLAN.md`.

## Shutdown and orphaned-daemon recovery

* Unix: SIGTERM/SIGINT/SIGHUP are routed to `app.exit(0)`, so the normal bounded shutdown
  (transfers, then rclone) runs; repeated signals are absorbed. Verified on Linux (xvfb).
* Crash/SIGKILL: at spawn the manager records `{pid, port, start_time}` in
  `<app data dir>/rcd-state.json`; the next start terminates that process only if pid, `/proc`
  start time and a `rclone ... rcd --rc-addr 127.0.0.1:<port>` command line all match. Removed on
  clean shutdown. Linux only: on macOS/Windows nothing is recorded or killed (orphan possible;
  unverified there).
