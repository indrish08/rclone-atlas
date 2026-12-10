# Rclone Atlas — agent instructions

Tauri 2 + Rust + React rclone file manager. Core logic is in `crates/atlas-core` (no Tauri
dependency); `src-tauri` only wires it; `src` is the UI. Start with `docs/ARCHITECTURE.md`
and the Global Constraints in `docs/PLAN.md`.

## Commands

* Rust: `cargo fmt --all -- --check`; `cargo clippy -p atlas-core --all-targets --features testing -- -D warnings`;
  `cargo test -p atlas-core --features testing` (use `CARGO_BUILD_JOBS=2` on shared machines).
* Opt-in: `cargo test -p atlas-core --features testing --test real_rclone -- --ignored`.
* Contract fixtures: `UPDATE_FIXTURES=1 cargo test -p atlas-core --test ipc_contract`.
* Frontend: `npm run lint`, `npm run typecheck`, `npm run test`, `npm run build`.

## Where things are

* Contracts (fixed, additive changes only): `models.rs`, `error.rs`, `events.rs`,
  `rclone/api.rs`, `migrations/0001_init.sql`, `src/types/ipc.ts`, `src/lib/ipc.ts`.
* Test doubles: `testing.rs` (`FakeRclone`), `tests/support/mock_rc.rs` (scriptable RC server).
* rclone facts: `docs/RCLONE_RC_NOTES.md`. Security: `docs/SECURITY.md`. Windows: `docs/WINDOWS.md`.

## Rules

* Respect file ownership (table in `docs/PLAN.md`); ask before editing others' files,
  adding dependencies, or changing a contract.
* Never log, return, persist or put in argv: RC credentials, config passwords, OAuth tokens.
  Use `redact::redact` on all rclone/OS text; use env vars for child-process secrets.
* `RemotePath` for all remote paths; no OS path normalisation; no shell string building.
* Metadata-only cache; "not indexed" is not "empty"; a failed refresh must not clear a snapshot.
* Destructive operations: explicit confirmation, refuse remote roots, no auto-retry,
  no silent overwrite. Never show fabricated progress or ETA.
* Tests must be real: use `FakeRclone`, the mock RC server, or real rclone on temp dirs with an
  explicit temp config. Never touch the user's rclone config or remotes.
* Commits: plain messages, no AI attribution trailers, never push.
* Report unverified things (Windows, real providers) as unverified.
