//! Persistent metadata cache (Worker 3): cache-first directory listing,
//! refresh orchestration, invalidation, cached + live search, bookmarks.
//! CONTRACT STUB — keep public signatures; replace bodies.

mod bookmarks;
mod directory;
mod search;

pub use bookmarks::BookmarkStore;
pub use directory::DirectoryService;
pub use search::SearchService;
