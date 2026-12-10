# Security model

Status: design review of the contracts and stubs (W8, before the services are
merged). Items marked **TODO-verify** must be re-checked against the merged
code by the final security pass.

## Threat model

Rclone Atlas is a **local, privileged desktop application**: it can read and
modify every remote configured in the user's rclone config. It has no server
component, no accounts, and **no telemetry**. In scope:

1. Other local processes/users trying to reach the managed rclone RC daemon.
2. Hostile content from remotes (file names, listings, error text, HTML) reaching
   the UI or the OS.
3. Secret leakage (RC credentials, config password, OAuth tokens) via logs,
   errors, IPC, the DB, argv or temp files.
4. Accidental or injected destructive operations (root delete, overwrite).
5. A compromised/XSS'd webview calling backend commands.

Out of scope: an attacker who already runs code as the same user (they can read
the rclone config directly), physical access, malicious rclone binary
supplied by the user.

## RC daemon

* Bound to `127.0.0.1` only, random free port, never `0.0.0.0`; `--rc-no-auth`
  is never used. Verified against real rclone 1.60.1: with empty `RCLONE_RC_USER/PASS` rclone silently
  disables auth, so credentials are 32+ random bytes (base64), non-empty,
  generated per daemon start.
* Credentials are passed to the child by **environment variables**
  (`RCLONE_RC_USER/PASS`), never argv (visible to other users via `ps`/Task
  Manager). The config password uses `RCLONE_CONFIG_PASS`; `RCLONE_ASK_PASSWORD
  =false` stops prompts. Inherited `RCLONE_RC_*` variables are cleared.
* Residual risk: a same-user process can read the child's environment
  (`/proc/<pid>/environ`, or via debug APIs on Windows) and the loopback port.
  This is inside the "same user" boundary accepted above. Other users on the
  machine are stopped by Basic auth. Documented limitation, not a fix target.
* The HTTP client uses `.no_proxy()` and plain HTTP to loopback; no TLS.
* Only the child we spawned is ever signalled/killed. Windows: Job Object with
  KILL_ON_JOB_CLOSE so a crashed app does not leave an orphan (**unverified on
  Windows**, see WINDOWS.md).

## Secrets handling

* `redact::redact` scrubs registered runtime secrets plus `token`, `password`,
  `pass`, `secret`, `client_secret`, `access_token`, `refresh_token`,
  `Authorization` values, **URL userinfo** (`scheme://user:pass@host`), in JSON,
  escaped/nested JSON, query strings, headers and multi-line text. It
  over-redacts rather than leaks (an unquoted value runs to space, `&`, `,`,
  `}` or newline). Covered by unit tests in `redact.rs`.
* Every string from rclone/the OS is redacted before it is logged or put in an
  `AppError`/`ErrorDto`. rclone's error `input` echo is never forwarded.
* `config/get` returns secrets; only `type` is retained, the rest is dropped at
  once and never logged. The config file is never read by the app (only its
  path is reported).
* Secrets are never stored in SQLite, preferences, IPC payloads, events, or temp
  files. The config password is held in process memory as a plain `String` for
  the lifetime of the app, so the rclone daemon can be restarted; it is never
  persisted or logged (`RcloneSettings` has a redacting `Debug`). It is not
  zeroed on drop or exit (known limitation).
* Short registered secrets (under 4 characters) are redacted only as whole
  tokens (delimited by whitespace, quotes, `=`, `:` ...) so ordinary text is
  not mangled.
* Remaining check: `tracing` call sites **TODO-verify** (no `?settings`,
  `?request` of RC bodies).

## IPC and webview

* The webview only talks to typed Tauri commands; no shell, fs or http plugins.
  Capabilities (`src-tauri/capabilities/default.json`) are minimal:
  `core:default`, `dialog:allow-open|ask|message`.
* CSP: `default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline';
  connect-src ipc: http://ipc.localhost; object-src 'none'; base-uri 'none';
  frame-ancestors 'none'; form-action 'none'`, `freezePrototype: false` (true
  breaks recharts/redux-toolkit at startup: `Cannot assign to read only property
  'toString'` leaves a blank window). No
  remote origins are allowed, so the webview cannot reach the RC port.
* Commands re-validate everything: `RemotePath::validated()` (rejects `.`/`..`,
  control chars, bad remote names), `validate_component` for names. Remote paths
  are never run through OS path normalisation.
* Remote-provided strings are rendered as text only (React escaping); never
  `dangerouslySetInnerHTML`, never as URLs/HTML. **TODO-verify** in the final
  review by grep.
* Opening files: `FileOpener` hands a downloaded temp file to the OS default
  handler; the app never executes it. Potentially dangerous types require an
  explicit confirmation (`OpenFileResult::NeedsConfirmation`).

## Destructive operations

* Deletes require `confirmed=true`; remote roots are refused (`purge` checks
  before any RC call, verified necessary: `purge` of `remote:""` wipes the fs
  root). No auto-retry of destructive calls. Default conflict policy never
  overwrites.
* No `sync` with deletions is exposed; directory delete = `operations/purge`.

## Files on disk

* The effective temp root is always a dedicated `rclone-atlas-temp`
  subdirectory of the chosen (or default) temp folder. "Clear temporary files"
  and age cleanup only touch its direct children named by a UUID (the per-open
  directories); other entries, and anything else in the chosen folder, are never
  deleted. Filesystem roots and the home directory (or its ancestors) are
  refused as the chosen folder.
* Local download destinations run the remote-derived file name through the same
  `sanitize_file_name` as temp opens.
* Temp downloads have a size limit and age cleanup; names are sanitised/unique per job (**TODO-verify** in W4 code:
  no path traversal from remote names, `..`, drive-letter or ADS names on
  Windows).
* SQLite stores metadata only (names, sizes, times, ids). A remote listing can
  contain sensitive file names: the DB is user-private app data, not encrypted;
  "clear cache" removes it. Documented.

## Supply chain / CI

* `Cargo.lock` and `package-lock.json` are committed; CI uses `--locked`/`npm ci`.
  CI has no secrets and no deploy steps.
