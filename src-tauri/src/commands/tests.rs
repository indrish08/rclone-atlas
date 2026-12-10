//! Command-layer tests: services wired over `FakeRclone` and an in-memory
//! database, no Tauri runtime.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use atlas_core::db::open_in_memory;
use atlas_core::events::{FileOpener, RecordingEventSink};
use atlas_core::models::{Endpoint, Preferences, RemotePath, SearchScope};
use atlas_core::prefs::PrefsService;
use atlas_core::rclone::{RcloneApi, RcloneManager, RcloneSettings};
use atlas_core::testing::FakeRclone;
use atlas_core::{AppError, AppResult};

use super::ops::delete_entries_impl;
use super::*;
use crate::state::AppState;

struct NoopOpener;
impl FileOpener for NoopOpener {
    fn open_path(&self, _path: &Path) -> AppResult<()> {
        Ok(())
    }
}

async fn state() -> Arc<AppState> {
    let pool = open_in_memory().await.unwrap();
    let prefs = PrefsService::load(pool.clone()).await.unwrap();
    let events = Arc::new(RecordingEventSink::default());
    let sync = crate::state::SetupSync::new(events.clone());
    let rclone = RcloneManager::new(RcloneSettings::default(), sync.clone());
    let api: Arc<dyn RcloneApi> = Arc::new(FakeRclone::new());
    AppState::wire(
        rclone,
        api,
        pool,
        prefs,
        sync,
        Arc::new(NoopOpener),
        PathBuf::from("atlas-test-open"),
    )
}

fn rp(remote: &str, path: &str) -> RemotePath {
    RemotePath::new(remote, path).unwrap()
}

#[tokio::test]
async fn delete_requires_confirmation() {
    let st = state().await;
    let err = delete_entries_impl(&st, vec![rp("gd", "a")], false)
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::InvalidInput(_)));
    let err = delete_entries_impl(&st, vec![], true).await.unwrap_err();
    assert!(matches!(err, AppError::InvalidInput(_)));
}

#[tokio::test]
async fn delete_rejects_non_canonical_paths() {
    let st = state().await;
    let bad = RemotePath {
        remote: "gd".into(),
        path: "a//b".into(),
    };
    let err = delete_entries_impl(&st, vec![bad], true).await.unwrap_err();
    assert!(matches!(err, AppError::InvalidInput(_)));
}

#[test]
fn endpoints_are_validated() {
    assert!(valid_endpoint(&Endpoint::Remote {
        location: rp("gd", "x")
    })
    .is_ok());
    assert!(valid_endpoint(&Endpoint::Local { path: "".into() }).is_err());
    assert!(valid_endpoint(&Endpoint::Local {
        path: "relative/dir".into()
    })
    .is_err());
    let abs = std::env::temp_dir().to_string_lossy().into_owned();
    assert!(valid_endpoint(&Endpoint::Local { path: abs }).is_ok());
}

#[test]
fn scopes_are_validated() {
    assert!(valid_scope(&SearchScope::All).is_ok());
    assert!(valid_scope(&SearchScope::Remote { remote: "".into() }).is_err());
    assert!(valid_scope(&SearchScope::Remote {
        remote: "gd".into()
    })
    .is_ok());
}

#[tokio::test]
async fn preferences_are_validated_and_persisted() {
    let st = state().await;
    let bad = Preferences {
        transfer_concurrency: 99,
        ..Preferences::default()
    };
    assert!(matches!(
        st.apply_preferences(bad).await,
        Err(AppError::InvalidInput(_))
    ));
    let good = Preferences {
        transfer_concurrency: 4,
        ..Preferences::default()
    };
    assert_eq!(st.apply_preferences(good.clone()).await.unwrap(), good);
    assert_eq!(st.prefs.get(), good);
}

#[tokio::test]
async fn rclone_path_change_persists_preference() {
    let st = state().await;
    st.update_rclone_prefs(|p| p.rclone_path = Some("/opt/rclone".into()))
        .await
        .unwrap();
    assert_eq!(st.prefs.get().rclone_path.as_deref(), Some("/opt/rclone"));
    let err = st
        .update_rclone_prefs(|p| p.rclone_config_path = Some(String::new()))
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::InvalidInput(_)));
}

#[tokio::test]
async fn unlock_rejects_empty_password() {
    let st = state().await;
    assert!(matches!(
        st.unlock_config(String::new()).await,
        Err(AppError::InvalidInput(_))
    ));
}

#[tokio::test]
async fn shutdown_is_idempotent() {
    let st = state().await;
    st.shutdown().await;
    st.shutdown().await;
}
