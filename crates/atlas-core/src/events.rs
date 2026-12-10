//! Backend → frontend notifications and OS integrations, abstracted so core
//! services stay testable without Tauri. The Tauri layer implements these.

use std::path::Path;

use crate::error::AppResult;
use crate::models::*;

/// Event names are part of the IPC contract (see `src/lib/ipc.ts`).
#[derive(Debug, Clone, PartialEq)]
pub enum AppEvent {
    /// `directory:listing` — a new snapshot was committed (entries changed).
    DirectoryListing(DirectoryListing),
    /// `directory:status` — refresh state changed, entries unchanged.
    DirectoryStatus(DirectoryStatus),
    /// `remotes:updated` — remote list or status changed.
    RemotesUpdated(Vec<Remote>),
    /// `setup:status` — rclone discovery / RC daemon state changed.
    SetupStatus(SetupStatus),
    /// `transfers:job` — one job changed.
    TransferJob(TransferJob),
    /// `transfers:stats` — aggregate throughput sample (~1 Hz while active).
    TransferStats(ThroughputSample),
    /// `search:live` — live recursive search progress/results.
    LiveSearch(LiveSearchEvent),
}

impl AppEvent {
    pub fn name(&self) -> &'static str {
        match self {
            AppEvent::DirectoryListing(_) => "directory:listing",
            AppEvent::DirectoryStatus(_) => "directory:status",
            AppEvent::RemotesUpdated(_) => "remotes:updated",
            AppEvent::SetupStatus(_) => "setup:status",
            AppEvent::TransferJob(_) => "transfers:job",
            AppEvent::TransferStats(_) => "transfers:stats",
            AppEvent::LiveSearch(_) => "search:live",
        }
    }

    pub fn payload(&self) -> serde_json::Value {
        let v = match self {
            AppEvent::DirectoryListing(x) => serde_json::to_value(x),
            AppEvent::DirectoryStatus(x) => serde_json::to_value(x),
            AppEvent::RemotesUpdated(x) => serde_json::to_value(x),
            AppEvent::SetupStatus(x) => serde_json::to_value(x),
            AppEvent::TransferJob(x) => serde_json::to_value(x),
            AppEvent::TransferStats(x) => serde_json::to_value(x),
            AppEvent::LiveSearch(x) => serde_json::to_value(x),
        };
        v.unwrap_or(serde_json::Value::Null)
    }
}

pub trait EventSink: Send + Sync + 'static {
    fn emit(&self, event: AppEvent);
}

/// Discards events. Useful in tests and before the UI is attached.
pub struct NullEventSink;
impl EventSink for NullEventSink {
    fn emit(&self, _event: AppEvent) {}
}

/// Collects events in memory (tests).
#[derive(Default)]
pub struct RecordingEventSink(pub std::sync::Mutex<Vec<AppEvent>>);
impl EventSink for RecordingEventSink {
    fn emit(&self, event: AppEvent) {
        self.0.lock().unwrap().push(event);
    }
}
impl RecordingEventSink {
    pub fn take(&self) -> Vec<AppEvent> {
        std::mem::take(&mut *self.0.lock().unwrap())
    }
}

/// Opens a local file with the OS default application. Implementations must
/// never execute the file directly.
pub trait FileOpener: Send + Sync + 'static {
    fn open_path(&self, path: &Path) -> AppResult<()>;
}

/// A mutation rclone has *confirmed*. Drives cache invalidation.
/// Locations are full paths of the affected item (not its parent).
#[derive(Debug, Clone, PartialEq)]
pub enum Mutation {
    /// File or directory created at `location` (mkdir, upload, copy target).
    Created {
        location: RemotePath,
        is_dir: bool,
    },
    Deleted {
        location: RemotePath,
        is_dir: bool,
    },
    /// Rename or move. Both parents refresh; the old subtree is dropped and
    /// any cached data at the new path is invalidated.
    Moved {
        from: RemotePath,
        to: RemotePath,
        is_dir: bool,
    },
    /// Contents of a directory changed in an unspecified way (e.g. a partial
    /// multi-file operation). Invalidates the directory and its subtree.
    DirectoryChanged {
        location: RemotePath,
    },
}

#[async_trait::async_trait]
pub trait CacheInvalidator: Send + Sync + 'static {
    /// Mark affected snapshots for revalidation and schedule refreshes of
    /// affected directories that are cached. Must also ensure any refresh
    /// that was in flight when the mutation happened cannot commit its
    /// (pre-mutation) result. Errors are logged, not returned.
    async fn apply_mutation(&self, mutation: Mutation);
}

/// Invalidator that does nothing (tests).
pub struct NullInvalidator;
#[async_trait::async_trait]
impl CacheInvalidator for NullInvalidator {
    async fn apply_mutation(&self, _mutation: Mutation) {}
}
