use atlas_core::models::{validate_remote_name, Remote, RemoteCapabilities};
use atlas_core::AppResult;

use super::St;

#[tauri::command]
pub async fn list_remotes(state: St<'_>) -> AppResult<Vec<Remote>> {
    state.remotes.list().await
}

#[tauri::command]
pub async fn get_remote_capabilities(
    state: St<'_>,
    remote: String,
) -> AppResult<RemoteCapabilities> {
    validate_remote_name(&remote)?;
    state.remotes.capabilities(&remote).await
}
