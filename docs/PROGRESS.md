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
* 2026-12-10, README screenshots (Ubuntu 24.04, release build `npx tauri build --no-bundle`, Xvfb
  2880x1800 with `GDK_SCALE=2`, throwaway HOME, four `alias` remotes over temp dirs, rclone 1.60.1,
  `RCLONE_BWLIMIT=6M` inherited by rcd so transfers were observable): browsing, tabs, session
  restore, favourites, info panel, cached search (all indexed remotes), remote->remote copy,
  download, file and folder upload, speed graph, cache settings, light/dark theme all exercised
  through the real GUI. Screenshots in `docs/screenshots/`. Issues found (not fixed, see below).

## Open items

* `SetupPhase` has no `Stopped` variant (contract); shutdown leaves the last phase.
* Narrow window for a stale `Cancelling` event after a terminal state (avoiding emit-under-lock).
* Temp dir / temp limit preference changes apply on next launch.
* Supervisor auto-restart of rcd does not re-list remotes (manager-driven restarts do).
* Exists-check then copy is not atomic against a concurrent remote writer.
* Config password kept as plain `String` in memory for the app lifetime (not zeroed).
* macOS: no stale-daemon reaper; Windows: Job Object path, installer, paths — all **unverified**.
* CI workflow never run; real cloud providers never exercised.
* Explorer "Add to Favourites" (`useExplorerActions.ts` `addFavourite`) does not invalidate the
  bookmarks query: the sidebar shows the new favourite only after restart (sidebar remote path does).
* Item context menu "Paste into here" on a folder row pastes into the current folder, not the
  right-clicked folder (`paste` uses `location`).
* Empty-folder area has no app context menu; WebKit's default menu (incl. Reload) appears.
* Translucent popovers/dialogs (`backdrop-blur`) are unreadable without a compositor (Xvfb);
  "Reduce transparency" fixes it.
* Settings > rclone showed empty Status/Version and clipped values in a 1440x900 window (Xvfb).
* 2026-12-14 GUI (same Xvfb setup): delete confirmation, conflict dialog (Skip/Keep Both/Replace),
  live remote search (confirm dialog, "live" results) verified. SIGKILL of rcd: supervisor restarted
  it within ~1 s and the next refresh succeeded. With rclone missing at launch the app shows the
  "rclone was not found" setup screen; cached listings are not browsable until rclone is found
  (ARCHITECTURE's offline browsing applies only once the shell is past setup).
