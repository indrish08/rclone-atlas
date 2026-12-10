//! Retry with exponential backoff + jitter for transient rclone errors.

use std::future::Future;
use std::time::Duration;

use rand::Rng;

use crate::error::{AppError, AppResult};

#[derive(Debug, Clone, Copy)]
pub struct Backoff {
    /// Delay before the first retry; doubles each time (0.5 s, 1 s, 2 s, ...).
    pub base_ms: u64,
    /// Total attempts including the first.
    pub max_attempts: u32,
    /// Upper bound honoured for provider `retry_after_ms` hints.
    pub max_retry_after_ms: u64,
}

impl Default for Backoff {
    fn default() -> Self {
        Self {
            base_ms: 500,
            max_attempts: 3,
            max_retry_after_ms: 30_000,
        }
    }
}

impl Backoff {
    /// Delay before retry number `retry` (0-based) after `err`.
    pub fn delay(&self, retry: u32, err: &AppError) -> Duration {
        let exp = self
            .base_ms
            .saturating_mul(1u64 << retry.min(16))
            .min(30_000);
        let base = match err {
            AppError::RateLimited {
                retry_after_ms: Some(ms),
                ..
            } => (*ms).min(self.max_retry_after_ms),
            _ => exp,
        };
        let jitter = if base >= 4 {
            rand::rng().random_range(0..=base / 4)
        } else {
            0
        };
        Duration::from_millis(base + jitter)
    }

    /// Run `f`, retrying retryable errors; non-retryable errors fail fast.
    pub async fn run<T, F, Fut>(&self, mut f: F) -> AppResult<T>
    where
        F: FnMut() -> Fut,
        Fut: Future<Output = AppResult<T>>,
    {
        let mut retry = 0u32;
        loop {
            match f().await {
                Ok(v) => return Ok(v),
                Err(e) if e.is_retryable() && retry + 1 < self.max_attempts => {
                    tokio::time::sleep(self.delay(retry, &e)).await;
                    retry += 1;
                }
                Err(e) => return Err(e),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    #[test]
    fn delays_grow_and_honour_retry_after() {
        let b = Backoff::default();
        let e = AppError::Timeout("x".into());
        let d0 = b.delay(0, &e).as_millis();
        let d2 = b.delay(2, &e).as_millis();
        assert!((500..=625).contains(&d0));
        assert!((2000..=2500).contains(&d2));
        let rl = AppError::RateLimited {
            message: "slow".into(),
            retry_after_ms: Some(10_000),
        };
        assert!((10_000..=12_500).contains(&b.delay(0, &rl).as_millis()));
        let huge = AppError::RateLimited {
            message: "slow".into(),
            retry_after_ms: Some(u64::MAX),
        };
        assert!(b.delay(0, &huge).as_millis() <= 37_500);
    }

    #[tokio::test]
    async fn retries_transient_but_not_permanent() {
        let b = Backoff {
            base_ms: 1,
            max_attempts: 3,
            max_retry_after_ms: 5,
        };
        let n = AtomicU32::new(0);
        let r: AppResult<()> = b
            .run(|| async {
                n.fetch_add(1, Ordering::SeqCst);
                Err(AppError::Timeout("t".into()))
            })
            .await;
        assert!(r.is_err());
        assert_eq!(n.load(Ordering::SeqCst), 3);
        let n = AtomicU32::new(0);
        let r: AppResult<()> = b
            .run(|| async {
                n.fetch_add(1, Ordering::SeqCst);
                Err(AppError::PermissionDenied("p".into()))
            })
            .await;
        assert!(r.is_err());
        assert_eq!(n.load(Ordering::SeqCst), 1);
        let n = AtomicU32::new(0);
        let r = b
            .run(|| async {
                if n.fetch_add(1, Ordering::SeqCst) < 1 {
                    Err(AppError::RemoteUnavailable("t".into()))
                } else {
                    Ok(7)
                }
            })
            .await;
        assert_eq!(r, Ok(7));
    }
}
