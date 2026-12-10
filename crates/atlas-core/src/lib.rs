//! Rclone Atlas core: everything except the Tauri shell. No Tauri types here.

pub mod cache;
pub mod db;
pub mod error;
pub mod events;
pub mod models;
pub mod prefs;
pub mod rclone;
pub mod redact;
pub mod transfers;

#[cfg(any(test, feature = "testing"))]
pub mod testing;

pub use error::{AppError, AppResult, ErrorDto};
