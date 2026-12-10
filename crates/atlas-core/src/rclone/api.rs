//! The typed rclone RC surface used by every other service.
//!
//! Implemented for real by [`super::RcloneManager`] (Worker 2) and by
//! [`crate::testing::FakeRclone`] for tests. Services hold an
//! `Arc<dyn RcloneApi>` so they survive RC daemon restarts.
//!
//! Endpoint mapping (verify against https://rclone.org/rc/):
//! * `list_remotes`      → `config/listremotes` + `config/get` (only `type` kept)
//! * `fs_info`           → `operations/fsinfo`
//! * `list_dir`          → `operations/list` (non-recursive, no hashes)
//! * `stat`              → `operations/stat`
//! * `mkdir`             → `operations/mkdir`
//! * `delete_file`       → `operations/deletefile`
//! * `purge`             → `operations/purge` (refuses the remote root)
//! * `start_job`         → `operations/copyfile|movefile`, `sync/copy|move`
//!                         with `_async=true` and `_group=<group>`
//! * `job_status`        → `job/status`
//! * `stop_job`          → `job/stop`
//! * `group_stats`       → `core/stats` with `group`
//! * `delete_group_stats`→ `core/stats-delete`

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::error::AppResult;
use crate::models::{Endpoint, FileEntry, RemoteCapabilities, RemotePath};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteSummary {
    pub name: String,
    pub backend_type: Option<String>,
}

/// A long-running operation started as an RC async job.
/// Source and destination are full paths (including the final name).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobOp {
    CopyFile {
        src: Endpoint,
        dst: Endpoint,
    },
    MoveFile {
        src: Endpoint,
        dst: Endpoint,
    },
    /// Copy directory contents into `dst` (created if missing). Merges into
    /// an existing `dst`; callers resolve conflicts first.
    CopyDir {
        src: Endpoint,
        dst: Endpoint,
    },
    /// Move directory contents into `dst`, deleting emptied source dirs.
    MoveDir {
        src: Endpoint,
        dst: Endpoint,
    },
}

/// Identifies an RC job *within one RC daemon instance*. `instance` changes
/// every time the daemon is (re)started, so a handle from a previous daemon
/// can never be confused with a new job that reuses the same numeric ID:
/// calls with a stale instance fail with `AppError::RcTerminated`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RcJobHandle {
    pub instance: u64,
    pub jobid: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RcJobStatus {
    pub finished: bool,
    pub success: bool,
    pub error: Option<String>,
    pub duration_secs: f64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct RcTransferring {
    pub name: String,
    pub bytes: u64,
    pub size: Option<u64>,
    pub speed: f64,
}

/// `core/stats` for one group. Values are rclone's; nothing is synthesised.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RcGroupStats {
    pub bytes: u64,
    /// `totalBytes` when rclone knows it (> 0 or check complete).
    pub total_bytes: Option<u64>,
    pub speed: f64,
    pub eta_secs: Option<f64>,
    pub elapsed_secs: f64,
    pub transfers: u64,
    pub total_transfers: Option<u64>,
    pub errors: u64,
    pub last_error: Option<String>,
    pub transferring: Vec<RcTransferring>,
}

#[async_trait]
pub trait RcloneApi: Send + Sync + 'static {
    async fn list_remotes(&self) -> AppResult<Vec<RemoteSummary>>;
    async fn fs_info(&self, remote: &str) -> AppResult<RemoteCapabilities>;
    async fn list_dir(&self, dir: &RemotePath) -> AppResult<Vec<FileEntry>>;
    /// `Ok(None)` when nothing exists at `location`.
    async fn stat(&self, location: &RemotePath) -> AppResult<Option<FileEntry>>;
    async fn mkdir(&self, location: &RemotePath) -> AppResult<()>;
    async fn delete_file(&self, location: &RemotePath) -> AppResult<()>;
    /// Delete a directory and its contents. Must refuse the remote root.
    async fn purge(&self, location: &RemotePath) -> AppResult<()>;
    async fn start_job(&self, op: JobOp, group: &str) -> AppResult<RcJobHandle>;
    async fn job_status(&self, job: RcJobHandle) -> AppResult<RcJobStatus>;
    async fn stop_job(&self, job: RcJobHandle) -> AppResult<()>;
    async fn group_stats(&self, group: &str) -> AppResult<RcGroupStats>;
    async fn delete_group_stats(&self, group: &str) -> AppResult<()>;
}
