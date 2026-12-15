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

#[tokio::test]
async fn setup_recovery_lists_remotes_and_inits_transfers_once() {
    use atlas_core::events::AppEvent;
    use atlas_core::models::{SetupPhase, SetupStatus};

    let pool = open_in_memory().await.unwrap();
    let prefs = PrefsService::load(pool.clone()).await.unwrap();
    let events = Arc::new(RecordingEventSink::default());
    let sync = crate::state::SetupSync::new(events.clone());
    let rclone = RcloneManager::new(RcloneSettings::default(), sync.clone());
    let fake = Arc::new(FakeRclone::new());
    fake.add_remote("gd");
    let api: Arc<dyn RcloneApi> = fake;
    let st = AppState::wire(
        rclone,
        api,
        pool.clone(),
        prefs,
        sync,
        Arc::new(NoopOpener),
        PathBuf::from("atlas-test-open"),
    );
    let status = |phase| SetupStatus {
        phase,
        rclone: None,
        config_path: None,
        custom_executable: None,
        custom_config_path: None,
        error: None,
    };
    let stale = |id: &'static str| {
        let pool = pool.clone();
        async move {
            sqlx::query(
                "INSERT INTO transfers (id, kind, source, destination, request_json, state, created_at) \
                 VALUES (?, 'copy', 's', 'd', '{}', 'queued', 1)",
            )
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();
        }
    };
    let state_of = |id: &'static str| {
        let pool = pool.clone();
        async move {
            sqlx::query_scalar::<_, String>("SELECT state FROM transfers WHERE id = ?")
                .bind(id)
                .fetch_one(&pool)
                .await
                .unwrap()
        }
    };
    let remote_updates = || {
        events
            .take()
            .into_iter()
            .filter(|e| matches!(e, AppEvent::RemotesUpdated(_)))
            .count()
    };

    // Launched while rclone is missing: nothing listed, transfers initialised.
    stale("t1").await;
    st.after_status(&status(SetupPhase::RcloneMissing)).await;
    assert_eq!(remote_updates(), 0);
    assert_eq!(state_of("t1").await, "interrupted");

    // rclone becomes Ready later: remotes listed, transfers not re-initialised.
    stale("t2").await;
    st.after_status(&status(SetupPhase::Ready)).await;
    assert_eq!(remote_updates(), 1);
    assert_eq!(state_of("t2").await, "queued");

    // Every further Ready lists again.
    st.after_status(&status(SetupPhase::Ready)).await;
    assert_eq!(remote_updates(), 1);
}

#[tokio::test]
async fn supervisor_restart_to_ready_lists_remotes_again() {
    use atlas_core::events::{AppEvent, EventSink};
    use atlas_core::models::{SetupPhase, SetupStatus};

    let pool = open_in_memory().await.unwrap();
    let prefs = PrefsService::load(pool.clone()).await.unwrap();
    let events = Arc::new(RecordingEventSink::default());
    let sync = crate::state::SetupSync::new(events.clone());
    let rclone = RcloneManager::new(RcloneSettings::default(), sync.clone());
    let fake = Arc::new(FakeRclone::new());
    fake.add_remote("gd");
    let api: Arc<dyn RcloneApi> = fake;
    let st = AppState::wire(
        rclone,
        api,
        pool,
        prefs,
        sync.clone(),
        Arc::new(NoopOpener),
        PathBuf::from("atlas-test-open"),
    );
    let status = |phase| SetupStatus {
        phase,
        rclone: None,
        config_path: None,
        custom_executable: None,
        custom_config_path: None,
        error: None,
    };
    let wait_for = |want: usize| {
        let events = events.clone();
        async move {
            let mut seen = 0;
            for _ in 0..200 {
                seen += events
                    .take()
                    .into_iter()
                    .filter(|e| matches!(e, AppEvent::RemotesUpdated(_)))
                    .count();
                if seen >= want {
                    return seen;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
            seen
        }
    };

    // Supervisor crash + restart: Starting then Ready, no after_status call.
    sync.emit(AppEvent::SetupStatus(status(SetupPhase::Starting)));
    sync.emit(AppEvent::SetupStatus(status(SetupPhase::Ready)));
    assert_eq!(wait_for(1).await, 1);

    // Manager-driven restart: Ready is emitted, then after_status runs. The
    // remotes are listed once, not twice.
    sync.emit(AppEvent::SetupStatus(status(SetupPhase::Starting)));
    sync.emit(AppEvent::SetupStatus(status(SetupPhase::Ready)));
    st.after_status(&status(SetupPhase::Ready)).await;
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert_eq!(wait_for(1).await, 1);
}

#[tokio::test]
async fn temp_preferences_apply_live_and_invalid_dir_is_rejected() {
    let st = state().await;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("atlas-prefs-{}-{nanos}", std::process::id()));
    let p = Preferences {
        temp_dir: Some(dir.to_string_lossy().into_owned()),
        temp_limit_bytes: 200 * 1024 * 1024,
        ..Preferences::default()
    };
    st.apply_preferences(p.clone()).await.unwrap();
    assert!(st.temp.dir().starts_with(&dir));
    assert_eq!(st.temp.limit_bytes(), 200 * 1024 * 1024);

    let bad = Preferences {
        temp_dir: Some("relative/dir".into()),
        ..p.clone()
    };
    assert!(matches!(
        st.apply_preferences(bad).await,
        Err(AppError::TempFile(_))
    ));
    assert_eq!(st.prefs.get(), p, "preferences unchanged");
    assert!(st.temp.dir().starts_with(&dir), "temp dir unchanged");
}
