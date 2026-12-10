//! Turn the free-text error of a failed rclone job into an [`AppError`]
//! class, so the UI can decide whether a retry is sensible.

use crate::error::AppError;
use crate::redact::redact;

pub fn classify_rc_error(message: &str) -> AppError {
    let clean = redact(message.trim());
    let l = clean.to_ascii_lowercase();
    let has = |needles: &[&str]| needles.iter().any(|n| l.contains(n));
    if has(&["no space left", "not enough space", "disk full"]) {
        AppError::DiskFull(clean)
    } else if has(&[
        "permission denied",
        "access denied",
        "forbidden",
        "status code 403",
    ]) {
        AppError::PermissionDenied(clean)
    } else if has(&[
        "unauthorized",
        "status code 401",
        "invalid_grant",
        "invalid credentials",
        "authentication failed",
        "token expired",
    ]) {
        AppError::AuthFailed(clean)
    } else if has(&[
        "rate limit",
        "ratelimit",
        "too many requests",
        "status code 429",
    ]) {
        AppError::RateLimited {
            message: clean,
            retry_after_ms: None,
        }
    } else if has(&["timeout", "timed out", "deadline exceeded"]) {
        AppError::Timeout(clean)
    } else if has(&[
        "connection refused",
        "connection reset",
        "no such host",
        "dial tcp",
        "network is unreachable",
        "service unavailable",
        "bad gateway",
        "gateway timeout",
        "status code 503",
        "status code 502",
    ]) {
        AppError::RemoteUnavailable(clean)
    } else if has(&[
        "not found",
        "does not exist",
        "no such file",
        "couldn't find",
    ]) {
        AppError::NotFound(clean)
    } else if has(&["context canceled"]) {
        AppError::Cancelled
    } else if clean.is_empty() {
        AppError::Transfer("the transfer failed".into())
    } else {
        AppError::Transfer(clean)
    }
}
