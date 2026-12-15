//! Shared data types. Everything here crosses IPC (serde camelCase) and is
//! mirrored by hand in `src/types/ipc.ts`. Change both together.

use serde::{Deserialize, Serialize};

use crate::error::{AppError, AppResult, ErrorDto};

/// Unix epoch milliseconds.
pub type Timestamp = i64;

pub fn now_ms() -> Timestamp {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------
// Byte counts: u64 in Rust/SQLite (stored as i64), JSON number when it is a
// safe JS integer (<= 2^53-1), otherwise a decimal string. Never lossy.
// ---------------------------------------------------------------------------

pub const MAX_SAFE_JS_INTEGER: u64 = (1u64 << 53) - 1;

pub mod bytes_serde {
    use super::MAX_SAFE_JS_INTEGER;
    use serde::{de, Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(v: &u64, s: S) -> Result<S::Ok, S::Error> {
        if *v <= MAX_SAFE_JS_INTEGER {
            s.serialize_u64(*v)
        } else {
            s.serialize_str(&v.to_string())
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum N {
            Num(u64),
            Str(String),
        }
        match N::deserialize(d)? {
            N::Num(n) => Ok(n),
            N::Str(s) => s.parse().map_err(de::Error::custom),
        }
    }

    pub mod option {
        use serde::{Deserialize, Deserializer, Serializer};

        pub fn serialize<S: Serializer>(v: &Option<u64>, s: S) -> Result<S::Ok, S::Error> {
            match v {
                Some(n) => super::serialize(n, s),
                None => s.serialize_none(),
            }
        }

        pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u64>, D::Error> {
            #[derive(Deserialize)]
            struct W(#[serde(with = "super")] u64);
            Ok(Option::<W>::deserialize(d)?.map(|w| w.0))
        }
    }
}

// ---------------------------------------------------------------------------
// Remote paths
// ---------------------------------------------------------------------------

/// A location on a configured rclone remote.
///
/// * `remote` is the remote name without the trailing colon (e.g. `gdrive`).
/// * `path` is canonical: `/`-separated, no leading or trailing `/`, no empty,
///   `.` or `..` components; the root is `""`. Case and Unicode are preserved
///   exactly (no normalisation). Backslashes are ordinary characters here.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemotePath {
    pub remote: String,
    pub path: String,
}

impl RemotePath {
    /// Validate and canonicalise. Collapses repeated and edge slashes; rejects
    /// `.`/`..` components, NUL and other control characters.
    pub fn new(remote: impl Into<String>, path: impl AsRef<str>) -> AppResult<Self> {
        let remote = remote.into();
        validate_remote_name(&remote)?;
        let mut parts = Vec::new();
        for comp in path.as_ref().split('/') {
            if comp.is_empty() {
                continue;
            }
            validate_component(comp)?;
            parts.push(comp);
        }
        Ok(Self {
            remote,
            path: parts.join("/"),
        })
    }

    pub fn root(remote: impl Into<String>) -> AppResult<Self> {
        Self::new(remote, "")
    }

    /// Re-validate a value that arrived over IPC.
    pub fn validated(self) -> AppResult<Self> {
        let canon = Self::new(self.remote.clone(), &self.path)?;
        if canon.path != self.path {
            return Err(AppError::InvalidInput(format!(
                "path is not canonical: {:?}",
                self.path
            )));
        }
        Ok(canon)
    }

    pub fn is_root(&self) -> bool {
        self.path.is_empty()
    }

    /// The `fs` argument for rclone RC calls: `"name:"`.
    pub fn fs(&self) -> String {
        format!("{}:", self.remote)
    }

    /// Last path component, or `""` at the root.
    pub fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or("")
    }

    pub fn parent(&self) -> Option<RemotePath> {
        if self.is_root() {
            return None;
        }
        let parent = match self.path.rfind('/') {
            Some(i) => self.path[..i].to_string(),
            None => String::new(),
        };
        Some(RemotePath {
            remote: self.remote.clone(),
            path: parent,
        })
    }

    /// Append a single validated name component.
    pub fn join(&self, name: &str) -> AppResult<RemotePath> {
        validate_component(name)?;
        if name.contains('/') || name.is_empty() {
            return Err(AppError::InvalidInput(format!("invalid name: {name:?}")));
        }
        let path = if self.is_root() {
            name.to_string()
        } else {
            format!("{}/{}", self.path, name)
        };
        Ok(RemotePath {
            remote: self.remote.clone(),
            path,
        })
    }

    /// True if `self` is `other` or one of its ancestors (same remote).
    pub fn is_ancestor_or_self(&self, other: &RemotePath) -> bool {
        self.remote == other.remote
            && (self.path.is_empty()
                || other.path == self.path
                || other
                    .path
                    .strip_prefix(&self.path)
                    .is_some_and(|rest| rest.starts_with('/')))
    }

    /// Human-readable `remote:path` form (display only, never parsed).
    pub fn display(&self) -> String {
        format!("{}:{}", self.remote, self.path)
    }
}

pub fn validate_remote_name(name: &str) -> AppResult<()> {
    let bad = name.is_empty()
        || name.starts_with('-')
        || name.starts_with(' ')
        || name.ends_with(' ')
        || name
            .chars()
            .any(|c| c == ':' || c == '/' || c == '\\' || c.is_control());
    if bad {
        Err(AppError::InvalidInput(format!(
            "invalid remote name: {name:?}"
        )))
    } else {
        Ok(())
    }
}

/// Validate one path component (a file or directory name).
pub fn validate_component(comp: &str) -> AppResult<()> {
    if comp.is_empty() || comp == "." || comp == ".." || comp.chars().any(|c| c.is_control()) {
        Err(AppError::InvalidInput(format!(
            "invalid path component: {comp:?}"
        )))
    } else {
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Entries and listings
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileEntry {
    pub name: String,
    /// Full remote-relative canonical path.
    pub path: String,
    pub is_dir: bool,
    /// `None` when the backend does not report a size (rclone reports -1).
    #[serde(with = "bytes_serde::option", default)]
    pub size: Option<u64>,
    pub mod_time: Option<Timestamp>,
    pub mime_type: Option<String>,
    /// Provider object ID (e.g. Drive file ID) when rclone reports one.
    pub provider_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CacheState {
    /// Never successfully listed. Not the same as an empty directory.
    NotIndexed,
    Fresh,
    Stale,
    Refreshing,
    /// Cached listing shown while the remote is unreachable.
    OfflineCached,
    /// Last refresh failed; previous snapshot (if any) is still served.
    RefreshFailed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DirectoryListing {
    pub location: RemotePath,
    pub entries: Vec<FileEntry>,
    pub state: CacheState,
    pub last_refreshed_at: Option<Timestamp>,
    pub last_attempt_at: Option<Timestamp>,
    /// Monotonic per directory; increases on every committed snapshot.
    pub generation: i64,
    pub error: Option<ErrorDto>,
}

/// State-only update for a directory (no entries).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DirectoryStatus {
    pub location: RemotePath,
    pub state: CacheState,
    pub last_refreshed_at: Option<Timestamp>,
    pub generation: i64,
    pub error: Option<ErrorDto>,
}

// ---------------------------------------------------------------------------
// Remotes
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RemoteStatus {
    Unknown,
    Online,
    Offline,
    Error,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteCapabilities {
    /// Server-side copy within the remote.
    pub server_side_copy: bool,
    /// Server-side move of files.
    pub server_side_move: bool,
    /// Server-side move/rename of directories.
    pub server_side_dir_move: bool,
    pub purge: bool,
    pub case_insensitive: bool,
    pub can_have_empty_directories: bool,
    /// `Some(true)` when deletes go to the provider's trash by default,
    /// `Some(false)` when they are known to be permanent, `None` if unknown.
    pub uses_trash: Option<bool>,
    pub hashes: Vec<String>,
    /// Modification-time precision in nanoseconds, if reported.
    pub precision_ns: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Remote {
    pub name: String,
    pub backend_type: Option<String>,
    pub status: RemoteStatus,
    pub last_success_at: Option<Timestamp>,
    pub last_error: Option<ErrorDto>,
    /// True if at least one directory of this remote is cached.
    pub has_cache: bool,
    pub capabilities: Option<RemoteCapabilities>,
}

// ---------------------------------------------------------------------------
// Setup / rclone status
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RcloneInfo {
    pub executable: String,
    pub version: String,
    /// Whether this version meets our minimum (see rclone module docs).
    pub supported: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SetupPhase {
    Detecting,
    RcloneMissing,
    NeedsConfigPassword,
    Starting,
    Ready,
    Failed,
    /// The daemon was stopped cleanly (shutdown); nothing is running.
    Stopped,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupStatus {
    pub phase: SetupPhase,
    pub rclone: Option<RcloneInfo>,
    /// Effective rclone config file path, if known (never its contents).
    pub config_path: Option<String>,
    pub custom_executable: Option<String>,
    pub custom_config_path: Option<String>,
    pub error: Option<ErrorDto>,
}

// ---------------------------------------------------------------------------
// File operations and transfers
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "type"
)]
pub enum Endpoint {
    /// Absolute path on the local machine (OS-native form).
    Local {
        path: String,
    },
    Remote {
        location: RemotePath,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TransferKind {
    Upload,
    Download,
    Copy,
    Move,
    /// Download into the temp area, then open with the OS default app.
    Open,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TransferState {
    Queued,
    Starting,
    Running,
    Completed,
    Failed,
    Cancelling,
    Cancelled,
    Interrupted,
}

impl TransferState {
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            TransferState::Completed
                | TransferState::Failed
                | TransferState::Cancelled
                | TransferState::Interrupted
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConflictPolicy {
    /// Fail the item if the destination exists (default, never overwrites).
    Error,
    Skip,
    Replace,
    /// Write as "name (1).ext" etc. Not atomic: a racing writer can still win.
    KeepBoth,
}

/// Request to copy/move/upload/download one or more sources into a directory.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferRequest {
    pub kind: TransferKind,
    pub sources: Vec<Endpoint>,
    /// Destination directory.
    pub destination: Endpoint,
    pub conflict: ConflictPolicy,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConflictInfo {
    pub source: Endpoint,
    pub destination: Endpoint,
    pub destination_is_dir: bool,
    #[serde(with = "bytes_serde::option", default)]
    pub destination_size: Option<u64>,
    pub destination_mod_time: Option<Timestamp>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferJob {
    /// Application job ID (UUID). Never an rclone job ID.
    pub id: String,
    pub kind: TransferKind,
    pub source: Endpoint,
    pub destination: Endpoint,
    /// Short label for the UI, e.g. the file name.
    pub label: String,
    pub is_dir: bool,
    pub state: TransferState,
    #[serde(with = "bytes_serde")]
    pub bytes: u64,
    #[serde(with = "bytes_serde::option", default)]
    pub total_bytes: Option<u64>,
    /// Current speed in bytes/s as reported by rclone for this job's group.
    pub speed: Option<f64>,
    pub average_speed: Option<f64>,
    pub eta_secs: Option<f64>,
    pub elapsed_ms: Option<i64>,
    pub current_file: Option<String>,
    pub files_done: Option<u64>,
    pub files_total: Option<u64>,
    pub error: Option<ErrorDto>,
    pub created_at: Timestamp,
    pub started_at: Option<Timestamp>,
    pub completed_at: Option<Timestamp>,
    pub retryable: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThroughputSample {
    pub at: Timestamp,
    pub upload_bps: f64,
    pub download_bps: f64,
    /// Remote-to-remote copy/move throughput.
    pub other_bps: f64,
    pub active_jobs: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteReport {
    pub deleted: Vec<RemotePath>,
    pub failed: Vec<DeleteFailure>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteFailure {
    pub location: RemotePath,
    pub error: ErrorDto,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "status"
)]
pub enum OpenFileResult {
    /// Download job started; the file opens when it completes.
    Started { job_id: String },
    /// The file type is potentially dangerous; ask, then call again with
    /// `confirm_dangerous = true`.
    NeedsConfirmation { reason: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TempUsage {
    pub directory: String,
    #[serde(with = "bytes_serde")]
    pub bytes: u64,
    pub files: u64,
    #[serde(with = "bytes_serde")]
    pub limit_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferHistoryEntry {
    pub id: String,
    pub kind: TransferKind,
    pub source: String,
    pub destination: String,
    pub state: TransferState,
    #[serde(with = "bytes_serde")]
    pub bytes: u64,
    pub created_at: Timestamp,
    pub started_at: Option<Timestamp>,
    pub completed_at: Option<Timestamp>,
    pub error: Option<String>,
}

// ---------------------------------------------------------------------------
// Search
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "type"
)]
pub enum SearchScope {
    All,
    Remote {
        remote: String,
    },
    /// Directory and (cached) descendants.
    Directory {
        location: RemotePath,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EntryKindFilter {
    Any,
    Files,
    Directories,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CacheSearchQuery {
    pub text: String,
    pub scope: SearchScope,
    pub kind: EntryKindFilter,
    /// Lower-case extensions without dot, e.g. ["jpg","png"]. Empty = any.
    #[serde(default)]
    pub extensions: Vec<String>,
    #[serde(with = "bytes_serde::option", default)]
    pub min_size: Option<u64>,
    #[serde(with = "bytes_serde::option", default)]
    pub max_size: Option<u64>,
    pub modified_after: Option<Timestamp>,
    pub modified_before: Option<Timestamp>,
    /// Max results (server clamps to 1..=1000).
    pub limit: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResult {
    pub remote: String,
    pub entry: FileEntry,
    /// When the containing directory was last refreshed.
    pub indexed_at: Option<Timestamp>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "type"
)]
pub enum LiveSearchEvent {
    Results {
        search_id: String,
        results: Vec<SearchResult>,
    },
    Progress {
        search_id: String,
        directories_scanned: u64,
    },
    Finished {
        search_id: String,
        cancelled: bool,
        error: Option<ErrorDto>,
    },
}

// ---------------------------------------------------------------------------
// Cache management
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteCacheStats {
    pub remote: String,
    pub directories: u64,
    pub entries: u64,
    pub last_refreshed_at: Option<Timestamp>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CacheStats {
    pub directories: u64,
    pub entries: u64,
    #[serde(with = "bytes_serde")]
    pub database_bytes: u64,
    pub remotes: Vec<RemoteCacheStats>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "type"
)]
pub enum CacheClearScope {
    /// The directory snapshot and all cached descendants.
    Directory {
        location: RemotePath,
    },
    Remote {
        remote: String,
    },
    /// Requires `confirmed: true`.
    All {
        confirmed: bool,
    },
}

// ---------------------------------------------------------------------------
// Bookmarks
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bookmark {
    pub id: i64,
    /// A bookmark of a remote's root is a "favourite remote".
    pub location: RemotePath,
    pub name: String,
    pub position: i64,
    pub created_at: Timestamp,
}

// ---------------------------------------------------------------------------
// Preferences and session
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ThemePreference {
    System,
    Light,
    Dark,
}

/// When a cached listing needs background revalidation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "mode"
)]
pub enum CacheTtl {
    /// Revalidate when the snapshot is older than `seconds`.
    After { seconds: u64 },
    /// Revalidate every time the directory is opened.
    Always,
    /// Only when the user explicitly refreshes.
    Manual,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Preferences {
    pub theme: ThemePreference,
    pub cache_ttl: CacheTtl,
    /// Application-level concurrent transfer jobs (1..=8).
    pub transfer_concurrency: u32,
    /// Custom rclone executable; `None` = discover from PATH.
    pub rclone_path: Option<String>,
    /// Custom rclone config file; `None` = rclone default.
    pub rclone_config_path: Option<String>,
    /// Custom temp download dir; `None` = app cache dir.
    pub temp_dir: Option<String>,
    #[serde(with = "bytes_serde")]
    pub temp_limit_bytes: u64,
    /// Temp files older than this are removed at startup (0 = never).
    pub temp_max_age_hours: u32,
    pub restore_tabs: bool,
    pub show_hidden: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            theme: ThemePreference::System,
            cache_ttl: CacheTtl::After { seconds: 15 * 60 },
            transfer_concurrency: 2,
            rclone_path: None,
            rclone_config_path: None,
            temp_dir: None,
            temp_limit_bytes: 5 * 1024 * 1024 * 1024,
            temp_max_age_hours: 72,
            restore_tabs: true,
            show_hidden: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TabSession {
    pub id: String,
    pub location: RemotePath,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionState {
    pub tabs: Vec<TabSession>,
    pub active_tab_id: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonicalises_paths() {
        let p = RemotePath::new("gd", "/a//b/").unwrap();
        assert_eq!(p.path, "a/b");
        assert_eq!(p.fs(), "gd:");
        assert_eq!(p.name(), "b");
        assert_eq!(p.parent().unwrap().path, "a");
        assert_eq!(p.parent().unwrap().parent().unwrap().path, "");
        assert!(RemotePath::root("gd").unwrap().parent().is_none());
    }

    #[test]
    fn rejects_traversal_and_bad_remote_names() {
        assert!(RemotePath::new("gd", "a/../b").is_err());
        assert!(RemotePath::new("gd", "./a").is_err());
        assert!(RemotePath::new("g:d", "a").is_err());
        assert!(RemotePath::new("", "a").is_err());
        assert!(RemotePath::new("-x", "a").is_err());
        assert!(RemotePath::new("gd", "a\u{0}b").is_err());
    }

    #[test]
    fn preserves_case_and_unicode() {
        let p = RemotePath::new("gd", "Café/ÉTÉ\\x").unwrap();
        assert_eq!(p.path, "Café/ÉTÉ\\x");
    }

    #[test]
    fn ancestor_check_respects_component_boundaries() {
        let a = RemotePath::new("gd", "foo").unwrap();
        assert!(a.is_ancestor_or_self(&RemotePath::new("gd", "foo/bar").unwrap()));
        assert!(!a.is_ancestor_or_self(&RemotePath::new("gd", "foobar").unwrap()));
        assert!(!a.is_ancestor_or_self(&RemotePath::new("other", "foo").unwrap()));
        assert!(RemotePath::root("gd").unwrap().is_ancestor_or_self(&a));
    }

    #[test]
    fn large_sizes_serialize_as_strings() {
        let e = FileEntry {
            name: "x".into(),
            path: "x".into(),
            is_dir: false,
            size: Some(MAX_SAFE_JS_INTEGER + 1),
            mod_time: None,
            mime_type: None,
            provider_id: None,
        };
        let v = serde_json::to_value(&e).unwrap();
        assert_eq!(v["size"], serde_json::json!("9007199254740992"));
        let back: FileEntry = serde_json::from_value(v).unwrap();
        assert_eq!(back.size, Some(MAX_SAFE_JS_INTEGER + 1));
        let small = FileEntry { size: Some(5), ..e };
        assert_eq!(
            serde_json::to_value(&small).unwrap()["size"],
            serde_json::json!(5)
        );
    }

    #[test]
    fn tagged_enum_fields_are_camel_case() {
        let v = serde_json::to_value(OpenFileResult::Started { job_id: "j".into() }).unwrap();
        assert_eq!(v, serde_json::json!({"status": "started", "jobId": "j"}));
        let v = serde_json::to_value(LiveSearchEvent::Progress {
            search_id: "s".into(),
            directories_scanned: 2,
        })
        .unwrap();
        assert_eq!(
            v,
            serde_json::json!({"type": "progress", "searchId": "s", "directoriesScanned": 2})
        );
    }
}
