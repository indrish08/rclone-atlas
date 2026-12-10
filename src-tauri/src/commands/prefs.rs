use atlas_core::models::{Preferences, SessionState};
use atlas_core::AppResult;

use super::St;

#[tauri::command]
pub async fn get_preferences(state: St<'_>) -> AppResult<Preferences> {
    Ok(state.prefs.get())
}

#[tauri::command]
pub async fn set_preferences(state: St<'_>, prefs: Preferences) -> AppResult<Preferences> {
    state.apply_preferences(prefs).await
}

#[tauri::command]
pub async fn get_session(state: St<'_>) -> AppResult<SessionState> {
    state.prefs.session().await
}

#[tauri::command]
pub async fn save_session(state: St<'_>, session: SessionState) -> AppResult<()> {
    state.prefs.save_session(session).await
}
