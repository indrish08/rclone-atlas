use atlas_core::models::{
    ConflictInfo, OpenFileResult, RemotePath, TempUsage, ThroughputSample, TransferHistoryEntry,
    TransferJob, TransferRequest,
};
use atlas_core::{AppError, AppResult};

use super::{valid_endpoint, valid_location, St};

fn validate_request(request: &TransferRequest) -> AppResult<()> {
    if request.sources.is_empty() {
        return Err(AppError::InvalidInput("no sources to transfer".into()));
    }
    request.sources.iter().try_for_each(valid_endpoint)?;
    valid_endpoint(&request.destination)
}

#[tauri::command]
pub async fn check_conflicts(
    state: St<'_>,
    request: TransferRequest,
) -> AppResult<Vec<ConflictInfo>> {
    validate_request(&request)?;
    state.transfers.check_conflicts(&request).await
}

#[tauri::command]
pub async fn enqueue_transfer(
    state: St<'_>,
    request: TransferRequest,
) -> AppResult<Vec<TransferJob>> {
    validate_request(&request)?;
    state.transfers.enqueue(request).await
}

#[tauri::command]
pub async fn list_transfers(state: St<'_>) -> AppResult<Vec<TransferJob>> {
    Ok(state.transfers.list())
}

#[tauri::command]
pub async fn cancel_transfer(state: St<'_>, id: String) -> AppResult<()> {
    state.transfers.cancel(&id).await
}

#[tauri::command]
pub async fn retry_transfer(state: St<'_>, id: String) -> AppResult<TransferJob> {
    state.transfers.retry(&id).await
}

#[tauri::command]
pub async fn clear_finished_transfers(state: St<'_>) -> AppResult<()> {
    state.transfers.clear_finished().await
}

#[tauri::command]
pub async fn get_transfer_history(
    state: St<'_>,
    limit: u32,
) -> AppResult<Vec<TransferHistoryEntry>> {
    state.transfers.history(limit.clamp(1, 1000)).await
}

#[tauri::command]
pub async fn get_speed_history(state: St<'_>) -> AppResult<Vec<ThroughputSample>> {
    Ok(state.transfers.speed_history())
}

#[tauri::command]
pub async fn open_remote_file(
    state: St<'_>,
    location: RemotePath,
    confirm_dangerous: bool,
) -> AppResult<OpenFileResult> {
    state
        .transfers
        .open_remote_file(valid_location(location)?, confirm_dangerous)
        .await
}

#[tauri::command]
pub async fn get_temp_usage(state: St<'_>) -> AppResult<TempUsage> {
    state.temp.usage()
}

#[tauri::command]
pub async fn clear_temp_files(
    state: St<'_>,
    older_than_hours: Option<u32>,
) -> AppResult<TempUsage> {
    state.temp.clear(older_than_hours)
}
