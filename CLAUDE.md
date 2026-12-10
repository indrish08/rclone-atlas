# Rclone Atlas — guidance for Claude Code

Cache-first rclone file manager: Tauri 2 + Rust (`crates/atlas-core`) + React 19.
Read `docs/ARCHITECTURE.md` first, then `docs/PLAN.md` (Global Constraints, File Ownership).

## Commands

```bash
cargo fmt --all -- --check
CARGO_BUILD_JOBS=2 cargo clippy -p atlas-core --all-targets --features testing -- -D warnings
CARGO_BUILD_JOBS=2 cargo test  -p atlas-core --features testing   # `testing` feature is needed only by tests using atlas_core::testing (FakeRclone); current integration tests run without it
cargo test -p atlas-core --features testing --test real_rclone -- --ignored   # real rclone, temp dirs only
UPDATE_FIXTURES=1 cargo test -p atlas-core --test ipc_contract    # after an intentional models.rs change
npm run lint && npm run typecheck && npm run test && npm run build
cargo build -p rclone-atlas        # Tauri shell (needs WebKit dev libs); only when touching src-tauri
```

## Layout

* `crates/atlas-core/src`: `models.rs error.rs events.rs rclone/api.rs` (contracts), `rclone/`,
  `cache/`, `transfers/`, `db.rs`, `redact.rs`, `testing.rs` (`FakeRclone`).
* `crates/atlas-core/tests`: `support/mock_rc.rs` (mock RC server), `support/real_rcd.rs`,
  `rclone_rc_behaviour.rs`, `real_rclone.rs`, `ipc_contract.rs`.
* `src-tauri`: thin Tauri wiring. `src`: UI (`features/*`, `components/ui`, `stores`, `lib/ipc.ts`).
* `tests/contract`, `tests/fixtures`: Zod validation of Rust-generated JSON.

## Contracts (fixed; add, never change)

`models.rs`, `error.rs`, `events.rs`, `rclone/api.rs`, `migrations/0001_init.sql`,
`src/types/ipc.ts`, `src/lib/ipc.ts`. Rust models and `ipc.ts` change together (the
contract test fails otherwise). Changing one needs the controller.

## Rules

* No new dependencies without asking. No `Co-Authored-By`/AI trailers in commits; never push.
* Remote paths are `RemotePath` only: never OS-normalise, never build shell strings.
* Secrets (RC creds, config password, tokens): memory/env only; run all rclone/OS text through
  `redact::redact` before logging or returning; never forward rclone's error `input` echo.
* Cache is metadata only; "not indexed" != empty; failed refresh keeps the snapshot.
* Deletes need explicit confirmation, never a remote root, never auto-retried; default
  conflict policy never overwrites; never fabricate progress/ETA.
* Real rclone only with a temp dir, explicit temp `--config`, never the user's config/remotes.
* Facts about rclone RC behaviour: `docs/RCLONE_RC_NOTES.md` (verified vs 1.60.1).
* Mark anything not actually run (Windows, real providers) as unverified in docs.

## Ownership

W1 `src-tauri`, `prefs.rs` | W2 `rclone/**` | W3 `cache/**`, migrations, `db.rs` | W4 `transfers/**` |
W5 explorer/navigation | W6 shell/design/settings/setup | W7 remotes/bookmarks/search/transfers/info/cache UI |
W8 tests, docs, `redact.rs`, `.claude`, `.github` | controller: root configs, contracts, `lib.rs`.
Agent definitions: `.claude/agents/`. Skills: `.claude/skills/`.

## Execution policy (supersedes earlier parallelism instructions)

* Opus: architect, planner, lightweight orchestrator; never duplicates worker effort.
* Sonnet workers (`model: sonnet`) do inspection, implementation, debugging, integration, tests
  and docs. One active worker by default; at most two concurrently, only for genuinely
  independent tasks. No nested subagents. Never silently substitute Opus for a Sonnet worker:
  if Sonnet delegation is unavailable, report it and stop.
* Token efficiency over speed: give workers only the context they need, require concise
  summaries, skip redundant exploration and repeat reviews. Never trade away correctness,
  security, reliability, tests or quality.
* Targeted tests during work; full verification at milestones. After each milestone update
  `docs/PROGRESS.md`, record decisions in `docs/DECISIONS.md`, commit, and record actual results.
* Repo docs are the durable memory; compact context only when necessary.
