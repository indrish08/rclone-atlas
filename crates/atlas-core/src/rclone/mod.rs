//! rclone integration (Worker 2): executable discovery, the managed RC
//! daemon, the authenticated HTTP client and the [`RcloneApi`] implementation.

pub mod api;
mod capabilities;
mod client;
pub mod discovery;
mod manager;
mod process;
mod remotes;
mod stale;

#[cfg(test)]
mod integration_tests;

pub use api::*;
pub use client::RcClient;
pub use manager::{RcloneManager, RcloneSettings};
pub use remotes::{stored_remotes, RemoteService};
