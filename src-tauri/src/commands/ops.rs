use atlas_core::models::{validate_component, DeleteReport, RemotePath};
use atlas_core::{AppError, AppResult};

use super::{valid_location, St};
use crate::state::Services;

pub(crate) async fn delete_entries_impl(
    svc: &Services,
    locations: Vec<RemotePath>,
    confirmed: bool,
) -> AppResult<DeleteReport> {
    if !confirmed {
        return Err(AppError::InvalidInput(
            "deleting requires explicit confirmation".into(),
        ));
    }
    if locations.is_empty() {
        return Err(AppError::InvalidInput("nothing to delete".into()));
    }
    let locations = locations
        .into_iter()
        .map(valid_location)
        .collect::<AppResult<Vec<_>>>()?;
    svc.file_ops.delete(locations, confirmed).await
}

#[tauri::command]
pub async fn create_directory(
    state: St<'_>,
    parent: RemotePath,
    name: String,
) -> AppResult<RemotePath> {
    validate_component(&name)?;
    state
        .file_ops
        .create_directory(valid_location(parent)?, name)
        .await
}

#[tauri::command]
pub async fn rename_entry(
    state: St<'_>,
    location: RemotePath,
    new_name: String,
) -> AppResult<RemotePath> {
    validate_component(&new_name)?;
    state
        .file_ops
        .rename(valid_location(location)?, new_name)
        .await
}

#[tauri::command]
pub async fn delete_entries(
    state: St<'_>,
    locations: Vec<RemotePath>,
    confirmed: bool,
) -> AppResult<DeleteReport> {
    delete_entries_impl(&state, locations, confirmed).await
}
