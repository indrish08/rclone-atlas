---
name: testing-security
description: Testing strategy and security checklist for Rclone Atlas (FakeRclone, mock RC, real rclone on temp dirs, redaction, contract fixtures). Use when writing tests or reviewing for secrets/destructive-op safety.
---

# Testing and security

## Which double to use
* Service logic: `atlas_core::testing::FakeRclone` (feature `testing`): `hold_jobs`, `finish_job`,
  `fail_list`, `list_delay_ms`, `restart` (new instance).
* RC client behaviour (errors, timeouts, process death): `tests/support/mock_rc.rs` (scriptable HTTP server).
* True rclone semantics: `tests/support/real_rcd.rs` / `tests/real_rclone.rs`; temp dir, explicit temp
  `--config` + `RCLONE_CONFIG`, `alias` remote over the temp dir. Skip with a printed note if rclone is
  missing. Never the user's config or cloud remotes.
* Rust<->TS drift: `ipc_contract.rs` writes `tests/fixtures/models.json`; `tests/contract/models.test.ts`
  validates it. Regenerate with `UPDATE_FIXTURES=1` only after an intentional change to both sides.

## Write tests that fail for the right reason
* Assert behaviour (state after the call, requests sent, error kind), not just "no panic".
* Cover: errors mapping, cancellation, stale instance (`RcTerminated`), partial failure, unreachable remote.
* Commands: `cargo test -p atlas-core --features testing`; `npm run test`.

## Security checklist
* Secrets (RC user/pass, config password, tokens) never in logs, errors, IPC, DB, argv, temp files.
  Add new secrets with `redact::register_secret`; test that error text lacks them.
* All rclone/OS text goes through `redact::redact`; rclone's error `input` is never forwarded.
* Remote names/paths: `RemotePath` validation; no OS normalisation; no shell strings.
* Destructive ops: explicit confirm, refuse root, no auto-retry, no silent overwrite.
* Webview: strict CSP, minimal capabilities, no remote HTML.
* Details: `docs/SECURITY.md`; verified rclone facts: `docs/RCLONE_RC_NOTES.md`.
