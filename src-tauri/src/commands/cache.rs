use atlas_core::models::{validate_remote_name, CacheClearScope, CacheStats};
use atlas_core::{AppError, AppResult};

use super::{valid_location, St};

#[tauri::command]
pub async fn get_cache_stats(state: St<'_>) -> AppResult<CacheStats> {
    state.directory.stats().await
}

#[tauri::command]
pub async fn clear_cache(state: St<'_>, scope: CacheClearScope) -> AppResult<()> {
    let scope = match scope {
        CacheClearScope::Directory { location } => CacheClearScope::Directory {
            location: valid_location(location)?,
        },
        CacheClearScope::Remote { remote } => {
            validate_remote_name(&remote)?;
            CacheClearScope::Remote { remote }
        }
        CacheClearScope::All { confirmed: false } => {
            return Err(AppError::InvalidInput(
                "clearing the whole cache requires confirmation".into(),
            ))
        }
        all @ CacheClearScope::All { .. } => all,
    };
    state.directory.clear(scope).await
}
