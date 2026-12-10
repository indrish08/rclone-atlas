//! rclone integration (Worker 2): executable discovery, the managed RC
//! daemon, the authenticated HTTP client and the [`RcloneApi`] implementation.

pub mod api;
mod manager;
mod remotes;

pub use api::*;
pub use manager::{RcloneManager, RcloneSettings};
pub use remotes::RemoteService;
