# rclone RC behaviours the app relies on

Verified against a real `rclone v1.60.1-DEV` (go1.22.2, linux/amd64) by
`crates/atlas-core/tests/rclone_rc_behaviour.rs` (11 tests, raw HTTP via
reqwest, temp dirs, temp config; skipped with a note if rclone is absent) and
by manual `curl` sessions. Anything marked **unverified** is from the official
docs / memory only. Windows behaviour is **unverified** everywhere.

Run: `cargo test -p atlas-core --features testing --test rclone_rc_behaviour`

## Daemon and auth

* `rclone rcd --rc-addr 127.0.0.1:<port> --config <file>` with
  `RCLONE_RC_USER` / `RCLONE_RC_PASS` in the **environment** enforces Basic
  auth: no credentials or wrong ones -> `401` with text body `Unauthorized`.
* **Hazard (verified):** if both env vars are set but *empty*, rclone starts
  with **no authentication** (`rc/noop` answers 200 anonymously). The app must
  always set both to non-empty random values and never `--rc-no-auth`.
* Method endpoints answer **POST only**; `GET /rc/noop` is a `404`.
* Bodies are JSON (`Content-Type: application/json`). Successful responses are
  tab-indented JSON; do not depend on formatting.
* `rc/noop` echoes its input (used as readiness probe). `core/quit` answers
  `{}` and the process exits promptly (verified).
* Port 0 is not used; pick a free port yourself and retry on bind failure.
  Binding a port already in use makes rcd exit with
  `Failed to start remote control: start server failed: listen tcp ...: bind:
  address already in use` — and **another process on that port with the same
  credentials will happily answer your requests** (seen while testing). Always
  generate fresh random credentials per daemon.

## Error body and status mapping (verified)

```json
{"error":"error in ListJSON: directory not found","input":{"fs":"...","remote":"..."},"path":"operations/list","status":404}
```

* `input` echoes the **entire request** — never put it into messages/logs.
* Observed statuses: missing directory on list/purge `404`
  (`error in ListJSON: directory not found` / `directory not found`);
  unknown method `404` (`couldn't find method "x"`); missing parameter `400`
  (`Didn't find key "fs" in input`); unknown remote name `500`
  (`didn't find section in config file`); listing a *file* `500`
  (`... not a directory`); `job/status` / `job/stop` for an unknown job `500`
  (`job not found`). So status codes alone are not enough: classify on both
  status and message.
* Rate-limit/permission/auth classification comes from the provider message
  text (**unverified** here; no cloud remotes are used in tests).

## Listing and stat

* `operations/list` `{fs:"name:", remote:"path", opt:{recurse:false,...}}` ->
  `{"list":[{Path,Name,Size,MimeType,ModTime,IsDir}]}`. `Size` is `-1` for
  directories; `ModTime` is RFC 3339 with nanoseconds and `Z`; `Path` (and
  `Name`) are relative to the listed directory for a non-recursive list (verified:
  listing `docs` gives `Path:"a.txt"`), so the app composes its own canonical
  full path.
* `fs` is `name:` and `remote` the path inside it. Putting the path in `fs`
  (`name:dir`) also works. A bare `local` remote resolves relative paths
  against the process CWD (`atlas_test:` + `remote:"tmp/x"` is a 404), so
  tests use an **`alias`** remote pointing at a temp dir.
* `operations/stat` -> `{"item":{...}}` or `{"item":null}` with HTTP 200 when
  absent.
* `operations/fsinfo` -> `{Features:{Copy,Move,DirMove,Purge,
  CaseInsensitive,CanHaveEmptyDirectories,...}, Hashes:[...], Precision, Name,
  Root, String}`. For `local`: `Copy:false, Move:true, DirMove:true,
  Purge:true`, `Precision:1` (ns).
* `config/listremotes` -> `{"remotes":[...]}`; `config/get {name}` returns the
  **whole section including secrets** (e.g. `token`); unknown name -> `{}` with
  HTTP 200. Keep only `type`.

## Mutations

* `operations/mkdir` is idempotent (`{}` for an existing directory) — so a
  `Conflict` check must be done by the app with `stat` first.
* `operations/deletefile` / `operations/purge` -> `{}`; purge of a missing
  directory -> `404`. `purge` with `remote:""` **deletes the whole fs root**
  (verified on a temp dir) — the app must refuse root before calling.

## Async jobs, groups, stats

* `_async:true` returns `{"jobid":N}` immediately. `_group:"g"` tags the job.
* **Every RC call consumes a job ID** (`rc/noop`, `core/stats`, ... all do), so
  IDs jump and are only unique per daemon lifetime; a restarted daemon starts
  again at 1. Hence `RcJobHandle.instance` (decision D8).
* `job/status {jobid}` -> `{finished, success, error, duration, group, id,
  output, startTime, endTime}`. While running: `finished:false`,
  `endTime:"0001-01-01T00:00:00Z"`, `output:null`. Failure of
  `operations/copyfile` for a missing source: `success:false`,
  `error:"object not found"`; the group's `core/stats.errors` stays `0`, so
  the *job status* is authoritative for failure.
* `job/stop` on a running job -> `{}`; the job ends `finished:true,
  success:false, error:"context canceled"`; partial destination data is not
  left as a complete file. `job/stop` on an already finished job is `{}` (not
  an error). Unknown id -> `500 job not found`.
* `core/stats {group}` returns a fresh zeroed object for an unknown/never-used
  group (never an error). Fields: `bytes, totalBytes, speed, eta (null when
  unknown), elapsedTime, transfers, totalTransfers, errors, lastError?,
  transferring[]` where each item is `{name, bytes, size, speed, speedAvg,
  percentage, eta, group}`. `transferring` is absent when nothing is in flight.
  `eta` is `null` when unknown and may be `0` when finished.
* After a stop, `totalBytes` shrinks to `bytes` (do not treat it as the file
  size once cancelled).
* `core/stats-delete {group}` -> `{}` and the group's counters reset to zero.
* `sync/copy` with `_async` returns a jobid; `createEmptySrcDirs:true` keeps
  empty directories (verified).
* A synchronous `operations/copyfile` (no `_async`) blocks until done and
  returns `{}`.

## Not verified here

* Real provider errors (rate limits, auth), `--rc-job-expire-*` behaviour for
  long-finished jobs, encrypted-config prompts via `RCLONE_ASK_PASSWORD=false`,
  `rclone.exe` behaviour, Windows path/drive-letter handling in `fs`, the exact
  `rclone version` string format on all platforms.
