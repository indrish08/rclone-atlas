# Decisions

Each entry: decision, reason. D1–D9 come from `docs/PLAN.md`; D10+ were made
while building tests/docs/security (W8).

- **D1 — Tauri-free core crate.** All logic lives in `atlas-core`; `src-tauri`
  is wiring only. Testable without WebKit, faster parallel builds.
- **D2 — `RcloneApi` trait + `FakeRclone`.** Services depend on the trait, so
  unit tests never need rclone.
- **D3 — RC credentials via env vars** (`RCLONE_RC_USER/PASS`), not argv, so
  they are not visible in process listings.
- **D4 — Backend type from `config/get`, keep only `type`.** `config/get`
  returns secrets; the rest is dropped immediately.
- **D5 — Byte counts** serialise as a JSON number up to 2^53−1, else a decimal
  string. Verified by `ipc_contract.rs`.
- **D6 — Directory delete = `operations/purge`** after explicit confirmation,
  with root refusal; no `sync` deletes. Verified necessary: purge of `""`
  wipes the whole fs root.
- **D7 — Bookmarks reference remotes by name** so clearing the cache never
  removes them.
- **D8 — Stale RC job protection via `RcJobHandle.instance`.** Verified: every
  RC call consumes a job id and a restarted daemon restarts numbering at 1, so a
  bare id is ambiguous.
- **D9 — Workers in separate worktrees** with strict file ownership. Execution policy
  (2026-12-10, CLAUDE.md): one Sonnet worker at a time by default, at most two.
- **D10 — Mock RC server is hand-rolled** (tokio `TcpListener`, `Connection:
  close`, no new dev-dependency). Shapes copied from real rclone 1.60.1 output,
  not only from the docs.
- **D11 — Real-rclone tests use an `alias` remote** over a temp dir, since a
  bare `local` remote resolves remote paths against the process CWD. Config is
  always an explicit temp file (`--config` + `RCLONE_CONFIG`).
- **D12 — Pending client tests are a `.txt` file** (`tests/pending/
  rc_client.rs.txt`) that Cargo ignores until W2's `RcClient` exists; enable by
  renaming at merge.
- **D13 — Redaction over-redacts.** Unquoted values end at space, `&`, `,`, `}`
  or newline (not `#`), so a secret containing `#` is never partially leaked.
  URL userinfo (`scheme://user:pass@host`) is replaced by `***@host`.
- **D14 — Rust→TS contract drift is caught by fixtures.** A Rust test writes
  `tests/fixtures/models.json`; Vitest validates it with strict Zod schemas
  typed against `src/types/ipc.ts`. Regenerate with `UPDATE_FIXTURES=1`.
- **D15 — Job `error`, not `core/stats.errors`, decides failure.** Verified: a
  failed async copy has `success:false` in `job/status` while the group's stats
  stay at 0 errors.
- **D16 — Docs record verification status.** Anything not run on this Linux
  machine (Windows, real providers) is marked unverified rather than claimed.
- **D17 — `freezePrototype: false`.** Freezing built-in prototypes made
  recharts/redux-toolkit throw at module load (blank window, found by the first
  real launch). Mitigations kept: strict CSP with no inline scripts, minimal
  capabilities (`core:default` + dialog open/ask/message), no remote content.
- **D18 — Orphan rcd handling.** Unix signals run the normal graceful shutdown;
  after a crash, the next launch reaps a stale rcd only when pid, `/proc` start
  time and `rcd --rc-addr 127.0.0.1:<port>` cmdline all match the recorded state
  (Linux). Windows relies on the Job Object; macOS has no reaper (limitation).
