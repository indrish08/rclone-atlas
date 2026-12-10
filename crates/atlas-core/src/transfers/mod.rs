//! Transfer engine (Worker 4): queue, RC async jobs, per-job stats groups,
//! speed history, temp-file opening, and immediate file operations.
//! CONTRACT STUB — keep public signatures; replace bodies.

mod manager;
mod ops;
mod temp;

pub use manager::{TransferDeps, TransferManager};
pub use ops::FileOps;
pub use temp::TempFiles;
