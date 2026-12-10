# Rclone Atlas

A fast, cache-first desktop file manager for [rclone](https://rclone.org).
Browse any rclone remote like a local folder, with listings served instantly
from a local SQLite metadata cache and revalidated in the background.

Built with Tauri 2, Rust, React 19 and TypeScript. rclone does all provider
work; Atlas drives a managed `rclone rcd` over an authenticated loopback API.

> **Status:** under active development. See `docs/PROGRESS.md` for what is
> implemented and verified. Verified on Linux only; Windows is the primary
> target but still needs hands-on verification (`docs/WINDOWS.md`).

## Features (intended)

* Remote browser with tabs, breadcrumbs, bookmarks and keyboard navigation.
* Cache-first listings; "not indexed" is never shown as empty; stale or offline
  data stays visible with its state. Metadata only -- file contents are never cached.
* Search the cache instantly, or run a live recursive search.
* Upload, download, copy and move with a transfer queue, real progress/speed
  from rclone, cancel and explicit retry.
* Create, rename and delete (with confirmation; remote roots are protected).
* Open a remote file via a temporary download.
* No telemetry. Credentials never touch disk, logs or the UI.

## Requirements

* rclone 1.60 or newer, with remotes configured via `rclone config`.
  Atlas never edits or reads your rclone config contents.
* Development: Rust stable, Node.js 22, and the Tauri 2 prerequisites for your
  OS (Linux: WebKitGTK dev packages; Windows: see `docs/WINDOWS.md`).

## Setting up rclone

Install rclone (`winget install Rclone.Rclone`, `brew install rclone`, your distro
package, or from rclone.org), run `rclone config` to add remotes, and start Atlas.
If rclone is not on `PATH`, or you use a non-default or encrypted config, set
the executable and config path (and password) in Settings.

## Development

```bash
npm ci
npm run tauri dev          # app with hot reload

# Rust core (no WebKit needed)
cargo fmt --all -- --check
cargo clippy -p atlas-core --all-targets -- -D warnings
cargo test  -p atlas-core --features testing

# Frontend
npm run lint && npm run typecheck && npm run test && npm run build

# Opt-in tests that need the other services (after they exist)
cargo test -p atlas-core --features testing --test real_rclone -- --ignored
```

Test layout and tips: `CLAUDE.md`. Mock RC server and real-rclone behaviour
tests: `crates/atlas-core/tests/`. Regenerate Rust->TS contract fixtures with
`UPDATE_FIXTURES=1 cargo test -p atlas-core --test ipc_contract`.

## Documentation

`docs/ARCHITECTURE.md`, `docs/DECISIONS.md`, `docs/SECURITY.md`,
`docs/WINDOWS.md`, `docs/RCLONE_RC_NOTES.md`, `docs/PROGRESS.md`, `docs/PLAN.md`.

## Known limitations

* Not every provider feature is surfaced (no remote config editing, no mounts,
  no sync/bisync).
* Trash-vs-permanent delete semantics are only reported conservatively.
* The SQLite cache is not encrypted; it holds names, sizes and times only.
* Windows and real cloud providers are not yet verified (see `docs/PROGRESS.md`).
