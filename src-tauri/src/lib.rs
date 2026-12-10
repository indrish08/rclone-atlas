//! Tauri shell: state wiring, IPC commands, lifecycle. All behaviour lives in
//! `atlas-core`; this crate only adapts it to Tauri.

mod commands;
mod state;

use std::sync::Arc;

use atlas_core::db;
use atlas_core::events::{EventSink, FileOpener};
use atlas_core::prefs::PrefsService;
use atlas_core::rclone::{RcloneApi, RcloneManager};
use tauri::{Manager, RunEvent};
use tracing_subscriber::EnvFilter;

use state::{initial_rclone_settings, AppState, SetupSync, TauriEventSink, TauriOpener};

fn init_logging() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    // Ignore the error: a subscriber may already be installed (tests).
    let _ = tracing_subscriber::fmt().with_env_filter(filter).try_init();
}

fn build_state(app: &tauri::AppHandle) -> Result<Arc<AppState>, Box<dyn std::error::Error>> {
    let data_dir = app.path().app_data_dir()?;
    let cache_dir = app.path().app_cache_dir()?;
    let events: Arc<dyn EventSink> = Arc::new(TauriEventSink(app.clone()));
    let opener: Arc<dyn FileOpener> = Arc::new(TauriOpener(app.clone()));
    // Opening the database and loading preferences is quick local I/O; doing
    // it here keeps every command free of "not ready yet" states.
    let (pool, prefs) = tauri::async_runtime::block_on(async {
        let pool = db::open(&data_dir.join("atlas.db")).await?;
        let prefs = PrefsService::load(pool.clone()).await?;
        Ok::<_, atlas_core::AppError>((pool, prefs))
    })?;
    let sync = SetupSync::new(events);
    let events: Arc<dyn EventSink> = sync.clone();
    let rclone = RcloneManager::new(initial_rclone_settings(&prefs.get()), events.clone());
    let api: Arc<dyn RcloneApi> = rclone.clone();
    Ok(AppState::wire(
        rclone,
        api,
        pool,
        prefs,
        sync,
        opener,
        cache_dir.join("open"),
    ))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    init_logging();
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let state = build_state(app.handle())?;
            app.manage(state.clone());
            // Spawned so the window appears immediately.
            tauri::async_runtime::spawn(async move { state.startup().await });
            Ok(())
        })
        .invoke_handler(commands::handler())
        .build(tauri::generate_context!())
        .expect("error while building Rclone Atlas");

    app.run(|handle, event| match event {
        RunEvent::ExitRequested { api, .. } => {
            // Stop transfers and rclone first, then exit for real.
            if let Some(state) = handle.try_state::<Arc<AppState>>() {
                let state = Arc::clone(&state);
                api.prevent_exit();
                let handle = handle.clone();
                tauri::async_runtime::spawn(async move {
                    state.shutdown().await;
                    handle.exit(0);
                });
            }
        }
        RunEvent::Exit => {
            if let Some(state) = handle.try_state::<Arc<AppState>>() {
                // No-op when ExitRequested already shut everything down.
                tauri::async_runtime::block_on(state.shutdown());
            }
        }
        _ => {}
    });
}
