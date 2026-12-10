//! Persistent metadata cache (Worker 3): cache-first directory listing,
//! refresh orchestration, invalidation, cached + live search, bookmarks.

mod backoff;
mod bookmarks;
mod directory;
mod search;
mod store;

pub use bookmarks::BookmarkStore;
pub use directory::{DirectoryService, RefreshConfig};
pub use search::SearchService;
