//! Application error type shared by every service and the IPC layer.
//!
//! Errors cross IPC as [`ErrorDto`]: a stable `kind`, a user-facing (already
//! redacted) `message`, and whether retrying could help. Never put secrets in
//! an error message; use [`crate::redact::redact`] on any text that came from
//! rclone or the OS before wrapping it.

use serde::{Deserialize, Serialize};

pub type AppResult<T> = Result<T, AppError>;

#[derive(Debug, Clone, thiserror::Error, PartialEq)]
pub enum AppError {
    #[error("rclone executable not found: {0}")]
    RcloneNotFound(String),
    #[error("invalid rclone configuration: {0}")]
    InvalidConfig(String),
    #[error("the rclone configuration is encrypted and needs its password")]
    ConfigPasswordRequired,
    #[error("authentication failed: {0}")]
    AuthFailed(String),
    #[error("remote unavailable: {0}")]
    RemoteUnavailable(String),
    #[error("timed out: {0}")]
    Timeout(String),
    #[error("rate limited by provider: {message}")]
    RateLimited {
        message: String,
        retry_after_ms: Option<u64>,
    },
    #[error("operation not supported: {0}")]
    Unsupported(String),
    #[error("permission denied: {0}")]
    PermissionDenied(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("destination already exists: {0}")]
    Conflict(String),
    #[error("insufficient local disk space: {0}")]
    DiskFull(String),
    #[error("the rclone process stopped: {0}")]
    RcTerminated(String),
    #[error("database error: {0}")]
    Database(String),
    #[error("transfer failed: {0}")]
    Transfer(String),
    #[error("could not open temporary file: {0}")]
    TempFile(String),
    #[error("invalid input: {0}")]
    InvalidInput(String),
    #[error("cancelled")]
    Cancelled,
    /// An rclone RC call returned an error we could not classify further.
    #[error("rclone error ({status}): {message}")]
    Rclone { status: u16, message: String },
    #[error("internal error: {0}")]
    Internal(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ErrorKind {
    RcloneNotFound,
    InvalidConfig,
    ConfigPasswordRequired,
    AuthFailed,
    RemoteUnavailable,
    Timeout,
    RateLimited,
    Unsupported,
    PermissionDenied,
    NotFound,
    Conflict,
    DiskFull,
    RcTerminated,
    Database,
    Transfer,
    TempFile,
    InvalidInput,
    Cancelled,
    Rclone,
    Internal,
}

/// Serialized form of [`AppError`] sent to the frontend.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ErrorDto {
    pub kind: ErrorKind,
    pub message: String,
    pub retryable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retry_after_ms: Option<u64>,
}

impl AppError {
    pub fn kind(&self) -> ErrorKind {
        use AppError::*;
        match self {
            RcloneNotFound(_) => ErrorKind::RcloneNotFound,
            InvalidConfig(_) => ErrorKind::InvalidConfig,
            ConfigPasswordRequired => ErrorKind::ConfigPasswordRequired,
            AuthFailed(_) => ErrorKind::AuthFailed,
            RemoteUnavailable(_) => ErrorKind::RemoteUnavailable,
            Timeout(_) => ErrorKind::Timeout,
            RateLimited { .. } => ErrorKind::RateLimited,
            Unsupported(_) => ErrorKind::Unsupported,
            PermissionDenied(_) => ErrorKind::PermissionDenied,
            NotFound(_) => ErrorKind::NotFound,
            Conflict(_) => ErrorKind::Conflict,
            DiskFull(_) => ErrorKind::DiskFull,
            RcTerminated(_) => ErrorKind::RcTerminated,
            Database(_) => ErrorKind::Database,
            Transfer(_) => ErrorKind::Transfer,
            TempFile(_) => ErrorKind::TempFile,
            InvalidInput(_) => ErrorKind::InvalidInput,
            Cancelled => ErrorKind::Cancelled,
            Rclone { .. } => ErrorKind::Rclone,
            Internal(_) => ErrorKind::Internal,
        }
    }

    /// Whether retrying the same (non-destructive) request might succeed.
    /// Callers must still never auto-retry destructive operations whose
    /// outcome is uncertain.
    pub fn is_retryable(&self) -> bool {
        matches!(
            self,
            AppError::RemoteUnavailable(_)
                | AppError::Timeout(_)
                | AppError::RateLimited { .. }
                | AppError::RcTerminated(_)
        ) || matches!(self, AppError::Rclone { status, .. } if *status >= 500)
    }

    pub fn to_dto(&self) -> ErrorDto {
        ErrorDto {
            kind: self.kind(),
            message: crate::redact::redact(&self.to_string()),
            retryable: self.is_retryable(),
            retry_after_ms: match self {
                AppError::RateLimited { retry_after_ms, .. } => *retry_after_ms,
                _ => None,
            },
        }
    }
}

impl Serialize for AppError {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.to_dto().serialize(s)
    }
}

impl From<sqlx::Error> for AppError {
    fn from(e: sqlx::Error) -> Self {
        AppError::Database(e.to_string())
    }
}

impl From<sqlx::migrate::MigrateError> for AppError {
    fn from(e: sqlx::migrate::MigrateError) -> Self {
        AppError::Database(e.to_string())
    }
}

impl From<std::io::Error> for AppError {
    fn from(e: std::io::Error) -> Self {
        match e.kind() {
            std::io::ErrorKind::NotFound => AppError::NotFound(e.to_string()),
            std::io::ErrorKind::PermissionDenied => AppError::PermissionDenied(e.to_string()),
            std::io::ErrorKind::TimedOut => AppError::Timeout(e.to_string()),
            _ => AppError::Internal(e.to_string()),
        }
    }
}
