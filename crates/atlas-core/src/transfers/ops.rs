use std::sync::Arc;
use std::time::Duration;

use crate::error::{AppError, AppResult};
use crate::events::{CacheInvalidator, Mutation};
use crate::models::*;
use crate::rclone::{JobOp, RcJobHandle, RcloneApi};

/// How long a rename waits for its move job before giving up.
const RENAME_TIMEOUT: Duration = Duration::from_secs(120);
const BACKOFF_START: Duration = Duration::from_millis(25);
const BACKOFF_MAX: Duration = Duration::from_millis(500);

/// Immediate (non-queued) mutations: mkdir, rename, delete.
///
/// Cache invalidation is applied only for effects rclone confirmed. Nothing
/// here is ever retried automatically.
pub struct FileOps {
    api: Arc<dyn RcloneApi>,
    invalidator: Arc<dyn CacheInvalidator>,
    rename_timeout: Duration,
}

impl FileOps {
    pub fn new(api: Arc<dyn RcloneApi>, invalidator: Arc<dyn CacheInvalidator>) -> Arc<Self> {
        Self::with_rename_timeout(api, invalidator, RENAME_TIMEOUT)
    }

    pub fn with_rename_timeout(
        api: Arc<dyn RcloneApi>,
        invalidator: Arc<dyn CacheInvalidator>,
        rename_timeout: Duration,
    ) -> Arc<Self> {
        Arc::new(Self {
            api,
            invalidator,
            rename_timeout,
        })
    }

    /// Fails with `Conflict` if `name` already exists in `parent`.
    pub async fn create_directory(
        &self,
        parent: RemotePath,
        name: String,
    ) -> AppResult<RemotePath> {
        let parent = parent.validated()?;
        let name = name.trim().to_string();
        let target = parent.join(&name)?;
        if !parent.is_root() {
            match self.api.stat(&parent).await? {
                None => return Err(AppError::NotFound(parent.display())),
                Some(e) if !e.is_dir => {
                    return Err(AppError::InvalidInput(format!(
                        "{} is not a folder",
                        parent.display()
                    )))
                }
                Some(_) => {}
            }
        }
        if self.api.stat(&target).await?.is_some() {
            return Err(AppError::Conflict(target.display()));
        }
        self.api.mkdir(&target).await?;
        self.invalidator
            .apply_mutation(Mutation::Created {
                location: target.clone(),
                is_dir: true,
            })
            .await;
        Ok(target)
    }

    /// Rename within the same parent. Fails with `Conflict` if the target
    /// exists. (A case-only rename on a case-insensitive backend therefore
    /// reports `Conflict`: the target "exists" as the item itself.)
    pub async fn rename(&self, location: RemotePath, new_name: String) -> AppResult<RemotePath> {
        let location = location.validated()?;
        let parent = location
            .parent()
            .ok_or_else(|| AppError::InvalidInput("cannot rename a remote root".into()))?;
        let new_name = new_name.trim().to_string();
        let target = parent.join(&new_name)?;
        if target == location {
            return Err(AppError::InvalidInput("the new name is the same".into()));
        }
        let entry = self
            .api
            .stat(&location)
            .await?
            .ok_or_else(|| AppError::NotFound(location.display()))?;
        if self.api.stat(&target).await?.is_some() {
            return Err(AppError::Conflict(target.display()));
        }
        let src = Endpoint::Remote {
            location: location.clone(),
        };
        let dst = Endpoint::Remote {
            location: target.clone(),
        };
        let op = if entry.is_dir {
            JobOp::MoveDir { src, dst }
        } else {
            JobOp::MoveFile { src, dst }
        };
        let group = format!("atlas-rename-{}", uuid::Uuid::new_v4());
        let handle = self.api.start_job(op, &group).await?;
        let result = self.wait_for(handle).await;
        let _ = self.api.delete_group_stats(&group).await;
        match result {
            Ok(()) => {
                self.invalidator
                    .apply_mutation(Mutation::Moved {
                        from: location,
                        to: target.clone(),
                        is_dir: entry.is_dir,
                    })
                    .await;
                Ok(target)
            }
            Err(e) => {
                if entry.is_dir {
                    // A directory move may have been applied partially.
                    self.invalidator
                        .apply_mutation(Mutation::DirectoryChanged { location: parent })
                        .await;
                }
                Err(e)
            }
        }
    }

    /// Requires `confirmed`. Refuses any remote root. Per-item results.
    pub async fn delete(
        &self,
        locations: Vec<RemotePath>,
        confirmed: bool,
    ) -> AppResult<DeleteReport> {
        if !confirmed {
            return Err(AppError::InvalidInput(
                "deleting requires explicit confirmation".into(),
            ));
        }
        let mut items = Vec::with_capacity(locations.len());
        for l in locations {
            let l = l.validated()?;
            if l.is_root() {
                return Err(AppError::InvalidInput(format!(
                    "refusing to delete the root of remote {}",
                    l.remote
                )));
            }
            if !items.contains(&l) {
                items.push(l);
            }
        }
        // Shallow items first so a selected folder and its selected children
        // are handled once.
        items.sort_by_key(|l| (l.remote.clone(), l.path.matches('/').count()));

        let mut report = DeleteReport {
            deleted: vec![],
            failed: vec![],
        };
        let mut deleted_dirs: Vec<RemotePath> = vec![];
        for loc in items {
            if deleted_dirs.iter().any(|d| d.is_ancestor_or_self(&loc)) {
                report.deleted.push(loc);
                continue;
            }
            match self.delete_one(&loc).await {
                Ok(is_dir) => {
                    self.invalidator
                        .apply_mutation(Mutation::Deleted {
                            location: loc.clone(),
                            is_dir,
                        })
                        .await;
                    if is_dir {
                        deleted_dirs.push(loc.clone());
                    }
                    report.deleted.push(loc);
                }
                Err((err, maybe_partial)) => {
                    if maybe_partial {
                        self.invalidator
                            .apply_mutation(Mutation::DirectoryChanged {
                                location: loc.clone(),
                            })
                            .await;
                    }
                    report.failed.push(DeleteFailure {
                        location: loc,
                        error: err.to_dto(),
                    });
                }
            }
        }
        Ok(report)
    }

    /// `Ok(is_dir)` once rclone confirmed the deletion. The error side says
    /// whether a failed directory purge may have removed part of the tree.
    async fn delete_one(&self, loc: &RemotePath) -> Result<bool, (AppError, bool)> {
        let entry = self
            .api
            .stat(loc)
            .await
            .map_err(|e| (e, false))?
            .ok_or_else(|| (AppError::NotFound(loc.display()), false))?;
        if entry.is_dir {
            self.api.purge(loc).await.map_err(|e| (e, true))?;
        } else {
            self.api.delete_file(loc).await.map_err(|e| (e, false))?;
        }
        Ok(entry.is_dir)
    }

    /// Poll the job with exponential backoff until it finishes or the
    /// timeout elapses (then the job is stopped and `Timeout` returned).
    async fn wait_for(&self, handle: RcJobHandle) -> AppResult<()> {
        let started = tokio::time::Instant::now();
        let mut delay = BACKOFF_START;
        loop {
            let st = self.api.job_status(handle).await?;
            if st.finished {
                return if st.success {
                    Ok(())
                } else {
                    Err(super::classify::classify_rc_error(
                        st.error.as_deref().unwrap_or(""),
                    ))
                };
            }
            if started.elapsed() >= self.rename_timeout {
                let _ = self.api.stop_job(handle).await;
                return Err(AppError::Timeout(
                    "the rename did not finish in time and was stopped".into(),
                ));
            }
            tokio::time::sleep(delay).await;
            delay = (delay * 2).min(BACKOFF_MAX);
        }
    }
}
