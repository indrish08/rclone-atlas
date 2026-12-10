use atlas_core::models::{Bookmark, RemotePath};
use atlas_core::{AppError, AppResult};

use super::{valid_location, St};

fn valid_name(name: &str) -> AppResult<String> {
    let name = name.trim();
    if name.is_empty() || name.chars().any(|c| c.is_control()) {
        return Err(AppError::InvalidInput("invalid bookmark name".into()));
    }
    Ok(name.to_string())
}

#[tauri::command]
pub async fn list_bookmarks(state: St<'_>) -> AppResult<Vec<Bookmark>> {
    state.bookmarks.list().await
}

#[tauri::command]
pub async fn add_bookmark(
    state: St<'_>,
    location: RemotePath,
    name: String,
) -> AppResult<Bookmark> {
    state
        .bookmarks
        .add(valid_location(location)?, valid_name(&name)?)
        .await
}

#[tauri::command]
pub async fn rename_bookmark(state: St<'_>, id: i64, name: String) -> AppResult<()> {
    state.bookmarks.rename(id, valid_name(&name)?).await
}

#[tauri::command]
pub async fn remove_bookmark(state: St<'_>, id: i64) -> AppResult<()> {
    state.bookmarks.remove(id).await
}

#[tauri::command]
pub async fn reorder_bookmarks(state: St<'_>, ids: Vec<i64>) -> AppResult<()> {
    state.bookmarks.reorder(ids).await
}
