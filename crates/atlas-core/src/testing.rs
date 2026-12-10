//! Test doubles (enabled for unit tests and with the `testing` feature).
//!
//! [`FakeRclone`] is an in-memory multi-remote filesystem implementing
//! [`RcloneApi`]. Jobs complete immediately unless `hold_jobs` is set, in
//! which case they stay running until [`FakeRclone::finish_job`]. Failures
//! can be injected per path with [`FakeRclone::fail_list`].

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::Mutex;

use async_trait::async_trait;

use crate::error::{AppError, AppResult};
use crate::models::*;
use crate::rclone::*;

#[derive(Debug, Clone)]
struct Node {
    is_dir: bool,
    size: u64,
    mod_time: Timestamp,
}

#[derive(Default)]
struct JobState {
    finished: bool,
    success: bool,
    error: Option<String>,
    group: String,
}

pub struct FakeRclone {
    /// remote name → (path → node). Root "" is implicit.
    fs: Mutex<BTreeMap<String, BTreeMap<String, Node>>>,
    pub instance: AtomicU64,
    next_job: AtomicI64,
    jobs: Mutex<HashMap<i64, (JobOp, JobState)>>,
    pub hold_jobs: AtomicBool,
    failing_lists: Mutex<HashMap<RemotePath, AppError>>,
    /// Count of `list_dir` calls per directory (for dedup tests).
    pub list_calls: Mutex<HashMap<RemotePath, usize>>,
    /// Artificial delay applied to `list_dir` (ms).
    pub list_delay_ms: AtomicU64,
    stopped_jobs: Mutex<HashSet<i64>>,
    pub capabilities: Mutex<RemoteCapabilities>,
}

impl Default for FakeRclone {
    fn default() -> Self {
        Self::new()
    }
}

impl FakeRclone {
    pub fn new() -> Self {
        Self {
            fs: Mutex::new(BTreeMap::new()),
            instance: AtomicU64::new(1),
            next_job: AtomicI64::new(1),
            jobs: Mutex::new(HashMap::new()),
            hold_jobs: AtomicBool::new(false),
            failing_lists: Mutex::new(HashMap::new()),
            list_calls: Mutex::new(HashMap::new()),
            list_delay_ms: AtomicU64::new(0),
            stopped_jobs: Mutex::new(HashSet::new()),
            capabilities: Mutex::new(RemoteCapabilities {
                server_side_copy: true,
                server_side_move: true,
                server_side_dir_move: true,
                purge: true,
                can_have_empty_directories: true,
                ..Default::default()
            }),
        }
    }

    pub fn add_remote(&self, name: &str) {
        self.fs.lock().unwrap().entry(name.to_string()).or_default();
    }

    /// Add a directory (and missing ancestors).
    pub fn add_dir(&self, remote: &str, path: &str) {
        let p = RemotePath::new(remote, path).unwrap();
        let mut fs = self.fs.lock().unwrap();
        let tree = fs.entry(remote.to_string()).or_default();
        insert_ancestors(tree, &p.path);
        if !p.is_root() {
            tree.insert(
                p.path.clone(),
                Node {
                    is_dir: true,
                    size: 0,
                    mod_time: 1_700_000_000_000,
                },
            );
        }
    }

    /// Add a file (and missing ancestor directories).
    pub fn add_file(&self, remote: &str, path: &str, size: u64) {
        let p = RemotePath::new(remote, path).unwrap();
        let mut fs = self.fs.lock().unwrap();
        let tree = fs.entry(remote.to_string()).or_default();
        insert_ancestors(tree, &p.path);
        tree.insert(
            p.path.clone(),
            Node {
                is_dir: false,
                size,
                mod_time: 1_700_000_000_000,
            },
        );
    }

    pub fn remove(&self, remote: &str, path: &str) {
        let mut fs = self.fs.lock().unwrap();
        if let Some(tree) = fs.get_mut(remote) {
            let prefix = format!("{path}/");
            tree.retain(|k, _| k != path && !k.starts_with(&prefix));
        }
    }

    pub fn exists(&self, remote: &str, path: &str) -> bool {
        path.is_empty()
            || self
                .fs
                .lock()
                .unwrap()
                .get(remote)
                .is_some_and(|t| t.contains_key(path))
    }

    pub fn fail_list(&self, dir: &RemotePath, err: Option<AppError>) {
        let mut f = self.failing_lists.lock().unwrap();
        match err {
            Some(e) => {
                f.insert(dir.clone(), e);
            }
            None => {
                f.remove(dir);
            }
        }
    }

    pub fn list_count(&self, dir: &RemotePath) -> usize {
        self.list_calls
            .lock()
            .unwrap()
            .get(dir)
            .copied()
            .unwrap_or(0)
    }

    /// Simulate an RC daemon restart: old job handles become stale.
    pub fn restart(&self) {
        self.instance.fetch_add(1, Ordering::SeqCst);
        self.jobs.lock().unwrap().clear();
    }

    /// Complete a held job, applying its effect on success.
    pub fn finish_job(&self, jobid: i64, success: bool, error: Option<&str>) {
        let op = {
            let mut jobs = self.jobs.lock().unwrap();
            let Some((op, st)) = jobs.get_mut(&jobid) else {
                return;
            };
            st.finished = true;
            st.success = success;
            st.error = error.map(str::to_string);
            op.clone()
        };
        if success {
            self.apply(&op);
        }
    }

    pub fn running_jobs(&self) -> Vec<i64> {
        let jobs = self.jobs.lock().unwrap();
        let mut v: Vec<i64> = jobs
            .iter()
            .filter(|(_, (_, s))| !s.finished)
            .map(|(id, _)| *id)
            .collect();
        v.sort();
        v
    }

    pub fn was_stopped(&self, jobid: i64) -> bool {
        self.stopped_jobs.lock().unwrap().contains(&jobid)
    }

    fn apply(&self, op: &JobOp) {
        let (src, dst, delete_src) = match op {
            JobOp::CopyFile { src, dst } | JobOp::CopyDir { src, dst } => (src, dst, false),
            JobOp::MoveFile { src, dst } | JobOp::MoveDir { src, dst } => (src, dst, true),
        };
        let mut fs = self.fs.lock().unwrap();
        // Collect source nodes (remote sources only; local sources are
        // treated as a single 1 KiB file / empty dir).
        let mut nodes: Vec<(String, Node)> = Vec::new();
        match src {
            Endpoint::Remote { location } => {
                if let Some(tree) = fs.get(&location.remote) {
                    let prefix = format!("{}/", location.path);
                    for (k, n) in tree.iter() {
                        if k == &location.path {
                            nodes.push((String::new(), n.clone()));
                        } else if let Some(rest) = k.strip_prefix(&prefix) {
                            nodes.push((rest.to_string(), n.clone()));
                        }
                    }
                }
            }
            Endpoint::Local { .. } => {
                let is_dir = matches!(op, JobOp::CopyDir { .. } | JobOp::MoveDir { .. });
                nodes.push((
                    String::new(),
                    Node {
                        is_dir,
                        size: 1024,
                        mod_time: now_ms(),
                    },
                ));
            }
        }
        if let Endpoint::Remote { location } = dst {
            let tree = fs.entry(location.remote.clone()).or_default();
            insert_ancestors(tree, &location.path);
            for (rel, n) in &nodes {
                let p = if rel.is_empty() {
                    location.path.clone()
                } else {
                    format!("{}/{}", location.path, rel)
                };
                insert_ancestors(tree, &p);
                tree.insert(p, n.clone());
            }
        }
        if delete_src {
            if let Endpoint::Remote { location } = src {
                if let Some(tree) = fs.get_mut(&location.remote) {
                    let prefix = format!("{}/", location.path);
                    tree.retain(|k, _| k != &location.path && !k.starts_with(&prefix));
                }
            }
        }
    }

    fn check_instance(&self, job: RcJobHandle) -> AppResult<()> {
        if job.instance != self.instance.load(Ordering::SeqCst) {
            return Err(AppError::RcTerminated(
                "job belongs to a previous rclone instance".into(),
            ));
        }
        Ok(())
    }
}

fn insert_ancestors(tree: &mut BTreeMap<String, Node>, path: &str) {
    let mut acc = String::new();
    let parts: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    for part in parts.iter().take(parts.len().saturating_sub(1)) {
        if !acc.is_empty() {
            acc.push('/');
        }
        acc.push_str(part);
        tree.entry(acc.clone()).or_insert(Node {
            is_dir: true,
            size: 0,
            mod_time: 1_700_000_000_000,
        });
    }
}

#[async_trait]
impl RcloneApi for FakeRclone {
    async fn list_remotes(&self) -> AppResult<Vec<RemoteSummary>> {
        Ok(self
            .fs
            .lock()
            .unwrap()
            .keys()
            .map(|n| RemoteSummary {
                name: n.clone(),
                backend_type: Some("local".into()),
            })
            .collect())
    }

    async fn fs_info(&self, remote: &str) -> AppResult<RemoteCapabilities> {
        if !self.fs.lock().unwrap().contains_key(remote) {
            return Err(AppError::NotFound(format!("remote {remote}")));
        }
        Ok(self.capabilities.lock().unwrap().clone())
    }

    async fn list_dir(&self, dir: &RemotePath) -> AppResult<Vec<FileEntry>> {
        *self
            .list_calls
            .lock()
            .unwrap()
            .entry(dir.clone())
            .or_default() += 1;
        let delay = self.list_delay_ms.load(Ordering::SeqCst);
        if delay > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
        }
        if let Some(e) = self.failing_lists.lock().unwrap().get(dir) {
            return Err(e.clone());
        }
        let fs = self.fs.lock().unwrap();
        let tree = fs
            .get(&dir.remote)
            .ok_or_else(|| AppError::NotFound(format!("remote {}", dir.remote)))?;
        if !dir.is_root() && !tree.get(&dir.path).is_some_and(|n| n.is_dir) {
            return Err(AppError::NotFound(format!(
                "directory not found: {}",
                dir.display()
            )));
        }
        let prefix = if dir.is_root() {
            String::new()
        } else {
            format!("{}/", dir.path)
        };
        Ok(tree
            .iter()
            .filter_map(|(k, n)| {
                let rest = k.strip_prefix(&prefix)?;
                if rest.is_empty() || rest.contains('/') {
                    return None;
                }
                Some(FileEntry {
                    name: rest.to_string(),
                    path: k.clone(),
                    is_dir: n.is_dir,
                    size: if n.is_dir { None } else { Some(n.size) },
                    mod_time: Some(n.mod_time),
                    mime_type: None,
                    provider_id: None,
                })
            })
            .collect())
    }

    async fn stat(&self, location: &RemotePath) -> AppResult<Option<FileEntry>> {
        let fs = self.fs.lock().unwrap();
        let Some(tree) = fs.get(&location.remote) else {
            return Err(AppError::NotFound(format!("remote {}", location.remote)));
        };
        Ok(tree.get(&location.path).map(|n| FileEntry {
            name: location.name().to_string(),
            path: location.path.clone(),
            is_dir: n.is_dir,
            size: if n.is_dir { None } else { Some(n.size) },
            mod_time: Some(n.mod_time),
            mime_type: None,
            provider_id: None,
        }))
    }

    async fn mkdir(&self, location: &RemotePath) -> AppResult<()> {
        self.add_dir(&location.remote, &location.path);
        Ok(())
    }

    async fn delete_file(&self, location: &RemotePath) -> AppResult<()> {
        let mut fs = self.fs.lock().unwrap();
        let tree = fs
            .get_mut(&location.remote)
            .ok_or_else(|| AppError::NotFound("remote".into()))?;
        match tree.get(&location.path) {
            Some(n) if !n.is_dir => {
                tree.remove(&location.path);
                Ok(())
            }
            Some(_) => Err(AppError::InvalidInput("is a directory".into())),
            None => Err(AppError::NotFound(location.display())),
        }
    }

    async fn purge(&self, location: &RemotePath) -> AppResult<()> {
        if location.is_root() {
            return Err(AppError::InvalidInput(
                "refusing to purge a remote root".into(),
            ));
        }
        if !self.exists(&location.remote, &location.path) {
            return Err(AppError::NotFound(location.display()));
        }
        self.remove(&location.remote, &location.path);
        Ok(())
    }

    async fn start_job(&self, op: JobOp, group: &str) -> AppResult<RcJobHandle> {
        let jobid = self.next_job.fetch_add(1, Ordering::SeqCst);
        let hold = self.hold_jobs.load(Ordering::SeqCst);
        self.jobs.lock().unwrap().insert(
            jobid,
            (
                op.clone(),
                JobState {
                    group: group.to_string(),
                    ..Default::default()
                },
            ),
        );
        if !hold {
            self.finish_job(jobid, true, None);
        }
        Ok(RcJobHandle {
            instance: self.instance.load(Ordering::SeqCst),
            jobid,
        })
    }

    async fn job_status(&self, job: RcJobHandle) -> AppResult<RcJobStatus> {
        self.check_instance(job)?;
        let jobs = self.jobs.lock().unwrap();
        let (_, st) = jobs
            .get(&job.jobid)
            .ok_or_else(|| AppError::NotFound("job".into()))?;
        Ok(RcJobStatus {
            finished: st.finished,
            success: st.success,
            error: st.error.clone(),
            duration_secs: 0.0,
        })
    }

    async fn stop_job(&self, job: RcJobHandle) -> AppResult<()> {
        self.check_instance(job)?;
        self.stopped_jobs.lock().unwrap().insert(job.jobid);
        let mut jobs = self.jobs.lock().unwrap();
        if let Some((_, st)) = jobs.get_mut(&job.jobid) {
            if !st.finished {
                st.finished = true;
                st.success = false;
                st.error = Some("context canceled".into());
            }
        }
        Ok(())
    }

    async fn group_stats(&self, group: &str) -> AppResult<RcGroupStats> {
        let jobs = self.jobs.lock().unwrap();
        let running = jobs.values().any(|(_, s)| s.group == group && !s.finished);
        Ok(RcGroupStats {
            bytes: if running { 512 } else { 1024 },
            total_bytes: Some(1024),
            speed: if running { 256.0 } else { 0.0 },
            elapsed_secs: 1.0,
            transfers: if running { 0 } else { 1 },
            total_transfers: Some(1),
            ..Default::default()
        })
    }

    async fn delete_group_stats(&self, _group: &str) -> AppResult<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn fake_lists_and_moves() {
        let f = FakeRclone::new();
        f.add_file("r", "a/b.txt", 3);
        let root = RemotePath::root("r").unwrap();
        let l = f.list_dir(&root).await.unwrap();
        assert_eq!(l.len(), 1);
        assert!(l[0].is_dir);
        let src = Endpoint::Remote {
            location: RemotePath::new("r", "a/b.txt").unwrap(),
        };
        let dst = Endpoint::Remote {
            location: RemotePath::new("r", "c.txt").unwrap(),
        };
        f.start_job(JobOp::MoveFile { src, dst }, "g")
            .await
            .unwrap();
        assert!(f.exists("r", "c.txt"));
        assert!(!f.exists("r", "a/b.txt"));
    }

    #[tokio::test]
    async fn stale_instance_rejected() {
        let f = FakeRclone::new();
        f.add_remote("r");
        f.hold_jobs.store(true, Ordering::SeqCst);
        let h = f
            .start_job(
                JobOp::CopyDir {
                    src: Endpoint::Local {
                        path: "/tmp/x".into(),
                    },
                    dst: Endpoint::Remote {
                        location: RemotePath::new("r", "x").unwrap(),
                    },
                },
                "g",
            )
            .await
            .unwrap();
        f.restart();
        assert!(matches!(
            f.job_status(h).await,
            Err(AppError::RcTerminated(_))
        ));
    }
}
