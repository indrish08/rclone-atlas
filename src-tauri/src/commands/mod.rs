//! IPC commands: one thin async function per entry of `api` in
//! `src/lib/ipc.ts`, same snake_case name. They validate inputs, delegate to
//! a service and return `Result<T, AppError>` (serialised as `ErrorDto`).

mod bookmarks;
mod cache;
mod directory;
mod ops;
mod prefs;
mod remotes;
mod search;
mod setup;
mod transfers;

use std::path::Path;
use std::sync::Arc;

use atlas_core::models::{validate_remote_name, Endpoint, RemotePath, SearchScope};
use atlas_core::{AppError, AppResult};
use tauri::State;

use crate::state::AppState;

pub(crate) type St<'a> = State<'a, Arc<AppState>>;

pub fn handler() -> impl Fn(tauri::ipc::Invoke) -> bool + Send + Sync + 'static {
    tauri::generate_handler![
        setup::get_setup_status,
        setup::retry_setup,
        setup::set_rclone_path,
        setup::set_rclone_config_path,
        setup::unlock_config,
        remotes::list_remotes,
        remotes::get_remote_capabilities,
        directory::get_directory,
        directory::refresh_directory,
        ops::create_directory,
        ops::rename_entry,
        ops::delete_entries,
        transfers::check_conflicts,
        transfers::enqueue_transfer,
        transfers::list_transfers,
        transfers::cancel_transfer,
        transfers::retry_transfer,
        transfers::clear_finished_transfers,
        transfers::get_transfer_history,
        transfers::get_speed_history,
        transfers::open_remote_file,
        transfers::get_temp_usage,
        transfers::clear_temp_files,
        search::search_cache,
        search::start_live_search,
        search::cancel_live_search,
        cache::get_cache_stats,
        cache::clear_cache,
        bookmarks::list_bookmarks,
        bookmarks::add_bookmark,
        bookmarks::rename_bookmark,
        bookmarks::remove_bookmark,
        bookmarks::reorder_bookmarks,
        prefs::get_preferences,
        prefs::set_preferences,
        prefs::get_session,
        prefs::save_session,
    ]
}

/// A path crossing IPC must already be canonical.
pub(crate) fn valid_location(location: RemotePath) -> AppResult<RemotePath> {
    location.validated()
}

/// Local endpoints must be non-empty absolute paths without NUL bytes.
pub(crate) fn valid_endpoint(endpoint: &Endpoint) -> AppResult<()> {
    match endpoint {
        Endpoint::Remote { location } => location.clone().validated().map(|_| ()),
        Endpoint::Local { path } => {
            if path.is_empty() || path.contains('\0') || !Path::new(path).is_absolute() {
                Err(AppError::InvalidInput(format!(
                    "local path must be absolute: {path:?}"
                )))
            } else {
                Ok(())
            }
        }
    }
}

pub(crate) fn valid_scope(scope: &SearchScope) -> AppResult<()> {
    match scope {
        SearchScope::All => Ok(()),
        SearchScope::Remote { remote } => validate_remote_name(remote),
        SearchScope::Directory { location } => location.clone().validated().map(|_| ()),
    }
}

#[cfg(test)]
mod tests;
