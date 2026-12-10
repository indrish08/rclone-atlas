//! Transfer engine (Worker 4): queue, RC async jobs, per-job stats groups,
//! speed history, temp-file opening, and immediate file operations.

mod classify;
mod manager;
mod names;
mod ops;
mod temp;

#[cfg(test)]
mod tests;

pub use manager::{TransferDeps, TransferManager};
pub use names::sanitize_file_name;
pub use ops::FileOps;
pub use temp::TempFiles;
