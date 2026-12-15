# Progress

Nothing is marked "verified" unless a command was run and passed. State below
is as of integration commit after `ba014b9` (2026-12-10).

Legend: **contract** = signatures only (stubs return not-implemented);
**done** = implemented and tested on Linux; **unverified** = not run anywhere.

| Area | Owner | Status |
|---|---|---|
| Workspace, contracts (models/events/errors/api/migration) | controller | contract in place |
| Tauri shell, prefs, IPC commands, lifecycle | W1 | merged; builds; 8 shell tests pass; all 37 ipc.ts commands registered; GUI **never launched** |
| rclone discovery / daemon / RC client / RemoteService | W2 | merged after review fixes; Windows job handle **unverified** |
| SQLite cache, DirectoryService, search, bookmarks | W3 | merged after review fixes |
| Transfers, FileOps, temp files | W4 | merged after review fixes |
| Explorer, navigation, tabs | W5 | merged, reviewed |
| Design system, shell, settings, setup | W6 | merged, reviewed |
| Search/transfers/cache/info/bookmarks/remotes UI | W7 | merged, reviewed |
| Mock RC server (`tests/support/mock_rc.rs`) | W8 | done, 10 self-tests pass |
| Real `rclone rcd` behaviour tests | W8 | done, 11 tests pass (rclone 1.60.1, Linux) |
| RcClient integration tests vs mock | W8 | enabled, 19 pass |
| Real-rclone service tests (`real_rclone.rs`) | W8 | 4 pass (rclone 1.60.1, Linux), run by default |
| Redaction (URL userinfo etc.) + tests | W8 | done, 9 tests pass |
| Rust<->TS contract fixtures | W8 | done; found real casing bug (see below) |
| Docs, Claude infra, CI workflow | W8 | written; CI **never run** |
| Windows (Job Object, CREATE_NO_WINDOW, paths, installer) | - | **unverified** |
| Real cloud providers (rate limits, auth errors, trash semantics) | - | **unverified** |

## Known issues

* Fixed (483c63f): tagged-enum struct-variant fields now serialise camelCase;
  the contract test runs with no known drift (ba014b9).
* Frontend verified on Linux after the W8 merge: tsc, eslint, vitest (163 tests), vite build.

## Verification log

* 2026-12-10, integration branch after merging W1–W4 (Linux): `prettier --check .`,
  `cargo fmt --check`, workspace clippy `-D warnings`, `cargo test --workspace` (atlas-core 148
  unit + 46 integration incl. 4 real-rclone; shell 8), eslint, `tsc -b`, vitest 163/163,
  `vite build` — all pass. CI workflow never run. Desktop GUI never launched.
* 2026-12-10, Linux GUI smoke (Xvfb 1280x800, temp HOME/XDG/RCLONE_CONFIG with a temp alias remote):
  the window was blank because `freezePrototype: true` made recharts/redux-toolkit throw
  `Cannot assign to read only property 'toString'` at startup (reproduced in Chromium with frozen
  prototypes); set to `false`. After the fix the shell renders and lists the remote
  (`docs/screenshots/linux-xvfb.png`). Headless runs used `WEBKIT_DISABLE_COMPOSITING_MODE=1
  WEBKIT_DISABLE_DMABUF_RENDERER=1` (libEGL DRI3 warnings are harmless). Only the empty state was
  exercised; Windows/macOS and real providers unverified.

* 2026-12-10, after final review fixes (066814a), Linux: prettier, cargo fmt, workspace
  clippy `-D warnings`, `cargo test --workspace` (atlas-core 159 unit + integration suites incl.
  real rclone 4 and stale-daemon 2; shell 9), eslint, `tsc -b`, vitest 164/164, `vite build` — all pass.
* First real launch (Xvfb, temp HOME/config): rcd on 127.0.0.1 with env-only credentials, DB
  created, UI renders (`docs/screenshots/linux-xvfb.png`, empty state only), SIGTERM shuts down
  app and rcd, SIGKILLed app's rcd reaped on next launch. Browsing/transfers through the real
  GUI were **not** exercised (covered by service tests and RTL tests only).

## Open items

* Temp dir change: an old-root open still running when the dir changes is not swept later
  (its uuid dir stays until removed by hand); idle old uuid dirs are removed at the change.
* Exists-check then copy is not atomic against a concurrent remote writer.
* Config password kept as plain `String` in memory for the app lifetime (not zeroed).
* macOS: no stale-daemon reaper; Windows: Job Object path, installer, paths — all **unverified**.
* CI workflow never run; real cloud providers never exercised.
* 2026-12-15, Linux, after the four open-item fixes (supervisor re-list, live temp prefs, ordered
  transfer job events, `SetupPhase::Stopped`): `cargo fmt --check`, workspace clippy `-D warnings`,
  `cargo test --workspace --features atlas-core/testing` (atlas-core 164 unit + integration suites; every
  result line ok), eslint, `tsc -b`, vitest 166/166, `prettier --check .`, `vite build` — all pass.
  Fixtures regenerated with `UPDATE_FIXTURES=1` (no diff: samples use `failed`). Windows/macOS unverified.
