---
name: rust-tauri
description: Rust and Tauri 2 conventions for Rclone Atlas (atlas-core crate vs src-tauri shell, commands, errors, async). Use when editing Rust code or Tauri wiring.
---

# Rust + Tauri conventions

## Structure
* All logic in `crates/atlas-core` (no `tauri` dependency). `src-tauri` is wiring: `AppState`, one thin
  command per entry in `src/lib/ipc.ts`, `TauriEventSink` (`AppEvent::name()/payload()`), `TauriOpener`.
* Services take `Arc<dyn RcloneApi>`, `Arc<dyn EventSink>`, a `SqlitePool`; never concrete managers,
  so they run over `FakeRclone` in tests.

## Errors
* Return `AppResult<T>`. `AppError` serialises as `ErrorDto {kind, message, retryable}`.
* Wrap rclone/OS text with `redact::redact` first. Never `format!("{e:?}")` a request body.
* Do not add variants or change signatures in `error.rs`/`models.rs`; ask the controller.

## Async
* Tokio only. No blocking calls on the runtime (use `spawn_blocking` for filesystem walks).
* Spawn child processes with `kill_on_drop(true)`, `stdin(null)`, secrets via `.env()`, never `.arg()`.
  Windows: `CREATE_NO_WINDOW` and a Job Object (unverified on Windows).
* Dedup concurrent work with a keyed in-flight map; check a generation/epoch before committing results.
* Never hold a `std::sync::Mutex` guard across `.await`.

## Commands
* Validate every IPC input (`RemotePath::validated()`, `validate_component`). Destructive commands take
  `confirmed: bool` and fail with `InvalidInput` when false.
* Shutdown on `RunEvent::ExitRequested/Exit`: transfers then rclone, bounded (about 3 s).

## Tauri security
* CSP stays strict; capabilities minimal (`core:default`, dialog open/ask/message). No shell/fs/http plugins.
* `tracing` only; never log settings structs that hold secrets (use their redacting `Debug`).

## Checks
`cargo fmt --all -- --check`, `cargo clippy -p atlas-core --all-targets --features testing -- -D warnings`,
`cargo test -p atlas-core --features testing`; `cargo build -p rclone-atlas` only for shell changes.
Use `CARGO_BUILD_JOBS=2` on shared machines.
