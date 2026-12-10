use atlas_core::models::{CacheSearchQuery, SearchResult, SearchScope};
use atlas_core::{AppError, AppResult};

use super::{valid_scope, St};

#[tauri::command]
pub async fn search_cache(state: St<'_>, query: CacheSearchQuery) -> AppResult<Vec<SearchResult>> {
    valid_scope(&query.scope)?;
    state.search.search_cached(query).await
}

#[tauri::command]
pub async fn start_live_search(
    state: St<'_>,
    scope: SearchScope,
    text: String,
) -> AppResult<String> {
    valid_scope(&scope)?;
    if text.trim().is_empty() {
        return Err(AppError::InvalidInput("search text is empty".into()));
    }
    state.search.start_live_search(scope, text).await
}

#[tauri::command]
pub async fn cancel_live_search(state: St<'_>, search_id: String) -> AppResult<()> {
    state.search.cancel_live_search(&search_id);
    Ok(())
}
