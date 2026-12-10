use atlas_core::models::SetupStatus;
use atlas_core::AppResult;

use super::St;

#[tauri::command]
pub async fn get_setup_status(state: St<'_>) -> AppResult<SetupStatus> {
    Ok(state.rclone.status())
}

#[tauri::command]
pub async fn retry_setup(state: St<'_>) -> AppResult<SetupStatus> {
    Ok(state.restart_rclone().await)
}

#[tauri::command]
pub async fn set_rclone_path(state: St<'_>, path: Option<String>) -> AppResult<SetupStatus> {
    state.update_rclone_prefs(|p| p.rclone_path = path).await
}

#[tauri::command]
pub async fn set_rclone_config_path(state: St<'_>, path: Option<String>) -> AppResult<SetupStatus> {
    state
        .update_rclone_prefs(|p| p.rclone_config_path = path)
        .await
}

#[tauri::command]
pub async fn unlock_config(state: St<'_>, password: String) -> AppResult<SetupStatus> {
    state.unlock_config(password).await
}
