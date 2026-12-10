# Windows notes

Development and automated verification so far happened on **Linux only**.
Everything in "Needs verification on Windows" is untested.

## Prerequisites

* Windows 10 1809+ / 11 (x64).
* **WebView2 runtime** (preinstalled on Windows 11; the installer config uses
  `downloadBootstrapper` for Windows 10).
* **Visual Studio 2022 Build Tools** with the *Desktop development with C++*
  workload (MSVC v143 + Windows 10/11 SDK).
* Rust stable with the **MSVC** toolchain: `rustup default stable-x86_64-pc-windows-msvc`.
* **Node.js 22** and npm.
* `rclone` (v1.60 or newer), see below. The app finds it on `PATH`, in the
  settings-provided path, or in common locations.

## Installing rclone

* `winget install Rclone.Rclone` (shim in `%LOCALAPPDATA%\Microsoft\WinGet\Links`)
* `scoop install rclone` (shim in `~\scoop\shims`)
* `choco install rclone`
* Manual: unzip from rclone.org, then set the path in Settings or add to `PATH`.

Configure remotes with `rclone config` (the app never edits the config). The
default config is `%APPDATA%\rclone\rclone.conf`; a custom path can be set in
Settings.

## Build

```powershell
npm ci
npm run tauri dev      # development
npm run tauri build    # NSIS + MSI installers in src-tauri/target/release/bundle
```

## Verified here (Linux)

Only these are verified so far (see `docs/PROGRESS.md`): raw RC behaviour
against a real rclone 1.60.1 (`rclone_rc_behaviour`), redaction, `RemotePath`
canonicalisation (purely `/`-based) and the mock RC server. The RC client,
cache and transfer services were not merged or run when this was written.

**CI note:** the `rclone_rc_behaviour` suite and everything else has never run
on Windows. Its first Windows CI failures may be test-environment issues
(rclone install via choco, temp paths with drive letters in `fs`, process
teardown) rather than product bugs.

## Needs verification on Windows

| Area | Risk / what to check |
|---|---|
| Orphan cleanup | Job Object `KILL_ON_JOB_CLOSE` kills `rclone.exe` when the app exits normally, is force-killed from Task Manager, or crashes. |
| Console flash | `CREATE_NO_WINDOW` on every spawned process (`rclone version`, `rclone rcd`, `rclone config file`) -- no black window. |
| Env-var credentials | `RCLONE_RC_USER/PASS` reach the child; Windows Defender/Firewall prompt for a loopback listener (should not appear for 127.0.0.1). |
| Local paths | `Endpoint::Local` uses OS-native paths (`C:\Users\me\file.txt`, UNC `\\server\share`, long paths). rclone `fs` strings for local files are built from parent dir + name; drive letters contain `:`, so `C:\dir` must not be confused with a remote `name:`. Remote paths are never normalised. |
| File names | Reserved names (`CON`, `NUL`), trailing dots/spaces, `:` in names, case-insensitive collisions on download targets and temp files. |
| Opening files | `tauri-plugin-opener` hands off to the shell; verify no direct execution and that the dangerous-extension confirmation covers `.exe .bat .cmd .ps1 .lnk .msi ...`. |
| Config password | Encrypted config flow (`RCLONE_CONFIG_PASS`, `RCLONE_ASK_PASSWORD=false`). |
| Installer | NSIS per-user install, MSI, WebView2 bootstrapper offline behaviour, uninstall leaves the rclone config untouched. |
| Rclone discovery | WinGet/Scoop shim detection, `rclone.exe` version parsing, `.exe` suffix handling. |
| Packaging | Code signing is not configured (SmartScreen warning expected). |
