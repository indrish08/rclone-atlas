# Rclone Atlas — Implementation Plan

Spec: the project brief (sections 1–31), summarised in `docs/ARCHITECTURE.md`
and in each task below. Where a task is silent, the brief wins.

## Global Constraints

- **Stack:** Tauri 2, Rust stable, Tokio, Serde, Reqwest (HTTP only, no TLS,
  no system proxy), SQLite via SQLx (runtime queries, no compile-time
  `query!` macros), uuid, tracing, thiserror. Frontend: React 19, Vite 8,
  TypeScript strict, Tailwind v4, shadcn-style components on `radix-ui`,
  lucide-react, TanStack Query + Virtual, Zustand, Recharts, Zod. Tests:
  cargo test, Vitest + Testing Library. Lint: ESLint, Prettier.
- **Workspace:** `crates/atlas-core` holds every service and has **no Tauri
  dependency** (build/test it with `cargo test -p atlas-core`, no WebKit
  needed). `src-tauri` is a thin shell: state wiring, commands, lifecycle.
- **Contracts are fixed:** `crates/atlas-core/src/models.rs`, `error.rs`,
  `events.rs`, `rclone/api.rs`, `migrations/0001_init.sql`, `src/types/ipc.ts`,
  `src/lib/ipc.ts`, and the public signatures in every `CONTRACT STUB` file.
  You may **add** items. Changing an existing signature/name requires asking
  the controller (report NEEDS_CONTEXT). Rust models and `src/types/ipc.ts`
  must stay in sync.
- **File ownership:** edit only files your task owns (table below). Need a
  change elsewhere? Report it as a concern — do not edit.
- **Remote paths:** always `RemotePath` (canonical, `/`-separated, case and
  Unicode preserved, `""` root). Never apply Windows/OS path normalisation.
  Never build shell strings; rclone args are structured JSON / argv.
- **Byte counts:** `u64` in Rust, serialised via `models::bytes_serde`
  (number ≤ 2^53−1, else string). TS `ByteCount`; use `@/lib/bytes`.
- **Secrets:** RC credentials and config passwords live only in backend
  memory, never in logs, IPC payloads, the DB, or argv (use env vars). Run all
  rclone/OS-provided text through `redact::redact` before logging or
  returning it. Never persist rclone config contents or tokens.
- **Cache semantics:** metadata only. Lazy indexing (only directories the user
  opens). Never show an empty folder because a refresh failed; "not indexed"
  ≠ "empty". Expiry triggers revalidation, never deletion.
- **Safety:** no auto-retry of destructive ops; deletes need explicit
  confirmation; never operate on a remote root destructively; never silently
  overwrite (default `ConflictPolicy::Error`); never fabricate progress/ETA.
- **Testing:** use `atlas_core::testing::FakeRclone` for unit tests. Real
  rclone (v1.60 installed at `/usr/bin/rclone` in this environment) may be
  used only against temporary local directories with an isolated temp
  `--config`; never the user's config or cloud remotes.
- **Git:** commit as configured in the repo (do not change git config, do not
  add `Co-Authored-By` or any AI attribution trailers). Small, meaningful
  commits. Do not push.
- **Verification before reporting:** Rust: `cargo fmt --all -- --check`,
  `cargo clippy -p <crate> --all-targets -- -D warnings`, `cargo test -p <crate>`.
  Frontend: `npm run lint`, `npm run typecheck`, `npm run test`, `npm run build`.

## File Ownership

| Owner | Files |
|---|---|
| W1 app shell | `src-tauri/**` (all), `crates/atlas-core/src/prefs.rs` |
| W2 rclone | `crates/atlas-core/src/rclone/**` except `api.rs` (may add items to `api.rs` only by asking) |
| W3 cache | `crates/atlas-core/src/cache/**`, `crates/atlas-core/migrations/**` (new migrations only; never edit 0001), `crates/atlas-core/src/db.rs` (may add helpers) |
| W4 transfers | `crates/atlas-core/src/transfers/**` |
| W5 explorer | `src/features/explorer/**`, `src/features/navigation/**`, `src/stores/tabs.ts`, `src/stores/selection.ts`, `src/hooks/useDirectory.ts`, `src/hooks/useShortcuts.ts` (+ new `src/hooks/*` it creates) |
| W6 shell/design | `src/app/**`, `src/components/**`, `src/index.css`, `src/styles/**`, `src/stores/ui.ts`, `src/features/settings/**`, `src/features/setup/**`, `src/hooks/usePreferences.ts`, `src/hooks/useSetupStatus.ts`, `index.html`, `public/**` |
| W7 advanced UI | `src/features/remotes/**`, `src/features/bookmarks/**`, `src/features/search/**`, `src/features/transfers/**`, `src/features/info/**`, `src/features/cache/**`, `src/hooks/useRemotes.ts`, `src/hooks/useTransfers.ts` |
| W8 tests/docs | `crates/atlas-core/tests/**`, `crates/atlas-core/src/redact.rs`, `crates/atlas-core/src/testing.rs` (extend only), `tests/**`, `docs/**` except PLAN.md, `README.md`, `CLAUDE.md`, `AGENTS.md`, `.claude/**`, `.github/**` |
| Controller | Root configs (`Cargo.toml`, `package.json`, lockfiles, `vite.config.ts`, `tsconfig*`, `eslint.config.js`), `models.rs`, `error.rs`, `events.rs`, `rclone/api.rs`, `lib.rs` files, `src/types/ipc.ts`, `src/lib/**`, `docs/PLAN.md` |

New dependencies: ask the controller (report the crate/package and why); do
not edit manifests yourself. Exception: W1 may edit `src-tauri/Cargo.toml`,
W2 may request platform crates (e.g. `windows-sys`) by reporting.

---

## Task 1: Tauri application shell, preferences, IPC commands, lifecycle (W1)

**Owns:** `src-tauri/**`, `crates/atlas-core/src/prefs.rs`.

Build the Tauri 2 shell that wires every core service and exposes the IPC
contract in `src/lib/ipc.ts` exactly (command names, argument names, return
types).

1. `prefs.rs`: implement `PrefsService` over the `preferences` table (key →
   JSON value, `updated_at`). Store `Preferences` under key `preferences` and
   `SessionState` under key `session`. Missing/corrupt values fall back to
   defaults (log a redacted warning). `set` validates: `transfer_concurrency`
   1..=8; `CacheTtl::After.seconds` 10..=7 days; `temp_limit_bytes` ≥ 100 MiB;
   paths, if set, non-empty. Invalid → `AppError::InvalidInput`. Keep an
   in-memory copy so `get()` never touches the DB. Unit tests with
   `db::open_in_memory()`.
2. `src-tauri/src/state.rs`: `AppState` holding `Arc`s of `RcloneManager`,
   `RemoteService`, `DirectoryService`, `SearchService`, `BookmarkStore`,
   `TransferManager`, `FileOps`, `TempFiles`, `PrefsService`. Build it in
   `setup()`: DB at `app_data_dir()/atlas.db`; temp dir = prefs `temp_dir`
   or `app_cache_dir()/open`; services get `Arc<dyn RcloneApi>` = the
   manager. `TauriEventSink` implements `EventSink` via `AppHandle::emit`
   (event name/payload from `AppEvent::name()/payload()`). `TauriOpener`
   implements `FileOpener` via `tauri_plugin_opener::OpenerExt::open_path`
   (never executes; just hands to the OS default handler).
3. Startup sequence (spawned, non-blocking so the window shows instantly):
   load prefs → `RcloneManager::start()` with prefs paths → on Ready,
   `RemoteService::list()` (emits `remotes:updated`) → `TransferManager::init()`
   → temp age cleanup (`TempFiles::clear(Some(temp_max_age_hours))` when
   > 0). No directory refreshes or recursive scans at startup.
4. `src-tauri/src/commands/*.rs`: one thin async command per entry in
   `api` in `src/lib/ipc.ts`, grouped by domain (setup, remotes, directory,
   ops, transfers, search, cache, bookmarks, prefs). Commands validate
   inputs (`RemotePath::validated()`, names via `validate_component`), map
   to services, and return `Result<T, AppError>` (serialises as `ErrorDto`).
   `set_rclone_path` / `set_rclone_config_path` persist to prefs then call
   `RcloneManager::reconfigure`. `unlock_config(password)` passes the
   password to `reconfigure` only in memory. `set_preferences` must also
   apply side effects (rclone paths changed → reconfigure; temp dir/limit →
   rebuild or update `TempFiles` if practical, else document "applies on
   restart"). `delete_entries` with `confirmed=false` → `InvalidInput`.
5. Lifecycle: on `RunEvent::ExitRequested`/`Exit`, await
   `TransferManager::shutdown()` then `RcloneManager::shutdown()` (bounded,
   e.g. 3 s) so no orphan rclone remains. Use `tracing-subscriber` with
   env-filter (default `info`), never logging secrets.
6. Security config: keep the CSP in `tauri.conf.json` strict; capabilities
   minimal (`core:default`, dialog open/ask/message; nothing else unless a
   command needs it — the opener is used from Rust only). Add
   `"withGlobalTauri": false`. Window: decorations on (native), title
   "Rclone Atlas". On Windows, consider `transparent`/mica only behind a
   documented opt-in; default opaque.
7. Tests: unit tests for prefs; a command-layer test that builds services
   over `FakeRclone` + in-memory DB (no Tauri runtime needed — factor the
   wiring into a function that takes `Arc<dyn RcloneApi>`, `Arc<dyn
   EventSink>`, `Arc<dyn FileOpener>`, pool and temp dir).

Verify with `cargo build -p rclone-atlas` (WebKit dev libs are installed
here) plus clippy/fmt/tests. Stub services return "not implemented" until
other workers land — that is expected; your wiring must compile against the
contract signatures.

## Task 2: rclone integration — discovery, RC daemon, client, remotes (W2)

**Owns:** `crates/atlas-core/src/rclone/**` (not `api.rs`).

Verify every endpoint, parameter and response shape against the official docs
(https://rclone.org/rc/, https://rclone.org/commands/rclone_rcd/,
https://rclone.org/docs/#environment-variables) and against the real
rclone 1.60 installed here. Do not invent endpoints.

1. **Discovery** (`discovery.rs`): executable = settings path, else PATH
   lookup (`rclone`/`rclone.exe`), else common Windows locations (e.g.
   `%LOCALAPPDATA%\Microsoft\WinGet\Links`, scoop shims,
   `%ProgramFiles%\rclone`) — only check existence, never execute anything
   but the resolved binary. Version via `rclone version` (argv, no shell,
   timeout 10 s, `CREATE_NO_WINDOW` on Windows). Parse `rclone vX.Y.Z...`;
   minimum supported 1.60 (`RcloneInfo.supported`). Config path via
   `rclone config file` (honouring the custom config path); report it, never
   read the file.
2. **Daemon** (`process.rs`): spawn `rclone rcd` bound to `127.0.0.1:<port>`
   (pick a free port by binding `127.0.0.1:0`, retry on bind failure),
   `--rc-no-auth` must NOT be used. Credentials: 32+ random bytes base64 user
   and pass, passed via env `RCLONE_RC_USER` / `RCLONE_RC_PASS` (not argv);
   register both with `redact::register_secret`. Pass config via
   `--config <path>` when custom, encrypted-config password via env
   `RCLONE_CONFIG_PASS` and set `RCLONE_ASK_PASSWORD=false` so rclone never
   blocks on a prompt. Clear inherited `RCLONE_RC_*` env vars that could
   weaken auth. `kill_on_drop(true)`; on Windows put the child in a Job
   Object with KILL_ON_JOB_CLOSE (request `windows-sys` from the controller
   with exact features) and use CREATE_NO_WINDOW. Readiness: poll `rc/noop`
   with auth until OK (timeout ~10 s). Detect an encrypted config that needs
   a password (rclone exits/prints asking for password; or `config/listremotes`
   errors) → phase `NeedsConfigPassword` / `AppError::ConfigPasswordRequired`.
   Capture stderr into a bounded ring buffer (redacted) for error messages.
3. **Supervision:** a watcher task detects unexpected exit; restarts with
   exponential backoff, max 3 attempts per 5 minutes, then phase `Failed`.
   Every (re)start increments `instance` so old `RcJobHandle`s fail with
   `RcTerminated`. Emit `AppEvent::SetupStatus` on every phase change.
   `shutdown()`: `core/quit`, wait ≤2 s, then kill; only ever our own child.
4. **Client** (`client.rs`): reqwest client (no proxy: `.no_proxy()`),
   basic auth, timeouts (connect 3 s; default request 30 s; `operations/list`
   120 s), JSON POST to `http://127.0.0.1:<port>/<method>`. Map errors:
   HTTP status + rclone error JSON `{error, status, input, path}` →
   `AppError` (404/"directory not found"/"object not found" → NotFound;
   403/permission → PermissionDenied; 429/"rateLimitExceeded"/"too many
   requests" → RateLimited; auth errors from the provider → AuthFailed;
   connection refused while daemon down → RcTerminated; timeouts → Timeout;
   "can't copy/move/purge - not supported" → Unsupported). Never put the
   `input` echo (may contain secrets) in messages; redact everything.
5. **`RcloneApi` for `RcloneManager`** per the mapping in `api.rs`:
   `list_remotes` uses `config/listremotes` then `config/get` per remote and
   keeps ONLY the `type` field (drop the rest immediately; never log it).
   `list_dir`: `operations/list` with `{fs:"name:", remote:path,
   opt:{recurse:false, noModTime:false, noMimeType:false, showHash:false}}`;
   map `Name, Path, Size(-1→None), ModTime(RFC3339→ms), IsDir, MimeType, ID`.
   `stat`: `operations/stat` (`item: null` → `None`). `purge` must refuse
   root (`InvalidInput`) before any call. `start_job`: CopyFile/MoveFile →
   `operations/copyfile|movefile` with `srcFs, srcRemote, dstFs, dstRemote`
   (remote file: fs=`name:`, remote=path; local file: fs=parent dir,
   remote=file name); CopyDir/MoveDir → `sync/copy|move` with `srcFs, dstFs`
   (remote dir fs=`name:path`, local dir fs=path), `createEmptySrcDirs:true`,
   MoveDir `deleteEmptySrcDirs:true`; all with `_async:true, _group:<group>`;
   returns `jobid` + current instance. `job_status`/`stop_job` check the
   instance first. `group_stats` maps `core/stats` fields (bytes, totalBytes,
   speed, eta (null→None), elapsedTime, transfers, totalTransfers, errors,
   lastError (redacted), transferring[]).
6. **Capabilities:** `fs_info` → `operations/fsinfo` Features (Copy, Move,
   DirMove, Purge, CaseInsensitive, CanHaveEmptyDirectories), Hashes,
   Precision. `uses_trash`: derive conservatively from backend type
   (drive → Some(true) unless config says otherwise is unknown → keep
   Some(true) only for drive/onedrive?/box? — verify per backend docs; local,
   s3, sftp, webdav → Some(false); else None) — document the table.
7. **`RemoteService`** (`remotes.rs`): `list()` merges `list_remotes()` with
   `db::remote_rows` (status, last success), records backend types via
   `db::set_remote_backend_type` (config identity = effective config path),
   `has_cache` via `SELECT EXISTS(... directories WHERE last_success_at NOT
   NULL)`; if rclone is unavailable, return stored rows with status
   `Offline` so cached remotes remain browsable. Emits `RemotesUpdated`.
   `capabilities()` memoised per instance.
8. Tests: unit tests for parsing (version strings, list/stat/stats/job JSON
   fixtures copied from the docs), error mapping, redaction of credentials,
   root-purge refusal, stale-instance rejection. Integration test (in
   `rclone/` unit tests or `#[ignore]`-free if rclone exists, skipped with a
   message otherwise): start the real daemon with a temp empty config plus
   `--config` pointing to a temp file that defines a `local` remote named
   `atlas_test` (type = local), list a temp dir, mkdir, copyfile via job,
   poll job_status, group_stats, shutdown — and assert the process is gone.

## Task 3: SQLite metadata cache, cache-first listing, search, bookmarks (W3)

**Owns:** `crates/atlas-core/src/cache/**`, new migrations, helpers in `db.rs`.

1. **Repository** (`cache/store.rs` or similar): read snapshot for
   `(remote, path)` (directories row + entries ordered dirs-first then name);
   commit snapshot atomically in one transaction: upsert directories row
   (`last_success_at`, `last_attempt_at`, `generation = generation+1`,
   `entry_count`, `refresh_status='ok'`, `error_summary=NULL`,
   `invalidated=0`), delete entries with that parent that are not in the new
   set, upsert the new entries (batch insert, chunked to stay under SQLite's
   variable limit), all stamped with the new generation. Also drop cached
   snapshots of child directories that no longer exist in the new listing
   (their subtree). Record failure: update `last_attempt_at`,
   `refresh_status='failed'`, `error_summary` (redacted) WITHOUT touching
   entries or `last_success_at`. Empty directory = snapshot with 0 entries
   and `last_success_at` set (distinct from not indexed).
2. **`DirectoryService`** (`directory.rs`), per the contract docs:
   - cache-first `get_directory`: snapshot exists → return immediately with
     state Fresh/Stale (per `prefs.get().cache_ttl`: `After{s}` stale when
     older than s; `Always` → always revalidate; `Manual` → only on
     force/invalidated), `RefreshFailed` if last attempt failed, and if a
     revalidation is scheduled return state `Refreshing`. `invalidated=1`
     always triggers revalidation. No snapshot → fetch (deduplicated),
     commit, return Fresh; on failure return the error.
   - **Dedup:** one in-flight refresh per `(remote,path)`; concurrent
     callers (other tabs) await the same result (e.g. `tokio::sync::watch`
     or shared future map).
   - **Bounded concurrency:** background refreshes through a semaphore
     (e.g. 4). Foreground (no snapshot) requests bypass the queue priority.
   - **Stale-response protection:** each directory has a mutation epoch
     (in memory, `HashMap<(remote,path), u64>`); a refresh captures the epoch
     before calling rclone and commits only if unchanged — otherwise it
     discards its result and re-fetches once. Commits are also guarded by
     generation (never overwrite a newer committed generation with an older
     fetch started earlier).
   - **Backoff:** transient errors (`AppError::is_retryable`) retry with
     exponential backoff + jitter (e.g. 0.5 s, 1 s, 2 s; max 3 attempts);
     honour `RateLimited.retry_after_ms`. Non-retryable errors fail fast.
   - Events: after a commit emit `DirectoryListing`; on state changes
     (refreshing started, failed) emit `DirectoryStatus`. When the remote is
     unreachable (`RemoteUnavailable`, `Timeout`, `RcTerminated`) report
     state `OfflineCached` (with snapshot) instead of `RefreshFailed`.
   - Record remote access outcome with `db::record_remote_access`.
   - `CacheInvalidator::apply_mutation`: bump epochs of affected dirs, set
     `invalidated=1` on affected parents, delete snapshots/entries of removed
     or moved subtrees (old path; and any cached data at the new path), then
     schedule refreshes for affected parent directories that have snapshots.
     Mapping: Created → parent; Deleted → parent + drop subtree if dir;
     Moved → both parents + drop old subtree + invalidate new subtree;
     DirectoryChanged → the dir + invalidate its subtree.
   - `stats()`: counts, per-remote stats, DB size via `PRAGMA page_count *
     page_size`. `clear(scope)`: metadata only (directories + entries rows);
     never bookmarks/prefs/transfers; `All` requires `confirmed`.
3. **`SearchService`** (`search.rs`): `search_cached` over `entries` with
   scope (all / remote / directory prefix — use `path = ? OR path LIKE ?
   ESCAPE '\'` with proper escaping of `%`, `_`, `\`), name substring match
   (case-insensitive), kind, extensions, size and date filters, limit clamp
   1..=1000, return `indexed_at` from the parent directory row. Add FTS5 in a
   new migration (`0002_fts.sql`, trigram tokenizer, external-content table
   with triggers) **only if** the bundled SQLite supports it (it does with
   sqlx's bundled libsqlite3; verify with a test) — keep a LIKE fallback path
   used when the query is shorter than 3 chars or FTS is unavailable.
   Live search: `start_live_search` BFS over directories via
   `RcloneApi::list_dir` with a semaphore (2), cancellable via a token map,
   emits `LiveSearchEvent::Results` batches, `Progress`, `Finished`;
   honours rate limiting with backoff; never commits snapshots from it.
4. **`BookmarkStore`** (`bookmarks.rs`): CRUD + reorder (transactional
   rewrite of positions), `add` of an existing location returns it.
5. Tests (in-memory DB + `FakeRclone`): snapshot commit/read, empty dir vs
   not indexed, TTL states (all `CacheTtl` modes), failed refresh preserves
   snapshot, dedup (N concurrent `get_directory` → 1 `list_dir` call),
   stale response protection (mutation during an in-flight refresh with
   `list_delay_ms`), generation guard, invalidation mapping incl. subtree
   drop, clear scopes keep bookmarks, cached search filters/escaping/scopes,
   FTS vs fallback agree, live search cancel, bookmarks reorder.

## Task 4: Transfer engine, file operations, temp files (W4)

**Owns:** `crates/atlas-core/src/transfers/**`.

1. **`TransferManager`**: in-memory queue + persisted rows in `transfers`
   (state, bytes, request JSON sufficient for retry). `enqueue` validates
   endpoints (`Local.path` absolute; remote paths validated; kind consistent
   with endpoints: upload = local→remote, download = remote→local,
   copy/move = remote→remote incl. cross-remote) and creates one job per
   source with destination = `destination/<source name>`; applies the
   conflict policy: `Error` → fail item with `Conflict` if dest exists
   (`stat`); `Skip` → mark Completed with no transfer (or a distinct
   "skipped" error-free completion; document); `Replace` → proceed; `KeepBoth`
   → choose `name (1).ext`, `name (2).ext`… not existing (document the race).
   Local destination existence uses `std::fs`.
2. Scheduler: at most `prefs.transfer_concurrency` jobs Starting/Running
   (re-read each scheduling pass). For each job: group = `atlas-<job uuid>`,
   `start_job` (file vs dir chosen via source stat / local metadata), store
   `RcJobHandle`. Poller: one task, interval 1 s only while jobs are active
   (no polling when idle): `job_status` + `group_stats(group)` per active job
   → update bytes/total/speed/eta/elapsed/current file (first
   `transferring[]` name)/files done/total; `average_speed` = bytes /
   elapsed when elapsed ≥ 1 s. Never fabricate: unknown stays `None`.
   On finish: success → Completed, `delete_group_stats`, apply cache
   `Mutation` via invalidator (Upload/Copy → Created at destination; Move →
   Moved (remote→remote) or Deleted source + Created dest as appropriate;
   Download → none); failure → Failed with redacted error, `retryable` from
   the error class. `RcTerminated` / stale instance → Interrupted. Emit
   `TransferJob` events on every change (throttle progress events to the
   poll rate) and `TransferStats` samples (sum of per-job speeds by
   direction: upload, download, other) into a bounded ring buffer (120).
3. `cancel`: Queued → Cancelled; Running → Cancelling, `stop_job`, then
   Cancelled when job_status reports finished. `retry`: only terminal
   non-Completed jobs; creates a NEW job from the stored request (never
   auto-retry). `clear_finished` removes terminal jobs from memory (history
   rows stay). `history(limit)` from the table. `init()`: rows left in
   Queued/Starting/Running/Cancelling → Interrupted (never restarted).
   `shutdown()`: stop poller, mark active jobs Interrupted in DB.
4. **Open remote file**: `open_remote_file(location, confirm)`: refuse dirs;
   if extension is in a dangerous list (exe, msi, bat, cmd, com, scr, ps1,
   vbs, js, jse, wsf, hta, lnk, reg, jar, dll, cpl, msc, appx, msix, url,
   …) and `!confirm` → `NeedsConfirmation{reason}`. Warn if
   temp usage + size exceeds limit (`DiskFull`-class error suggesting
   cleanup). Allocate a unique dir `temp/<uuid>/` and a sanitised filename
   (strip path separators, reserved Windows names like CON/NUL/COM1, trailing
   dots/spaces, control chars; fall back to `file`). Enqueue a `TransferKind::Open`
   download job; on completion call `FileOpener::open_path` (dangerous files
   are opened only via the OS handler after confirmation; never executed by
   us). Opening never uploads changes back.
5. **`TempFiles`**: `usage()` walks the temp dir; `clear(None|Some(h))`
   removes files (and empty uuid dirs) older than h, skipping files that
   fail to delete (in use on Windows). Guard: only ever delete inside the
   configured temp dir (canonicalise, verify prefix; refuse if the dir is
   `/`, a drive root, or the user's home).
6. **`FileOps`**: `create_directory` (validate name, `Conflict` if `stat`
   finds it, `mkdir`, then Mutation::Created); `rename` (same parent,
   `Conflict` if target exists, file → `MoveFile` job, dir → `MoveDir` job;
   wait for completion by polling `job_status` with timeout and backoff; on
   success Mutation::Moved); `delete` (`confirmed` required; refuse roots;
   files → `delete_file`, dirs → `purge`; per-item report; partial failure
   applies Deleted mutations only for confirmed deletions; never retries).
7. Tests with `FakeRclone` (`hold_jobs` for in-flight states): state
   transitions, concurrency cap (3 jobs, cap 2 → one Queued), cancel paths,
   retry creates new job, interrupted on restart (`FakeRclone::restart`)
   and on `init` over stale DB rows, conflict policies incl. KeepBoth
   naming, stats mapping (no fabricated ETA), invalidation calls (use a
   recording invalidator), temp sanitisation/path traversal, dangerous
   extension confirmation, delete root refusal and partial failure.

## Task 5: File explorer, navigation, tabs, operations UI (W5)

**Owns:** see ownership table (explorer, navigation, tabs/selection stores,
`useDirectory`, `useShortcuts`).

Use `api`/`onEvent` from `@/lib/ipc` only; UI primitives from
`@/components/ui/*` (fixed shadcn-style APIs; W6 restyles them).

1. **`useDirectory(location)`** (TanStack Query): key `['dir', remote,
   path]`, calls `api.getDirectory`; subscribes once (app-level) to
   `directory:listing` / `directory:status` and patches query data via
   `queryClient.setQueryData` (status updates keep entries). No refetch on
   window focus. Never replace a listing with empty on error.
2. **ExplorerView**: Finder-like list with columns Name / Size / Kind /
   Date Modified; resizable columns (pointer drag, persisted in localStorage);
   sort by any column (folders first), local filter box (current directory
   only, no network). Virtualised with `@tanstack/react-virtual` (row
   height ~24 px), handles 50k entries. Lucide icons by kind/extension (no
   remote requests). Unknown size/date shows "—". Selection: click,
   Ctrl/Cmd-click toggle, Shift range, Ctrl+A, Escape clears, keyboard
   up/down/home/end/page, Enter opens. Double-click/Enter: directory →
   navigate; file → `api.openRemoteFile` with dangerous-type confirmation
   dialog. Preserve selection (by path) and scroll position across refreshed
   listings. States: loading skeleton (not indexed and fetching), error with
   Retry (no snapshot), empty directory ("This folder is empty"), no remote
   chosen. Publish selection to `stores/selection.ts`.
3. **Context menu** (row and background): Open, Open in New Tab (dirs),
   Download…, Copy, Cut (Move), Paste into here (internal clipboard in a
   store; copy/move between remotes via `enqueueTransfer` kind copy/move),
   Rename (F2), New Folder, Delete (confirmation `AlertDialog` naming items,
   showing whether trash is used per `RemoteCapabilities.usesTrash`:
   true → "moved to the provider's trash", false → "permanently deleted",
   null → "may be permanently deleted"), Copy Path (`remote:path` via
   `navigator.clipboard`), Add to Favourites (`api.addBookmark`), Refresh.
4. **Transfers from the explorer:** Upload files / Upload folder (toolbar
   buttons + menu) via `@tauri-apps/plugin-dialog` `open({multiple,
   directory})`; Download to folder via `open({directory:true})`;
   drag-and-drop of OS files onto the list via
   `getCurrentWebview().onDragDropEvent` (Tauri 2) with a drop highlight.
   Before enqueueing, call `api.checkConflicts`; if conflicts exist show a
   dialog with Skip / Replace / Keep Both / Cancel (applies to all), then
   `api.enqueueTransfer` with the policy. Default never overwrites.
5. **Navigation**: `stores/tabs.ts` full implementation keeping the
   exported contract: independent history per tab (back/forward/up), new,
   close, duplicate, Ctrl+Tab cycling, restore from `api.getSession()` on
   startup when prefs `restoreTabs` (restore uses cached data: just
   `getDirectory` for the active tab; inactive tabs load when activated),
   save via `api.saveSession` (debounced). `TabBar`, `NavigationControls`
   (back/forward/up/refresh buttons with tooltips), `Breadcrumbs`
   (clickable segments; Ctrl+L turns it into an editable `remote:path`
   field that navigates on Enter after validation), `DirectoryStatusBar`
   (item count, selection count/size, subtle cache state dot + "Updated 3
   min ago" / "Offline — cached" / "Refresh failed — showing cached").
6. **Shortcuts** (`useShortcuts`): Ctrl+T, Ctrl+W, Ctrl+Tab/Ctrl+Shift+Tab,
   Ctrl+L, Ctrl+A, F2, F5, Delete, Alt+Left/Right/Up, Backspace (up),
   Escape. Do not fire while typing in inputs (except Escape). Ctrl+F is
   W7's (search box) — just don't capture it.
7. Tests (Vitest + RTL, mock `@/lib/ipc` with `src/test/mockIpc.ts`):
   cached listing renders immediately; listing event updates rows and keeps
   selection; error with no snapshot shows Retry and never "empty"; empty
   dir message; selection (click/ctrl/shift/ctrl+A); sorting/filter;
   tab history back/forward/up; delete confirmation required before
   `deleteEntries(…, true)`; conflict dialog flow.

## Task 6: Design system, application shell, settings, setup (W6)

**Owns:** `src/app/**`, `src/components/**`, `src/index.css`, `src/styles/**`,
`src/stores/ui.ts`, `src/features/settings/**`, `src/features/setup/**`,
`src/hooks/usePreferences.ts`, `src/hooks/useSetupStatus.ts`, `index.html`, `public/**`.

1. **Visual language:** Finder + Liquid Glass, own identity. Compact
   density (13 px base, 24 px rows, 28 px controls), Inter/Segoe UI Variable
   system stack (no remote font loading — CSP forbids it; bundle Inter via
   `@fontsource-variable/inter` only if you ask the controller), neutral
   surfaces, restrained blue accent, subtle separators, refined selection
   (row selection uses `bg-selection` with rounded 6 px inset). Glass
   (`backdrop-blur` + translucent `bg-glass`, hairline `border-glass-border`,
   soft inner highlight) ONLY on sidebar, toolbar, menus, dialogs — never on
   the scrolling file list. Opaque fallback when
   `@supports not (backdrop-filter: blur(1px))` and a "Reduce transparency"
   appearance preference stored in localStorage. No big gradients, no neon,
   no oversized headings, no card grids. Restyle all `components/ui/*`
   primitives (keep their exported APIs), and add any shared ones needed:
   `EmptyState`, `ErrorState` (message + Retry, takes `ErrorDto`),
   `Spinner`, `Kbd`, `ScrollArea`-like container, `IconButton` with
   tooltip+aria-label, `StatusDot`.
2. **Theme:** light / dark / system from `Preferences.theme` (via
   `usePreferences`), applying `.dark` on `<html>`; follow
   `prefers-color-scheme` changes in system mode. Reduced motion respected.
3. **App + shell** (`App.tsx`, `AppShell.tsx`): providers
   (`QueryClientProvider` with sensible defaults: no refetchOnWindowFocus,
   retry false for commands; `TooltipProvider`). Layout: left glass
   sidebar (≈220 px, resizable/collapsible) containing `<RemotesSection/>`
   and `<BookmarksSection/>` (W7) and a Settings button; main column with
   `<TabBar/>` (W5), glass toolbar containing `<NavigationControls/>`,
   `<Breadcrumbs/>` (W5), spacer, `<SearchBox/>`, `<TransfersButton/>`
   (W7), info-panel toggle; content row: `<ExplorerView/>` (W5) or
   `<SearchPanel/>` (W7) when `searchOpen`, plus `<InfoPanel/>` (W7) when
   `infoPanelOpen`; bottom status bar with `<DirectoryStatusBar/>` (W5);
   `<TransferPanel/>` (W7) as a bottom drawer when `transfersOpen`. Import
   those components by their fixed paths; do not edit them.
4. **Setup flow** (`features/setup/SetupScreen.tsx`, `useSetupStatus`):
   query `api.getSetupStatus` + `setup:status` events. Phases:
   detecting/starting → compact progress; `rcloneMissing` → explanation,
   "Choose rclone executable…" (dialog open filtered to rclone/.exe) →
   `api.setRclonePath`, link to https://rclone.org/install/ (open via
   opener plugin is NOT allowed from JS; show the URL as selectable text
   with a copy button), Retry; `needsConfigPassword` → password field →
   `api.unlockConfig` (never stored client-side); `failed` → error +
   Retry + choose config file. `ready` → the shell.
5. **Settings** (`features/settings/SettingsView.tsx`, dialog or sheet,
   sections from `useUiStore.settingsSection`): General (restore tabs, show
   hidden), Appearance (theme, reduce transparency), Cache (embed
   `<CacheSettings/>` from W7 — W7 owns TTL controls and stats there),
   Transfers (concurrency 1–8, temp dir via dialog, temp limit, temp max
   age), rclone (executable path, config path, version/status, Retry).
   Saves through `usePreferences` (`api.setPreferences`), with validation
   errors shown inline.
6. **Accessibility:** visible focus rings, aria-labels on icon buttons,
   tooltips, keyboard-operable menus (radix), contrast ≥ 4.5:1 for text,
   `prefers-reduced-motion`.
7. Tests: theme application (system/light/dark), setup screen phases and
   actions call the right `api` methods, settings validation and save,
   shell renders the fixed slots.

## Task 7: Search, transfers UI, speed graphs, cache UI, info panel, bookmarks, remotes (W7)

**Owns:** `src/features/{remotes,bookmarks,search,transfers,info,cache}/**`,
`src/hooks/useRemotes.ts`, `src/hooks/useTransfers.ts`.

1. **RemotesSection** + `useRemotes` (query `api.listRemotes`, updated by
   `remotes:updated`): sidebar list with provider icon by `backendType`,
   subtle status dot (online/offline/error/unknown) with tooltip including
   last success and last error; click → `useTabsStore.openLocation(root)`;
   middle-click/menu "Open in New Tab"; "Add to Favourites".
2. **BookmarksSection**: `api.listBookmarks`; favourites (remote roots and
   folders) with custom names; rename (inline), remove, drag-reorder
   (pointer-based, keyboard alternative: Move Up/Down in context menu) →
   `api.reorderBookmarks`; open in current/new tab; show an unavailable
   state when the remote is not in the remote list (no crash).
3. **Search**: `SearchBox` in the toolbar (Ctrl+F focuses it; typing
   searches the CACHE only, debounced 150 ms, via `api.searchCache`; opens
   `SearchPanel` through `useUiStore.setSearchOpen`). `SearchPanel`: scope
   selector (current folder / current remote / all indexed remotes), filters
   (kind, extensions, size range, modified range), results list
   (virtualised) with path, size, date and "indexed X ago"; a persistent
   note "Searches previously opened folders only". Live search is a
   separate explicit button "Search remote…" that opens a confirmation
   explaining it may be slow and use provider API quota → `startLiveSearch`,
   streams `search:live` events with progress + Cancel; results marked
   "live". Never start live search while typing. Result actions: open
   containing folder (navigate + select), open file.
4. **Transfers**: `useTransfers` (`api.listTransfers` + `transfers:job`
   events + `transfers:stats` samples kept in a bounded 120-sample buffer,
   seeded by `api.getSpeedHistory`). `TransfersButton`: toolbar button with
   active count and a tiny circular progress when known. `TransferPanel`:
   Epic-Games-inspired header graph (Recharts area chart of recent
   upload/download throughput, current speed, active count) and job list:
   label, kind icon, source → destination, progress bar (only when total
   known; indeterminate otherwise), bytes/total, speed, average, elapsed,
   ETA (only if provided), current file, state, error details; actions
   Cancel (active), Retry (failed/interrupted/cancelled), Clear finished;
   History tab via `api.getTransferHistory`. No "paused" state. Never
   compute fake ETA.
5. **InfoPanel**: details of `useSelectedEntries()` (name, kind, size, date,
   MIME, full `remote:path`, provider ID; multi-selection summary with total
   known size) — plain text only, never HTML.
6. **CacheSettings** (embedded in W6's settings): cache expiry selector
   (1 m, 5 m, 15 m (default), 30 m, 1 h, custom minutes, always revalidate,
   manual only) bound to `Preferences.cacheTtl` via `api.getPreferences` /
   `api.setPreferences` (read-modify-write); stats from `api.getCacheStats`
   (directories, entries, DB size, per-remote table with last refresh);
   actions: clear current directory cache, clear per remote, clear all
   (confirmation dialog stating remote files are not affected; sends
   `confirmed:true`), refresh current directory; temp downloads usage
   (`api.getTempUsage`) + "Clear temporary downloads" (`clearTempFiles(null)`).
7. Tests: search debounce + cached-only (never calls live while typing),
   live search requires confirmation and cancel works; transfer list renders
   states, no ETA when null, retry/cancel call api; speed buffer bounded;
   cache clear-all requires confirmation; bookmarks reorder; remote status
   rendering.

## Task 8: Tests, mock RC server, security, Windows notes, docs, Claude infra (W8)

**Owns:** `crates/atlas-core/tests/**`, `redact.rs`, `testing.rs` (extend),
`tests/**`, `docs/**` (except PLAN.md), `README.md`, `CLAUDE.md`,
`AGENTS.md`, `.claude/**`, `.github/**`.

1. **Mock RC server** (`crates/atlas-core/tests/support/mock_rc.rs`): a
   minimal HTTP/1.1 server on `127.0.0.1:0` (tokio TcpListener, hand-rolled
   parsing; ask the controller before adding a dev-dependency) that checks
   Basic auth and serves realistic responses copied from the official docs
   for: `rc/noop`, `core/version`, `config/listremotes`, `config/get`,
   `operations/list`, `operations/stat`, `operations/fsinfo`,
   `operations/mkdir`, `operations/deletefile`, `operations/purge`,
   `operations/copyfile` (`_async` → `{"jobid":N}`), `job/status`,
   `job/stop`, `core/stats` (per `group`), `core/stats-delete`, error
   bodies (`{"error":"...","input":{...},"status":500,"path":"..."}`),
   rate-limit/404/403 variants, slow responses (timeouts), and abrupt
   connection close (process death). Scriptable per test.
2. Integration tests against W2's client once it exists — write them now
   against the documented constructor/API W2 exposes; until W2 lands they
   may target the `RcloneApi` contract through a thin adapter. Coordinate
   via the controller: the controller will tell you the client constructor
   name when available. Cover: remote discovery, listing, async job +
   progress, errors mapping, cancellation, daemon interruption (stale
   instance), partial failures, credential never in error text.
3. **Real-rclone local tests** (`tests/real_rclone.rs`): skip with a printed
   note when `rclone` is absent; use a temp dir and temp config file
   defining a `local` remote; exercise list/mkdir/copy/move/delete and a
   cache round-trip through the services. Never touch the user's config
   (`--config` always explicit; set `RCLONE_CONFIG` env to the temp file).
4. **Security review** of the contract and stubs now, then of merged code
   at the end (controller will re-dispatch): extend `redact.rs` tests
   (JSON, query strings, URL userinfo `http://user:pass@`, headers, nested
   escaped JSON, multi-line), add `redact` handling for URL userinfo. Write
   `docs/SECURITY.md` (threat model: local privileged app; RC loopback +
   auth; CSP; capabilities; IPC validation; temp files; no telemetry).
5. **Windows notes:** `docs/WINDOWS.md` — prerequisites (WebView2,
   VS Build Tools C++ workload, Rust MSVC toolchain, Node 22), rclone
   install options, what is verified here (Linux) vs needs local Windows
   verification (Job Object cleanup, CREATE_NO_WINDOW, path handling,
   installer).
6. **Docs:** `README.md` (features, install, dev commands, rclone config
   instructions, Windows prerequisites, known limitations), `docs/ARCHITECTURE.md`
   (from this plan + the brief's architecture), `docs/DECISIONS.md` (record
   decisions listed in `docs/PLAN.md` § Decisions plus yours),
   `docs/PROGRESS.md` (status table per feature; mark nothing complete
   that isn't verified), `CLAUDE.md` and `AGENTS.md` (concise: commands,
   layout, contracts, ownership, rules), `.claude/agents/*.md` (8 concise
   agent definitions aligned with W1–W8) and `.claude/skills/*/SKILL.md`
   (rust-tauri, rclone-rc, sqlite-cache, desktop-ui, testing-security —
   each ≤ 60 lines, practical). `.github/workflows/ci.yml`: windows-latest
   + ubuntu-latest jobs running fmt/clippy/test and npm lint/typecheck/
   test/build (no secrets, no deploy).
7. Frontend test utilities under `tests/` only if they don't belong to a
   feature (e.g. an end-to-end smoke of `src/lib/ipc.ts` contract shapes vs
   Rust serde output: generate JSON fixtures from Rust models in a Rust test
   and validate them with Zod schemas in a Vitest test, catching drift
   between `models.rs` and `src/types/ipc.ts`).

## Decisions

- D1: Core logic in a Tauri-free `atlas-core` crate (testable without WebKit;
  faster parallel builds). `src-tauri` is wiring only.
- D2: `RcloneApi` trait between services and rclone; `FakeRclone` for tests.
- D3: RC credentials via env vars (`RCLONE_RC_USER/PASS`), not argv.
- D4: Backend type from `config/get` keeping only `type` in memory.
- D5: Byte counts serialise as number ≤ 2^53−1, else string.
- D6: Directory delete uses `operations/purge` after explicit confirmation,
  with root refusal; no `sync` deletes otherwise.
- D7: Remotes referenced by name in bookmarks so clearing cache never removes them.
- D8: Stale RC job protection via `RcJobHandle.instance`.
- D9: Workers in separate worktrees with strict file ownership. Superseded execution
  policy (CLAUDE.md): one Sonnet worker at a time by default, at most two.
