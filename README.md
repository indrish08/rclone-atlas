<div align="center">

<h1>Rclone Atlas</h1>

<p><b>Every rclone remote in one fast desktop file manager.</b><br>
Folders open instantly from a local cache. rclone does the rest.</p>

<p>
  <img alt="Linux: verified" src="https://img.shields.io/badge/Linux-verified-2ea44f">
  <img alt="Windows and macOS: unverified" src="https://img.shields.io/badge/Windows%20%7C%20macOS-unverified-lightgrey">
  <img alt="rclone 1.60 or newer" src="https://img.shields.io/badge/rclone-%E2%89%A5%201.60-3f79ad">
  <img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-blue">
</p>

<p>
  <a href="#quick-start"><b>Quick start</b></a> &nbsp;·&nbsp;
  <a href="#features"><b>Features</b></a> &nbsp;·&nbsp;
  <a href="#how-it-works"><b>How it works</b></a> &nbsp;·&nbsp;
  <a href="#security"><b>Security</b></a> &nbsp;·&nbsp;
  <a href="#project-status"><b>Status</b></a> &nbsp;·&nbsp;
  <a href="docs/ARCHITECTURE.md"><b>Architecture</b></a>
</p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/explorer-dark.png">
  <img src="docs/screenshots/explorer-light.png" width="100%"
       alt="Rclone Atlas: a sidebar of rclone remotes and favourites, three tabs, a remote listing folders and files with sizes and dates, and a details panel for the selected video">
</picture>

</div>

> [!IMPORTANT]
> Rclone Atlas is **pre-release**. It is built and tested on Linux. Windows and macOS have
> never been run, and there are no installers yet, so for now you
> [build it from source](#quick-start).

<br>

[rclone](https://rclone.org) can reach almost any storage provider, but you drive it from a
terminal. Every `rclone lsf remote:path` goes back to the provider, transfers run in a
terminal tab, and one mistyped `purge` can do real damage. **Rclone Atlas puts a native
file manager on top of rclone without replacing it.** You get every remote side by side,
listings that open instantly from a local cache, and a transfer queue you can watch.

## Why Atlas

- **Cache-first.** Folders you have opened before appear immediately from a local SQLite
  cache, then refresh in the background. The status bar always shows how old the listing is.
- **Metadata only.** The cache stores names, sizes, times and IDs, never file contents.
  Opening a file downloads it to a temporary folder with a size limit.
- **Always honest.** A folder that hasn't been indexed is never shown as empty. If a
  refresh fails, the last listing stays on screen. Progress and speeds come only from rclone.
- **Nothing to set up.** Atlas starts its own private `rclone rcd` on `127.0.0.1` with
  random credentials. If that daemon dies, Atlas restarts it.
- **Careful by default.** Deletes ask first, deleting a remote's root is refused,
  destructive actions are never retried, and name conflicts never overwrite unless you say so.

## Features

<table>
<tr>
<td width="50%" valign="top">

**Explorer**
- Tabs, breadcrumbs and a typed `remote:path` address bar
- Sorting, a per-folder filter, multi-select and a details panel
- Favourites, and tabs restored at launch
- Keyboard first: <kbd>Ctrl</kbd>+<kbd>T</kbd>, <kbd>Ctrl</kbd>+<kbd>L</kbd>, <kbd>F2</kbd>, <kbd>F5</kbd>, <kbd>Alt</kbd>+<kbd>↑</kbd>

**Search**
- Instant search of the cache across one folder, one remote or all remotes
- Filters for file type, extensions, size and date
- A live recursive **remote search** through rclone, which you can cancel

</td>
<td width="50%" valign="top">

**Transfers**
- Upload files or folders, by picker or drag and drop, and download to any local folder
- Copy or move between remotes
- A queue with a concurrency limit, cancel, retry and history
- A live download/upload speed graph from rclone's own statistics

**Control**
- Cache expiry from 1 minute to 1 hour, *always revalidate* or *manual only*
- Cache size per remote, and clearing per folder, per remote or all
- Custom rclone binary or config, including encrypted configs
- Light, dark and system themes

</td>
</tr>
</table>

<table>
<tr>
<td width="50%"><img src="docs/screenshots/transfer-queue.png"
  alt="The transfer panel with two active transfers at 6.6 MB/s and a speed graph with blue download and green upload areas"></td>
<td width="50%"><img src="docs/screenshots/remote-search.png"
  alt="Remote search for 'hero' that scanned 23 folders and found eight images in a folder that had never been opened, each marked live"></td>
</tr>
<tr>
<td align="center"><sub>A real download and folder upload running together</sub></td>
<td align="center"><sub>A live remote search finding files in folders never opened</sub></td>
</tr>
</table>

## Quick start

**1. Install rclone (1.60 or newer) and add a remote.**

```bash
sudo apt install rclone      # or: brew install rclone · winget install Rclone.Rclone
rclone config
```

**2. Install the build prerequisites:** Rust (stable), Node.js 22 and the
[Tauri 2 system dependencies](https://v2.tauri.app/start/prerequisites/). On Debian or Ubuntu:

```bash
sudo apt install libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev \
  librsvg2-dev libsoup-3.0-dev libjavascriptcoregtk-4.1-dev patchelf
```

**3. Build and run.**

```bash
git clone https://github.com/indrish08/rclone-atlas.git && cd rclone-atlas
npm ci
npm run tauri dev                 # development, with hot reload
npx tauri build --no-bundle       # release binary: ./target/release/rclone-atlas
```

Atlas finds rclone and your default config (`~/.config/rclone/rclone.conf`) on its own
and lists your remotes in the sidebar. If rclone is somewhere else, it asks you to locate
it. To use a different binary or config, open **Settings → rclone** (<kbd>Ctrl</kbd>+<kbd>,</kbd>).

| Platform | Status |
|---|---|
| **Linux** | ✅ Verified on Ubuntu 24.04 with rclone 1.60.1 (builds, runs, and was used end to end) |
| **Windows** | ⚠️ Unverified. This is the primary target, and NSIS/MSI bundling is configured. See [`docs/WINDOWS.md`](docs/WINDOWS.md) |
| **macOS** | ⚠️ Unverified. It has never been built or run |

## How it works

```mermaid
flowchart LR
    UI["React + TypeScript UI"] <-->|"Tauri IPC<br/>typed commands + events"| Core["Rust core<br/>(atlas-core)"]
    Core <--> DB[("SQLite<br/>metadata cache")]
    Core -->|"RC API · 127.0.0.1<br/>per-session auth"| RCD["rclone rcd"]
    RCD <--> Remotes[("Your remotes<br/>cloud · SFTP · local")]
```

1. **Open a folder.** The cached listing appears immediately, along with its age.
2. **Revalidate.** If the listing is older than the cache expiry (15 minutes by default),
   rclone fetches a fresh one in the background.
3. **Commit or keep.** A successful refresh replaces the cached listing. A failed one leaves
   it on screen, marked as such.
4. **Invalidate.** After you change something (create, rename, delete or transfer), the
   affected folders are marked stale, so an older refresh can't overwrite newer data.

More detail: [Architecture](docs/ARCHITECTURE.md) · [rclone RC notes](docs/RCLONE_RC_NOTES.md) ·
[Decisions](docs/DECISIONS.md)

## Security

Atlas runs locally and has **no telemetry, no accounts and no server**. It has the same
access to your remotes as your rclone config does.

- The rclone daemon listens on **loopback only** and requires new random credentials each
  time it starts. They are passed through environment variables, never on the command line.
- Credentials, the config password and tokens are **kept in memory**. Everything rclone
  or the OS reports is redacted before it is logged or shown. Atlas never reads your config file.
- The SQLite cache holds **metadata only**, but it is not encrypted, and file names can be
  sensitive. *Clear all cache* removes it.
- Temporary downloads go to a dedicated folder with a size limit and age-based cleanup.
  The webview has a strict CSP and no remote origins.

This is careful design, not a guarantee. See [`docs/SECURITY.md`](docs/SECURITY.md) for the
threat model and residual risks.

## Project status

**Verified on Linux:** Rust checks and tests (159 unit tests plus integration suites,
including real `rclone rcd` tests), the frontend checks (164 Vitest tests) and the real
app used end to end. All screenshots are from that app, with throwaway local remotes and
*Reduce transparency* turned on. See [`docs/PROGRESS.md`](docs/PROGRESS.md).

**Not yet verified:** Windows, macOS, real cloud providers and the CI workflow.

<details>
<summary><b>Known issues</b></summary>

- **Add to Favourites** from the file list saves the favourite, but the sidebar only shows
  it after a restart.
- **Paste into here** on a folder row pastes into the folder you're in, not the one you
  right-clicked.
- Empty space in an empty folder shows the webview's default menu instead of the app's.
- Without a compositor, translucent menus can be hard to read. Use **Settings →
  Appearance → Reduce transparency**.
- If rclone can't be found at startup, Atlas shows a setup screen, and cached folders can't
  be browsed until rclone is available.
- After an automatic rclone restart, the remotes list isn't reloaded. Changes to the
  temporary folder settings apply after a restart.
- Out of scope for now: editing remotes, mounts, and `sync`/`bisync`.

</details>

**Next:** verify Windows (installers, daemon clean-up, paths) and macOS, test against real
providers, run CI, and fix the issues above. This is recorded open work, not a promise.

## Contributing

Contributions are welcome. Start with [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) and
the constraints in [`docs/PLAN.md`](docs/PLAN.md). In short:

- IPC contracts only grow (add, never change), and Rust and TypeScript change together.
- Discuss new dependencies first.
- Remote paths are always `RemotePath`, and secrets never reach logs, disk or argv.
- Tests that use the real rclone run only on temporary folders with a temporary `--config`.

Before you submit, run the checks that CI runs:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --features atlas-core/testing --locked -- -D warnings
cargo test -p atlas-core --features testing --locked
npm run lint && npm run typecheck && npm run test && npm run build
```

## License

MIT, as declared in [`src-tauri/Cargo.toml`](src-tauri/Cargo.toml) and
[`crates/atlas-core/Cargo.toml`](crates/atlas-core/Cargo.toml). A top-level `LICENSE`
file hasn't been added yet.

<sub>Rclone Atlas is an independent project and is not affiliated with rclone.</sub>
