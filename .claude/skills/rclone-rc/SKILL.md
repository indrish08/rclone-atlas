---
name: rclone-rc
description: How Rclone Atlas talks to rclone's remote-control (RC) API, with behaviours verified against rclone 1.60.1. Use when touching rclone/, the mock RC server, or transfer polling.
---

# rclone RC essentials

Full verified notes: `docs/RCLONE_RC_NOTES.md`. Summary:

* Daemon: `rclone rcd --rc-addr 127.0.0.1:<port> --config <file>`; creds in env `RCLONE_RC_USER/PASS`.
  Empty creds disable auth: always non-empty random values, never `--rc-no-auth`. POST only; JSON bodies.
* Errors: `{error, input, path, status}`; `input` echoes the request (never forward it). Missing dir 404,
  unknown remote 500, missing param 400, unknown job 500 `job not found`. Classify on status + message.
* `operations/list {fs:"name:", remote:"path"}`: `Size -1` for dirs, `Path` relative to the listed dir.
  `operations/stat` gives `{"item":null}` when absent. `config/get` returns secrets: keep only `type`.
* `mkdir` is idempotent (check conflicts with `stat`). `purge` with `remote:""` wipes the fs root: refuse root.
* Jobs: `_async:true` -> `{jobid}`, `_group:"g"`. Every RC call consumes a job id and a restarted daemon
  restarts at 1, so pair ids with `RcJobHandle.instance`; stale instance -> `RcTerminated`.
* Truth for failure is `job/status` (`success`, `error`), not `core/stats.errors`. `job/stop` ends the job
  with `error:"context canceled"`; stopping a finished job is fine.
* Progress: `core/stats {group}`: `bytes,totalBytes,speed,eta(null),transferring[]`. Unknown group = zeros.
  Cleanup with `core/stats-delete`. Never invent ETA/total when rclone reports null/0.
* Local tests: use an `alias` remote over a temp dir (a bare `local` remote resolves against CWD).

## Test tools
* `crates/atlas-core/tests/support/mock_rc.rs`: `MockRc::start()`, `.add_remote`, `.set_listing`,
  `.on(method, Reply)`, `.on_next`, `.kill()`, `.requests_to(path)`; replies: `Json`, `RcError`, `Delay`,
  `Hang`, `Close`, `Raw`.
* `support/real_rcd.rs`: spawns a real rcd on a temp config (skips if rclone missing).
* Run: `cargo test -p atlas-core --features testing --test rclone_rc_behaviour`.
