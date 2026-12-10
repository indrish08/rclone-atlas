<div align="center">

# Rclone Atlas

**Every rclone remote, one calm desktop file manager.**

Rclone Atlas is a native desktop app for browsing and moving files across all your
[rclone](https://rclone.org) remotes. It remembers what it has already seen, so folders
open straight away, and it uses rclone itself for all the work behind the scenes.

<p>
  <img alt="Linux: verified" src="https://img.shields.io/badge/Linux-verified-2ea44f">
  <img alt="Windows and macOS: unverified" src="https://img.shields.io/badge/Windows%20%7C%20macOS-unverified-lightgrey">
  <img alt="rclone 1.60 or newer" src="https://img.shields.io/badge/rclone-%E2%89%A5%201.60-3f79ad">
  <img alt="Built with Tauri 2" src="https://img.shields.io/badge/Tauri-2-24c8db">
  <img alt="Status: pre-release" src="https://img.shields.io/badge/status-pre--release-orange">
</p>

<p>
  <a href="#the-problem">The problem</a> ·
  <a href="#the-rclone-atlas-approach">Approach</a> ·
  <a href="#key-features">Features</a> ·
  <a href="#screenshots">Screenshots</a> ·
  <a href="#how-it-works">How it works</a> ·
  <a href="#installation">Installation</a> ·
  <a href="#getting-started">Getting started</a> ·
  <a href="#building-from-source">Building</a> ·
  <a href="#security-and-privacy">Security</a> ·
  <a href="#project-status-and-known-limitations">Status</a> ·
  <a href="#roadmap">Roadmap</a> ·
  <a href="#contributing">Contributing</a>
</p>

</div>

<br>

<p align="center">
  <img src="docs/screenshots/explorer-light.png" width="100%"
       alt="Rclone Atlas main window: a sidebar of four rclone remotes and two favourites, three tabs, the studio-archive remote listing folders and files with sizes, kinds and dates, and a details panel for the selected video file">
</p>
<p align="center"><sub>The explorer. This listing came from the local cache ("Updated 13 min ago") while rclone checked for changes in the background.</sub></p>

<br>

## The problem

rclone is one of the best tools there is for cloud storage. It speaks to dozens of
providers, it is scriptable, and it is very reliable. But it is a command-line tool, and
everyday file management is not what it was built around.

Day to day, that shows up in a few small ways:

- **Many remotes, many terminals.** Work, personal, backup and archive remotes each need
  their own `rclone lsf remote:path` and you have to remember the exact paths.
- **The same listing, again and again.** Every time you step into a folder, rclone asks the
  provider for it again. On a slow or rate-limited backend you wait every time, even for
  folders you looked at a minute ago.
- **Transfers you can't see.** Long copies run in a terminal tab. Following progress,
  cancelling one job or retrying a failed one means juggling flags and output.
- **Easy to get dangerous commands wrong.** A mistyped destination in `sync` or `purge`
  is not a mistake you want to make on a remote that matters.

Rclone Atlas doesn't replace rclone. It puts a desktop file manager on top of it.

## The Rclone Atlas approach

<table>
<tr>
<td width="50%" valign="top">

**A native desktop app.** Tauri 2 with a Rust core and a React interface: tabs,
breadcrumbs, keyboard shortcuts, context menus, light and dark themes.

**Cache-first browsing.** When you open a folder you've seen before, Atlas shows the
saved listing at once and refreshes it in the background. The status bar always tells you
how old the listing is.

**A persistent SQLite metadata cache.** Names, sizes, times and IDs survive restarts, so
the folders you last had open come straight back and are searchable offline.

**Background refresh.** Expired listings are checked again without blocking you. If the
refresh fails, the old listing stays on screen and is marked as such.

</td>
<td width="50%" valign="top">

**All remotes in one workspace.** Every remote in your rclone config appears in the
sidebar. Open them side by side in tabs and copy between them.

**A managed rclone daemon.** Atlas starts its own `rclone rcd` on `127.0.0.1` with
random per-session credentials and talks to it over rclone's remote-control API. You don't
start or configure anything.

**Built-in transfers.** Uploads, downloads, copies and moves go into a queue with live
speed, progress, cancel, retry and history. Every number comes from rclone; Atlas never
invents progress or ETAs.

</td>
</tr>
</table>

> [!NOTE]
> **Metadata cache, not a file cache.** Atlas only caches *information about* your files:
> names, sizes, modification times and IDs. File contents are never stored in the cache.
> When you open a remote file, Atlas downloads it to a temporary folder with a size limit
> and an age-based cleanup. It is not an offline copy or a sync client.

## Key features

<table>
<tr>
<td width="50%" valign="top">

### Browse like it's local
- Tabs, back/forward/up and clickable breadcrumbs, plus a typed
  `remote:path` address bar (<kbd>Ctrl</kbd>+<kbd>L</kbd>)
- Sortable columns, a quick "Filter this folder" box, multi-select
- A details panel with size, type, modification time and full remote path
- Favourites for remotes and folders, and tabs restored at launch
- Optionally show hidden files

</td>
<td width="50%" valign="top">

### Fast, honest caching
- Saved listings open immediately and refresh in the background
- Cache expiry from 1 minute to 1 hour, a custom value, *always
  revalidate* or *manual refresh only*
- A folder that hasn't been indexed is never shown as empty
- Cache size per remote, and clearing per folder, per remote or all

</td>
</tr>
<tr>
<td valign="top">

### Search that doesn't wait
- Searching the cache is instant: current folder, current remote or every indexed remote
- Filter by files or folders, extensions, size and modification date
- **Search remote…** runs a live recursive search through rclone, which you can cancel
- Every result shows how long ago it was indexed

</td>
<td valign="top">

### Transfers you can trust
- Upload files or folders, by picker or drag and drop; download to any local folder
- Copy or cut and paste between remotes
- A queue with a limit on simultaneous transfers, cancel, explicit retry and history
- A live download/upload speed graph from rclone's own statistics
- Conflicts ask you what to do; by default nothing is overwritten

</td>
</tr>
<tr>
<td valign="top">

### Careful with destructive actions
- Delete always asks for confirmation; deleting a remote's root is refused
- Destructive actions are never retried automatically
- Opening a file uses a temporary download; risky file types ask first

</td>
<td valign="top">

### Fits around your rclone setup
- Finds rclone on `PATH` or common install locations, or uses a path you set
- Uses your default config or a custom one, including encrypted configs
  (the password is asked for at startup and kept in memory only)
- Light, dark or system theme, and a *Reduce transparency* option

</td>
</tr>
</table>

## Screenshots

All screenshots are of the real app running on Linux, using throwaway local remotes and
sample data. They were taken at 1440 × 900 on a 2× display, with *Reduce transparency*
turned on (the test display had no compositor to draw translucent menus).

<table>
<tr>
<td width="50%">
<img src="docs/screenshots/explorer-dark.png"
     alt="Rclone Atlas in dark theme showing the studio-archive remote with a video file selected and its details panel open">
<p align="center"><sub><b>Dark theme.</b> The same explorer in dark mode.</sub></p>
</td>
<td width="50%">
<img src="docs/screenshots/remotes-and-tabs.png"
     alt="Dark theme with three tabs open; the active tab shows backups:database, opened from a favourite, listing five Postgres backup archives">
<p align="center"><sub><b>Remotes and tabs.</b> Each tab can show a different remote; favourites jump straight to deep folders.</sub></p>
</td>
</tr>
<tr>
<td>
<img src="docs/screenshots/transfer-queue.png"
     alt="The transfer panel with two active transfers at 6.6 megabytes per second, a speed graph with blue download and green upload areas, and a running download of Studio Showreel 2025.mp4">
<p align="center"><sub><b>Transfers.</b> A real download and a folder upload running together. The graph splits download (blue) and upload (green).</sub></p>
</td>
<td>
<img src="docs/screenshots/search-results.png"
     alt="The search panel searching all indexed remotes for 2025, showing twelve results across studio-archive, backups and shared-inbox, each with size, date and how long ago it was indexed">
<p align="center"><sub><b>Search.</b> Instant results across all indexed remotes, each showing its index age.</sub></p>
</td>
</tr>
<tr>
<td>
<img src="docs/screenshots/file-context-menu.png"
     alt="A right-click menu on a video file with Open, Download, Copy, Cut (Move), Paste into here, Rename, Delete and Copy Path">
<p align="center"><sub><b>Context menu.</b> Open, download, copy or move, rename, delete and copy path.</sub></p>
</td>
<td>
<img src="docs/screenshots/settings-cache.png"
     alt="The Cache section of Settings with cache expiry set to 15 minutes, a per-remote table of cached folders and entries, and buttons to refresh or clear the cache and temporary downloads">
<p align="center"><sub><b>Cache settings.</b> Choose how fresh listings must be and see exactly what is cached.</sub></p>
</td>
</tr>
</table>

## How it works

Rclone Atlas has three layers. The **interface** you see is a web UI inside a native
window. It asks the **Rust core** for everything over a small, typed set of commands. The
core keeps a **local database** of what each remote contains and drives a **private rclone
process**, which does all the talking to your storage providers.

```mermaid
flowchart LR
    subgraph App["Rclone Atlas (one desktop app)"]
        UI["React 19 + TypeScript UI<br/>explorer · search · transfers · settings"]
        IPC{{"Tauri IPC<br/>typed commands + events"}}
        Core["Rust core (atlas-core)<br/>DirectoryService · SearchService<br/>TransferManager · FileOps"]
        DB[("SQLite<br/>metadata cache,<br/>transfer history, prefs")]
    end
    RCD["rclone rcd<br/>127.0.0.1, random port,<br/>per-session Basic auth"]
    Remotes[("Your remotes<br/>cloud · SFTP · local · …")]

    UI <--> IPC <--> Core
    Core <--> DB
    Core -- "RC API over loopback HTTP" --> RCD
    RCD <--> Remotes
```

### The cache-first browsing lifecycle

1. **Open a folder.** If the cache has a listing for it, it appears at once with its age
   in the status bar ("Updated 13 min ago").
2. **Check if it's fresh.** If the listing is older than your cache expiry (15 minutes
   by default), Atlas asks rclone for a fresh copy in the background. You can keep working.
3. **Swap in the new listing.** The new listing replaces the old one in the database and
   on screen. Folders are indexed lazily, only when you open them.
4. **Fail safely.** If the refresh fails, for example because you are offline or rclone has
   stopped, the old listing stays visible and is marked as offline or failed. It is never
   silently emptied.
5. **Stay consistent.** Creating, renaming, deleting or transferring files marks the
   affected folders as stale, so they are refreshed and an older in-flight refresh can't
   overwrite newer data.

Technical detail: [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) ·
rclone RC behaviour: [`docs/RCLONE_RC_NOTES.md`](docs/RCLONE_RC_NOTES.md) ·
design decisions: [`docs/DECISIONS.md`](docs/DECISIONS.md)

## Installation

> [!IMPORTANT]
> There are **no published releases or installers yet.** To run Rclone Atlas today, build
> it from source (see [Building from source](#building-from-source)).

| Platform | Status | What exists |
|---|---|---|
| **Linux** | Verified (Ubuntu 24.04, rclone 1.60.1) | Builds and runs. Browsing, transfers, search and settings were used in the real app. |
| **Windows** | **Unverified** | Primary target. NSIS and MSI bundling is configured but has never been built or run. See [`docs/WINDOWS.md`](docs/WINDOWS.md). |
| **macOS** | **Unverified** | Should build with Tauri's usual macOS toolchain; never built or run. No bundle target is configured. |

Whatever the platform, you need **rclone 1.60 or newer** with at least one remote set up
using `rclone config`.

## Getting started

**1. Install rclone and add a remote.**

```bash
# Linux: your distribution's package, or https://rclone.org/install/
sudo apt install rclone
```

```powershell
# Windows (unverified with Atlas)
winget install Rclone.Rclone
```

```bash
# macOS (unverified with Atlas)
brew install rclone
```

```bash
rclone config        # add one or more remotes
```

**2. Launch Rclone Atlas.** Atlas finds rclone, starts its own private rclone daemon and
lists your remotes in the sidebar. Nothing in your rclone config is changed.

**3. Point it at your config if needed.** By default Atlas uses rclone's default config
(`~/.config/rclone/rclone.conf` on Linux). For another location or a different rclone
binary, open **Settings → rclone** (<kbd>Ctrl</kbd>+<kbd>,</kbd>). If your config is
encrypted, Atlas asks for the password at startup.

**4. Browse.** Click a remote to open it in the current tab. Press <kbd>Ctrl</kbd>+<kbd>T</kbd>
for a new tab, double-click folders to go in, <kbd>Alt</kbd>+<kbd>↑</kbd> or
<kbd>Backspace</kbd> to go up. Right-click a folder and choose **Add to Favourites**
for one-click access.

**5. Make your first transfer.**
- *Download:* select files, right-click and choose **Download…**, then pick a local folder.
- *Upload:* use **Upload Files** / **Upload Folder** in the toolbar, or drag files onto the list.
- *Between remotes:* **Copy** or **Cut (Move)**, then go to the destination folder and paste.

Open the transfer panel with the <kbd>⇅</kbd> button to watch progress, cancel or retry.

**6. Control caching.** The status bar shows how old each listing is. Press <kbd>F5</kbd>
(or the refresh button) to re-check a folder now. Under **Settings → Cache** you can set
the expiry, see what is cached for each remote, and clear the cache or temporary downloads.

<details>
<summary><b>Keyboard shortcuts</b></summary>

| Action | Shortcut |
|---|---|
| New tab / close tab / next tab | <kbd>Ctrl</kbd>+<kbd>T</kbd> / <kbd>Ctrl</kbd>+<kbd>W</kbd> / <kbd>Ctrl</kbd>+<kbd>Tab</kbd> |
| Edit address | <kbd>Ctrl</kbd>+<kbd>L</kbd> |
| Back / forward / up | <kbd>Alt</kbd>+<kbd>←</kbd> / <kbd>Alt</kbd>+<kbd>→</kbd> / <kbd>Alt</kbd>+<kbd>↑</kbd> (or <kbd>Backspace</kbd>) |
| Select all / clear selection | <kbd>Ctrl</kbd>+<kbd>A</kbd> / <kbd>Esc</kbd> |
| Rename / delete / refresh | <kbd>F2</kbd> / <kbd>Del</kbd> / <kbd>F5</kbd> |
| Search cached files | <kbd>Ctrl</kbd>+<kbd>F</kbd> |
| Toggle sidebar / settings | <kbd>Ctrl</kbd>+<kbd>B</kbd> / <kbd>Ctrl</kbd>+<kbd>,</kbd> |

On macOS, <kbd>Cmd</kbd> takes the place of <kbd>Ctrl</kbd>.
</details>

## Building from source

**Prerequisites**

- Rust (stable) and Node.js 22 with npm
- rclone 1.60 or newer (needed at runtime and by some tests)
- Tauri 2 system dependencies:
  - **Linux (Debian/Ubuntu):**
    ```bash
    sudo apt install libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev libsoup-3.0-dev libjavascriptcoregtk-4.1-dev patchelf
    ```
  - **Windows:** WebView2, Visual Studio 2022 Build Tools (C++), and the MSVC Rust
    toolchain. See [`docs/WINDOWS.md`](docs/WINDOWS.md).

**Run in development** (hot reload):

```bash
npm ci
npm run tauri dev
```

**Build a release binary** on Linux (this is what was verified; the configured installer
targets are Windows-only, so skip bundling):

```bash
npx tauri build --no-bundle
./target/release/rclone-atlas
```

On Windows, `npm run tauri build` should produce NSIS and MSI installers (**unverified**).

**Checks** (the same ones CI runs):

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --features atlas-core/testing --locked -- -D warnings
cargo test -p atlas-core --features testing --locked
npm run lint && npm run typecheck && npm run test && npm run build
```

More commands, including opt-in real-rclone tests and the Rust ↔ TypeScript contract
fixtures, are in [`CLAUDE.md`](CLAUDE.md) and [`AGENTS.md`](AGENTS.md).

## Security and privacy

Rclone Atlas runs locally with the same access to your remotes as your rclone config. It
has no server, no accounts and **no telemetry**. Its threat model and its remaining risks
are written up in [`docs/SECURITY.md`](docs/SECURITY.md). It is a careful design, not a
guarantee.

- **Loopback only.** The rclone daemon listens on `127.0.0.1` on a random port and never
  on a network interface. rclone's `--rc-no-auth` is never used.
- **RC authentication.** Each daemon start gets new random credentials. They are passed
  to rclone through environment variables, never on the command line where other users
  could see them.
- **Credentials stay in memory.** RC credentials, your config password and provider
  tokens are never written to the database, preferences, logs, IPC messages or temp files.
  Everything rclone or the OS reports is scrubbed before it is logged or shown. Atlas never
  reads the contents of your rclone config.
- **What's on disk.** The SQLite database holds file *metadata* only (names, sizes, times,
  IDs), plus transfer history and preferences. It lives in your user's app-data folder and
  is **not encrypted**, and file names can be sensitive. *Clear all cache* deletes the
  cached metadata.
- **Temporary files.** Opening a remote file downloads it to a dedicated
  `rclone-atlas-temp` folder with a size limit and age-based cleanup. Cleanup only touches
  folders Atlas created there.
- **Locked-down webview.** A strict Content Security Policy, no remote origins, and only
  typed commands. The UI cannot reach the rclone port directly.

Known residual risks, such as same-user processes being able to read the daemon's
environment or the config password not being zeroed in memory, are listed in
[`docs/SECURITY.md`](docs/SECURITY.md).

## Project status and known limitations

Rclone Atlas is **pre-release software**. The core, user interface and Linux build are
complete and tested; Windows, macOS and real cloud providers have not been tried yet.

**Verified on Linux** (details in [`docs/PROGRESS.md`](docs/PROGRESS.md)):
- Rust: formatting, Clippy with warnings as errors, 159 unit tests and the integration
  suites, including real `rclone rcd` 1.60.1 behaviour tests against temporary folders
- Frontend: ESLint, TypeScript, 164 Vitest tests, production build
- The real app on Linux under Xvfb: startup and shutdown, daemon cleanup after a crash,
  browsing, tabs, favourites, search, downloads, uploads, copies between remotes and
  settings (the screenshots above)

**Not yet verified**
- Windows (process job object, paths, installers) and macOS (including clean-up of an
  orphaned rclone daemon after a crash, which is Linux-only)
- Real cloud providers: rate limits, auth errors, trash versus permanent delete
- The CI workflow has never run

**Known issues**
- **Add to Favourites** from the file list saves the favourite, but the sidebar doesn't
  show it until the app restarts. Adding a remote from the sidebar updates straight away.
- **Paste into here** on a folder row pastes into the *current* folder, not the folder you
  right-clicked. To paste into a folder, open it first.
- Right-clicking empty space in an empty folder shows the webview's default menu rather
  than the app menu.
- Translucent menus and dialogs can be hard to read when the desktop has no compositor
  (seen under Xvfb). Turn on **Settings → Appearance → Reduce transparency**.
- In one Linux test run, **Settings → rclone** showed an empty status and version and
  cut off long paths.
- If rclone is restarted automatically after a crash, the remotes list isn't reloaded.
  Changes to the temporary folder settings apply after a restart.

**Out of scope for now:** editing rclone remotes, mounts, and `sync`/`bisync`.

## Roadmap

There is no published roadmap. This is the outstanding work recorded in
[`docs/PROGRESS.md`](docs/PROGRESS.md) and this README, not a set of promises:

- Verify and fix Windows: Job Object daemon clean-up, path handling, NSIS/MSI installers
- Verify macOS and add orphaned-daemon clean-up there
- Test against real cloud providers and run the CI workflow
- Fix the known issues above
- Reload the remotes list after an automatic rclone restart
- A distinct "stopped" setup state after shutdown

## Contributing

Contributions are welcome. Before opening a change:

- Read [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) and the global constraints in
  [`docs/PLAN.md`](docs/PLAN.md).
- Contracts (`models.rs`, `error.rs`, `events.rs`, `rclone/api.rs`, the initial migration,
  `src/types/ipc.ts`, `src/lib/ipc.ts`) only grow: add, never change. Rust models and
  `ipc.ts` change together, and the contract test enforces it.
- Please discuss any new dependency first.
- Remote paths are always `RemotePath` and never OS-normalised. Secrets never reach logs,
  disk or argv. Deletes need confirmation and are never retried automatically.
- Run the [checks](#building-from-source) before submitting. Tests that use the real rclone
  must use temporary folders and a temporary `--config`, never your real remotes.
- If something was not actually tested (Windows, real providers), say so in the docs.

## License

Both crates declare the **MIT** license in their `Cargo.toml`
([`src-tauri`](src-tauri/Cargo.toml), [`crates/atlas-core`](crates/atlas-core/Cargo.toml)).
The repository doesn't have a top-level `LICENSE` file yet.

<br>

<p align="center"><sub>Rclone Atlas is an independent project and is not affiliated with rclone.
rclone does all the storage work.</sub></p>
