use atlas_core::models::{DirectoryListing, RemotePath};
use atlas_core::AppResult;

use super::{valid_location, St};

#[tauri::command]
pub async fn get_directory(
    state: St<'_>,
    location: RemotePath,
    force_refresh: Option<bool>,
) -> AppResult<DirectoryListing> {
    let location = valid_location(location)?;
    state
        .directory
        .get_directory(location, force_refresh.unwrap_or(false))
        .await
}

#[tauri::command]
pub async fn refresh_directory(state: St<'_>, location: RemotePath) -> AppResult<()> {
    state.directory.refresh(valid_location(location)?);
    Ok(())
}
