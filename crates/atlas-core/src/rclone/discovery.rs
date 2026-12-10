//! Locating the rclone executable and probing its version and config path.
//!
//! Only the resolved binary is ever executed (argv, no shell). Config file
//! contents are never read; we only ask rclone *where* its config lives.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::process::{command, run_capture};
use crate::error::{AppError, AppResult};
use crate::models::RcloneInfo;

/// Minimum supported rclone version (major, minor, patch).
pub const MIN_VERSION: (u32, u32, u32) = (1, 60, 0);

const PROBE_TIMEOUT: Duration = Duration::from_secs(10);

/// Resolve the rclone executable: the custom path if given, else a PATH
/// lookup, else well-known install locations. Existence checks only.
pub fn resolve_executable(custom: Option<&str>) -> AppResult<PathBuf> {
    if let Some(custom) = custom.map(str::trim).filter(|s| !s.is_empty()) {
        let p = PathBuf::from(custom);
        return if p.is_file() {
            Ok(p)
        } else {
            Err(AppError::RcloneNotFound(format!(
                "the configured rclone path does not exist or is not a file: {custom}"
            )))
        };
    }
    let path_var = std::env::var_os("PATH").unwrap_or_default();
    if let Some(p) = search_dirs(std::env::split_paths(&path_var), &executable_names()) {
        return Ok(p);
    }
    let fallback = fallback_dirs(&|k| std::env::var_os(k));
    if let Some(p) = search_dirs(fallback.into_iter(), &executable_names()) {
        return Ok(p);
    }
    Err(AppError::RcloneNotFound(
        "rclone was not found on PATH or in common install locations".into(),
    ))
}

fn executable_names() -> Vec<&'static str> {
    if cfg!(windows) {
        vec!["rclone.exe"]
    } else {
        vec!["rclone"]
    }
}

fn search_dirs(dirs: impl Iterator<Item = PathBuf>, names: &[&str]) -> Option<PathBuf> {
    for dir in dirs {
        if dir.as_os_str().is_empty() {
            continue;
        }
        for name in names {
            let candidate = dir.join(name);
            if is_executable_file(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

fn is_executable_file(p: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(p) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// Well-known install directories outside PATH. GUI apps often start with a
/// minimal PATH (macOS, Windows shortcuts), so these matter in practice.
/// `env` is injectable for tests.
pub(crate) fn fallback_dirs(env: &dyn Fn(&str) -> Option<OsString>) -> Vec<PathBuf> {
    let mut v = Vec::new();
    let mut push = |base: Option<OsString>, rel: &[&str]| {
        if let Some(base) = base.filter(|b| !b.is_empty()) {
            let mut p = PathBuf::from(base);
            for r in rel {
                p.push(r);
            }
            v.push(p);
        }
    };
    if cfg!(windows) {
        push(env("LOCALAPPDATA"), &["Microsoft", "WinGet", "Links"]);
        push(env("USERPROFILE"), &["scoop", "shims"]);
        push(env("SCOOP"), &["shims"]);
        push(env("ProgramFiles"), &["rclone"]);
        push(env("ProgramFiles(x86)"), &["rclone"]);
        push(env("ChocolateyInstall"), &["bin"]);
    } else {
        push(env("HOME"), &[".local", "bin"]);
        for d in [
            "/usr/local/bin",
            "/opt/homebrew/bin",
            "/usr/bin",
            "/snap/bin",
        ] {
            push(Some(OsString::from(d)), &[]);
        }
    }
    v
}

/// Extract the version token from `rclone version` output
/// (`rclone v1.60.1-DEV` -> `v1.60.1-DEV`).
pub fn parse_version_output(out: &str) -> Option<String> {
    let first = out.lines().next()?.trim();
    let token = first.strip_prefix("rclone")?.trim();
    let token = token.split_whitespace().next()?;
    parse_semver(token)?;
    Some(token.to_string())
}

/// Parse `v1.60.1`, `1.60`, `v1.67.0-beta.123` into numbers.
pub fn parse_semver(v: &str) -> Option<(u32, u32, u32)> {
    let v = v.strip_prefix('v').unwrap_or(v);
    let end = v
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(v.len());
    let mut parts = v[..end].split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = match parts.next() {
        Some(p) if !p.is_empty() => p.parse().ok()?,
        _ => 0,
    };
    Some((major, minor, patch))
}

pub fn is_supported(version: &str) -> bool {
    parse_semver(version).is_some_and(|v| v >= MIN_VERSION)
}

/// Run `rclone version`.
pub async fn probe_version(exe: &Path) -> AppResult<RcloneInfo> {
    let mut cmd = command(exe);
    cmd.arg("version");
    let out = run_capture(cmd, PROBE_TIMEOUT).await?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let version = parse_version_output(&stdout).ok_or_else(|| {
        AppError::InvalidConfig(format!(
            "{} does not look like rclone (unrecognised `version` output)",
            exe.display()
        ))
    })?;
    Ok(RcloneInfo {
        executable: exe.to_string_lossy().into_owned(),
        supported: is_supported(&version),
        version,
    })
}

/// Parse `rclone config file` output: the path is the last non-empty line.
pub fn parse_config_file_output(out: &str) -> Option<String> {
    out.lines()
        .map(str::trim)
        .rfind(|l| !l.is_empty())
        .filter(|l| !l.ends_with(':'))
        .map(str::to_string)
}

/// Effective config path via `rclone config file` (honours `custom`).
pub async fn probe_config_path(exe: &Path, custom: Option<&str>) -> AppResult<Option<String>> {
    let mut cmd = command(exe);
    if let Some(c) = custom {
        cmd.arg("--config").arg(c);
    }
    cmd.args(["config", "file"]);
    let out = run_capture(cmd, PROBE_TIMEOUT).await?;
    Ok(parse_config_file_output(&String::from_utf8_lossy(
        &out.stdout,
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_versions() {
        assert_eq!(
            parse_version_output("rclone v1.60.1-DEV\n- os/version: ubuntu"),
            Some("v1.60.1-DEV".into())
        );
        assert_eq!(
            parse_version_output("rclone v1.68.2\n"),
            Some("v1.68.2".into())
        );
        assert_eq!(parse_version_output("not rclone"), None);
        assert_eq!(parse_version_output("rclone banana"), None);
        assert_eq!(parse_version_output(""), None);
        assert_eq!(
            parse_semver("v1.67.0-beta.7890.abc.master"),
            Some((1, 67, 0))
        );
        assert_eq!(parse_semver("1.60"), Some((1, 60, 0)));
    }

    #[test]
    fn supported_threshold() {
        assert!(is_supported("v1.60.0"));
        assert!(is_supported("v1.60.1-DEV"));
        assert!(is_supported("v2.0.0"));
        assert!(!is_supported("v1.59.9"));
        assert!(!is_supported("v0.99.1"));
        assert!(!is_supported("garbage"));
    }

    #[test]
    fn parses_config_file_output() {
        assert_eq!(
            parse_config_file_output(
                "Configuration file is stored at:\n/home/u/.config/rclone/rclone.conf\n"
            ),
            Some("/home/u/.config/rclone/rclone.conf".into())
        );
        assert_eq!(
            parse_config_file_output(
                "Configuration file doesn't exist, but rclone will use this path:\nC:\\Users\\u\\rclone.conf\n"
            ),
            Some("C:\\Users\\u\\rclone.conf".into())
        );
        assert_eq!(
            parse_config_file_output("Configuration file is stored at:\n"),
            None
        );
    }

    #[test]
    fn custom_path_must_exist() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("rclone-custom");
        assert!(matches!(
            resolve_executable(Some(f.to_str().unwrap())),
            Err(AppError::RcloneNotFound(_))
        ));
        std::fs::write(&f, "x").unwrap();
        assert_eq!(resolve_executable(Some(f.to_str().unwrap())).unwrap(), f);
    }

    #[cfg(unix)]
    #[test]
    fn search_requires_executable_bit() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("rclone");
        std::fs::write(&f, "x").unwrap();
        let dirs = || vec![dir.path().to_path_buf()].into_iter();
        assert_eq!(search_dirs(dirs(), &["rclone"]), None);
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(search_dirs(dirs(), &["rclone"]), Some(f));
    }

    #[test]
    fn fallback_dirs_use_environment() {
        let env = |k: &str| match k {
            "LOCALAPPDATA" => Some(OsString::from("/L")),
            "HOME" => Some(OsString::from("/H")),
            _ => None,
        };
        let dirs = fallback_dirs(&env);
        if cfg!(windows) {
            assert!(dirs.contains(
                &PathBuf::from("/L")
                    .join("Microsoft")
                    .join("WinGet")
                    .join("Links")
            ));
        } else {
            assert!(dirs.contains(&PathBuf::from("/H").join(".local").join("bin")));
        }
    }
}
