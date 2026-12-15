use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, SystemTime};

use crate::error::{AppError, AppResult};
use crate::models::TempUsage;

use super::names::sanitize_file_name;

/// Maximum directory depth walked, as a guard against pathological trees.
const MAX_DEPTH: usize = 64;

/// Dedicated subdirectory (inside the chosen directory) owned by the app.
pub const TEMP_SUBDIR: &str = "rclone-atlas-temp";

/// Application-managed temp area for opened remote files. Not a cache.
///
/// The chosen directory is canonicalised and refused if it is a
/// filesystem/drive root or the user's home directory (or one of its
/// ancestors). The effective temp root is always the dedicated subdirectory
/// `<chosen>/rclone-atlas-temp`, and usage/clear/age-cleanup only ever touch
/// its direct children whose names are UUIDs (the per-open directories), so
/// unrelated files in a user-chosen folder are never deleted.
pub struct TempFiles {
    /// The directory chosen by the user (or the default). Changeable at
    /// runtime via [`TempFiles::set_dir`].
    chosen: RwLock<PathBuf>,
    limit_bytes: AtomicU64,
    /// Per-download directories whose transfer has not finished yet;
    /// `clear` leaves them alone.
    active: Mutex<HashSet<PathBuf>>,
}

impl TempFiles {
    pub fn new(dir: PathBuf, limit_bytes: u64) -> Arc<Self> {
        Arc::new(Self {
            chosen: RwLock::new(dir),
            limit_bytes: AtomicU64::new(limit_bytes),
            active: Mutex::new(HashSet::new()),
        })
    }

    /// The effective root: `<chosen>/rclone-atlas-temp`.
    pub fn dir(&self) -> PathBuf {
        self.chosen.read().unwrap().join(TEMP_SUBDIR)
    }

    pub fn limit_bytes(&self) -> u64 {
        self.limit_bytes.load(Ordering::Relaxed)
    }

    /// Applies to usage reports from now on.
    pub fn set_limit_bytes(&self, limit_bytes: u64) {
        self.limit_bytes.store(limit_bytes, Ordering::Relaxed);
    }

    /// Run the directory safety checks without changing anything.
    pub fn check_dir(dir: &Path) -> AppResult<()> {
        resolve_root(dir, false).map(|_| ())
    }

    /// Switch the chosen directory. The new directory gets the same safety
    /// checks as on use; when invalid, the error is returned and nothing
    /// changes. On a real change the old root's per-open (UUID) directories
    /// that no running open uses are removed; nothing else there is touched.
    pub fn set_dir(&self, new: PathBuf) -> AppResult<()> {
        let old = self.chosen.read().unwrap().clone();
        if old == new {
            return Ok(());
        }
        let new_root = resolve_root(&new, false)?;
        let old_root = resolve_root(&old, false).ok().flatten();
        *self.chosen.write().unwrap() = new;
        if let Some(old_root) = old_root {
            if new_root.as_ref() != Some(&old_root) {
                let protected = self.active.lock().unwrap().clone();
                clear_dir(&old_root, None, &protected, 0);
            }
        }
        Ok(())
    }

    pub fn usage(&self) -> AppResult<TempUsage> {
        let (mut bytes, mut files) = (0u64, 0u64);
        if let Some(root) = self.root(false)? {
            walk_usage(&root, 0, &mut bytes, &mut files);
        }
        Ok(TempUsage {
            directory: self.dir().to_string_lossy().into_owned(),
            bytes,
            files,
            limit_bytes: self.limit_bytes(),
        })
    }

    /// Remove files (all, or older than `max_age_hours`) and the directories
    /// that become empty. Skips anything that cannot be removed (for example
    /// files in use on Windows) and directories of unfinished downloads.
    /// Returns usage afterwards.
    pub fn clear(&self, max_age_hours: Option<u32>) -> AppResult<TempUsage> {
        if let Some(root) = self.root(false)? {
            let cutoff = max_age_hours.map(|h| {
                SystemTime::now()
                    .checked_sub(Duration::from_secs(u64::from(h) * 3600))
                    .unwrap_or(SystemTime::UNIX_EPOCH)
            });
            let protected = self.active.lock().unwrap().clone();
            clear_dir(&root, cutoff, &protected, 0);
        }
        self.usage()
    }

    /// Create a fresh `<temp>/<uuid>/` directory for one download and return
    /// it together with the sanitised file name to use inside it. The
    /// directory is protected from `clear` until [`TempFiles::release`].
    pub fn allocate(&self, file_name: &str) -> AppResult<(PathBuf, String)> {
        let root = self
            .root(true)?
            .ok_or_else(|| AppError::TempFile("temp directory unavailable".into()))?;
        let dir = root.join(uuid::Uuid::new_v4().to_string());
        fs::create_dir(&dir)
            .map_err(|e| AppError::TempFile(format!("cannot create temp directory: {e}")))?;
        self.active.lock().unwrap().insert(dir.clone());
        Ok((dir, sanitize_file_name(file_name)))
    }

    /// The download in `dir` finished (any outcome): `clear` may remove it.
    pub fn release(&self, dir: &Path) {
        self.active.lock().unwrap().remove(dir);
    }

    /// Remove an allocated directory that was never used (best effort, only
    /// ever inside the temp root).
    pub fn discard(&self, dir: &Path) {
        self.release(dir);
        if let Ok(Some(root)) = self.root(false) {
            if dir.parent() == Some(root.as_path()) {
                let _ = fs::remove_dir_all(dir);
            }
        }
    }

    /// The canonical temp root after the safety checks. `Ok(None)` when it
    /// does not exist and `create` is false.
    fn root(&self, create: bool) -> AppResult<Option<PathBuf>> {
        let chosen = self.chosen.read().unwrap().clone();
        resolve_root(&chosen, create)
    }
}

/// Safety checks for a chosen directory; returns `<canonical>/rclone-atlas-temp`.
fn resolve_root(chosen: &Path, create: bool) -> AppResult<Option<PathBuf>> {
    {
        if !chosen.is_absolute() || chosen.parent().is_none() {
            return Err(AppError::TempFile(format!(
                "refusing to use {chosen:?} as the temp directory"
            )));
        }
        if !chosen.exists() {
            if !create {
                return Ok(None);
            }
            fs::create_dir_all(chosen)
                .map_err(|e| AppError::TempFile(format!("cannot create temp directory: {e}")))?;
        }
        let canon = fs::canonicalize(chosen)
            .map_err(|e| AppError::TempFile(format!("cannot resolve temp directory: {e}")))?;
        if !canon.is_dir() {
            return Err(AppError::TempFile(
                "temp location is not a directory".into(),
            ));
        }
        if canon.parent().is_none() {
            return Err(AppError::TempFile(
                "refusing to use a filesystem root as the temp directory".into(),
            ));
        }
        if let Some(home) = home_dir() {
            // `canon` is the home directory or one of its ancestors.
            if home.starts_with(&canon) {
                return Err(AppError::TempFile(
                    "refusing to use the home directory (or a parent of it) as the temp directory"
                        .into(),
                ));
            }
        }
        let sub = canon.join(TEMP_SUBDIR);
        match fs::symlink_metadata(&sub) {
            Ok(m) if m.is_dir() => {}
            Ok(_) => {
                return Err(AppError::TempFile(format!(
                    "{TEMP_SUBDIR} exists in the temp directory but is not a directory"
                )))
            }
            Err(_) if !create => return Ok(None),
            Err(_) => fs::create_dir(&sub)
                .map_err(|e| AppError::TempFile(format!("cannot create temp directory: {e}")))?,
        }
        Ok(Some(sub))
    }
}

/// Per-open directories are named by a UUID; nothing else is ours.
fn is_uuid_name(name: &std::ffi::OsStr) -> bool {
    name.to_str()
        .is_some_and(|n| uuid::Uuid::parse_str(n).is_ok())
}

fn home_dir() -> Option<PathBuf> {
    let h = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?;
    fs::canonicalize(h).ok()
}

fn walk_usage(dir: &Path, depth: usize, bytes: &mut u64, files: &mut u64) {
    if depth > MAX_DEPTH {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        let Ok(ft) = entry.file_type() else { continue };
        if depth == 0 && !(ft.is_dir() && is_uuid_name(&entry.file_name())) {
            continue;
        }
        if ft.is_dir() {
            walk_usage(&entry.path(), depth + 1, bytes, files);
        } else if ft.is_file() {
            *files += 1;
            *bytes += entry.metadata().map(|m| m.len()).unwrap_or(0);
        }
    }
}

/// Returns true when `dir` is empty afterwards.
fn clear_dir(
    dir: &Path,
    cutoff: Option<SystemTime>,
    protected: &HashSet<PathBuf>,
    depth: usize,
) -> bool {
    if depth > MAX_DEPTH {
        return false;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return false;
    };
    let mut empty = true;
    for entry in rd.flatten() {
        let path = entry.path();
        let Ok(ft) = entry.file_type() else {
            empty = false;
            continue;
        };
        if depth == 0 && !(ft.is_dir() && is_uuid_name(&entry.file_name())) {
            // Not one of ours: never touched.
            empty = false;
            continue;
        }
        if ft.is_dir() {
            if protected.contains(&path) {
                empty = false;
                continue;
            }
            // Judge the directory's age before emptying it changes its mtime.
            let old = is_old(&path, cutoff);
            let sub_empty = clear_dir(&path, cutoff, protected, depth + 1);
            // Symlinks are never followed (file_type does not resolve them).
            if sub_empty && old && fs::remove_dir(&path).is_ok() {
                continue;
            }
            empty = false;
        } else if is_old(&path, cutoff) && fs::remove_file(&path).is_ok() {
            // removed
        } else {
            empty = false;
        }
    }
    empty
}

fn is_old(path: &Path, cutoff: Option<SystemTime>) -> bool {
    let Some(cutoff) = cutoff else { return true };
    fs::symlink_metadata(path)
        .and_then(|m| m.modified())
        .map(|t| t < cutoff)
        .unwrap_or(false)
}
