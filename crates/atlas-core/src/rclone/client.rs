//! Authenticated HTTP client for rclone's remote-control API, and the
//! [`RcloneApi`] implementation on top of it.
//!
//! One [`RcClient`] talks to exactly one daemon *instance*; job handles carry
//! that instance so a handle from a previous daemon is rejected instead of
//! being confused with a new job that reuses the same numeric id.

use std::path::Path;
use std::time::Duration;

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{json, Value};

use super::api::*;
use super::capabilities;
use crate::error::{AppError, AppResult};
use crate::models::*;
use crate::redact;

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);
const LIST_TIMEOUT: Duration = Duration::from_secs(120);
const PURGE_TIMEOUT: Duration = Duration::from_secs(300);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
const MAX_MESSAGE: usize = 600;

/// HTTP client for one rclone RC daemon.
///
/// Constructor: `RcClient::new(base_url, user, pass, instance)` where
/// `base_url` is e.g. `"http://127.0.0.1:5572"` (no trailing slash needed).
/// Also implements [`RcloneApi`].
pub struct RcClient {
    http: reqwest::Client,
    base_url: String,
    user: String,
    pass: String,
    instance: u64,
}

impl std::fmt::Debug for RcClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RcClient")
            .field("base_url", &self.base_url)
            .field("instance", &self.instance)
            .finish_non_exhaustive()
    }
}

impl RcClient {
    pub fn new(base_url: String, user: String, pass: String, instance: u64) -> Self {
        redact::register_secret(&user);
        redact::register_secret(&pass);
        let http = reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(CONNECT_TIMEOUT)
            .build()
            .expect("a plain HTTP client always builds");
        Self {
            http,
            base_url: base_url.trim_end_matches('/').to_string(),
            user,
            pass,
            instance,
        }
    }

    pub fn instance(&self) -> u64 {
        self.instance
    }

    /// POST `params` as JSON to `/<method>` with the default timeout and
    /// return the decoded JSON response.
    pub async fn call(&self, method: &str, params: Value) -> AppResult<Value> {
        self.call_with_timeout(method, params, DEFAULT_TIMEOUT)
            .await
    }

    pub async fn call_with_timeout(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> AppResult<Value> {
        let url = format!("{}/{}", self.base_url, method.trim_start_matches('/'));
        let resp = self
            .http
            .post(url)
            .basic_auth(&self.user, Some(&self.pass))
            .timeout(timeout)
            .json(&params)
            .send()
            .await
            .map_err(map_transport_error)?;
        let status = resp.status().as_u16();
        let body = resp.text().await.map_err(map_transport_error)?;
        if (200..300).contains(&status) {
            if body.trim().is_empty() {
                return Ok(Value::Null);
            }
            serde_json::from_str(&body).map_err(|_| {
                AppError::Internal("rclone returned a response that is not JSON".into())
            })
        } else {
            Err(map_rc_error(status, &body))
        }
    }

    fn check_instance(&self, job: RcJobHandle) -> AppResult<()> {
        if job.instance != self.instance {
            return Err(AppError::RcTerminated(
                "rclone was restarted; this job no longer exists".into(),
            ));
        }
        Ok(())
    }

    /// `type` (and, for trash detection, `use_trash`) of a configured remote.
    /// Everything else in the section (tokens, passwords) is dropped at once.
    async fn config_summary(&self, remote: &str) -> AppResult<(Option<String>, Option<bool>)> {
        validate_remote_name(remote)?;
        let mut v = self.call("config/get", json!({ "name": remote })).await?;
        let ty = v.get("type").and_then(Value::as_str).map(str::to_string);
        let use_trash = v
            .get("use_trash")
            .and_then(Value::as_str)
            .and_then(|s| match s {
                "true" => Some(true),
                "false" => Some(false),
                _ => None,
            });
        if let Some(obj) = v.as_object_mut() {
            obj.clear();
        }
        Ok((ty, use_trash))
    }
}

fn map_transport_error(e: reqwest::Error) -> AppError {
    let e = e.without_url();
    let msg = redact::redact(&e.to_string());
    if e.is_timeout() {
        AppError::Timeout(format!("rclone did not answer in time: {msg}"))
    } else if e.is_decode() {
        AppError::Internal(format!("unreadable rclone response: {msg}"))
    } else {
        // Connection refused/reset/closed: the daemon is down or going away.
        AppError::RcTerminated(format!("cannot reach the rclone process: {msg}"))
    }
}

fn truncate(mut s: String) -> String {
    if s.len() > MAX_MESSAGE {
        let mut cut = MAX_MESSAGE;
        while !s.is_char_boundary(cut) {
            cut -= 1;
        }
        s.truncate(cut);
        s.push('…');
    }
    s
}

/// Map an RC error response (`{error, status, input, path}`) to [`AppError`].
/// The `input` echo is never used: it may contain secrets.
pub(crate) fn map_rc_error(http_status: u16, body: &str) -> AppError {
    #[derive(Deserialize)]
    struct Body {
        #[serde(default)]
        error: String,
        #[serde(default)]
        status: Option<u16>,
    }
    let (message, status, structured) = match serde_json::from_str::<Body>(body) {
        Ok(b) if !b.error.is_empty() => (b.error, b.status.unwrap_or(http_status), true),
        // Raw fallback: never echo a JSON body (its `input` may hold secrets).
        _ if serde_json::from_str::<Value>(body).is_ok() => (
            format!("rclone error (HTTP {http_status})"),
            http_status,
            false,
        ),
        _ => (body.trim().to_string(), http_status, false),
    };
    if !structured && http_status == 401 {
        // The RC server itself (plain-text "Unauthorized") rejected our
        // credentials.
        return AppError::AuthFailed("rclone RC rejected our credentials".into());
    }
    let message = truncate(redact::redact(&message));
    let m = message.to_ascii_lowercase();
    let has = |needles: &[&str]| needles.iter().any(|n| m.contains(n));

    if status == 404
        || has(&[
            "not found",
            "no such file",
            "doesn't exist",
            "does not exist",
            "didn't find section in config file",
        ])
    {
        return AppError::NotFound(message);
    }
    if status == 429
        || has(&[
            "ratelimitexceeded",
            "rate limit",
            "too many requests",
            "userratelimitexceeded",
        ])
    {
        return AppError::RateLimited {
            message,
            retry_after_ms: None,
        };
    }
    if has(&[
        "not supported",
        "doesn't support",
        "does not support",
        "not implemented",
    ]) {
        return AppError::Unsupported(message);
    }
    if has(&[
        "no space left on device",
        "not enough space on the disk",
        "disk quota exceeded",
    ]) {
        return AppError::DiskFull(message);
    }
    if status == 403
        || has(&[
            "permission denied",
            "access is denied",
            "forbidden",
            "operation not permitted",
            "insufficient permission",
            "insufficientfilepermissions",
        ])
    {
        return AppError::PermissionDenied(message);
    }
    if status == 401
        || has(&[
            "invalid_grant",
            "unauthorized",
            "unauthenticated",
            "authentication failed",
            "couldn't fetch token",
            "cannot fetch token",
            "token expired",
            "invalid credentials",
            "autherror",
            "invalid_client",
            "login failed",
        ])
    {
        return AppError::AuthFailed(message);
    }
    if has(&["i/o timeout", "deadline exceeded", "timed out", "timeout"]) {
        return AppError::Timeout(message);
    }
    if has(&[
        "no such host",
        "connection refused",
        "connection reset",
        "network is unreachable",
        "tls handshake",
        "dial tcp",
        "temporary failure in name resolution",
    ]) {
        return AppError::RemoteUnavailable(message);
    }
    AppError::Rclone { status, message }
}

// ---------------------------------------------------------------------------
// Response parsing
// ---------------------------------------------------------------------------

/// Parse an RFC 3339 timestamp (as rclone emits) into epoch milliseconds.
/// rclone's "unknown time" (`0001-01-01T00:00:00Z`) yields `None`.
pub(crate) fn parse_rfc3339_ms(s: &str) -> Option<Timestamp> {
    let b = s.as_bytes();
    if b.len() < 20
        || b[4] != b'-'
        || b[7] != b'-'
        || !(b[10] == b'T' || b[10] == b't' || b[10] == b' ')
        || b[13] != b':'
        || b[16] != b':'
    {
        return None;
    }
    let num = |r: std::ops::Range<usize>| s.get(r)?.parse::<i64>().ok();
    let (y, mo, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
    let (h, mi, sec) = (num(11..13)?, num(14..16)?, num(17..19)?);
    if y <= 1 || !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || sec > 60
    {
        return None;
    }
    let mut i = 19;
    let mut millis = 0i64;
    if b[i] == b'.' {
        i += 1;
        let start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        let digits = &s[start..i];
        if digits.is_empty() {
            return None;
        }
        let first3: String = digits.chars().chain("00".chars()).take(3).collect();
        millis = first3.parse().ok()?;
    }
    let offset_secs = match b.get(i)? {
        b'Z' | b'z' if i + 1 == b.len() => 0,
        sign @ (b'+' | b'-') if b.len() == i + 6 && b[i + 3] == b':' => {
            let oh = num(i + 1..i + 3)?;
            let om = num(i + 4..i + 6)?;
            let v = oh * 3600 + om * 60;
            if *sign == b'+' {
                v
            } else {
                -v
            }
        }
        _ => return None,
    };
    let days = days_from_civil(y, mo, d);
    Some((days * 86_400 + h * 3600 + mi * 60 + sec - offset_secs) * 1000 + millis)
}

/// Days since 1970-01-01 for a proleptic Gregorian date.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct RcItem {
    #[serde(default)]
    name: String,
    #[serde(default)]
    path: String,
    #[serde(default = "minus_one")]
    size: i64,
    #[serde(default)]
    mod_time: Option<String>,
    #[serde(default)]
    is_dir: bool,
    #[serde(default)]
    mime_type: Option<String>,
    #[serde(rename = "ID", default)]
    id: Option<String>,
}

fn minus_one() -> i64 {
    -1
}

impl From<RcItem> for FileEntry {
    fn from(i: RcItem) -> Self {
        FileEntry {
            name: i.name,
            path: i.path,
            is_dir: i.is_dir,
            size: u64::try_from(i.size).ok(),
            mod_time: i.mod_time.as_deref().and_then(parse_rfc3339_ms),
            mime_type: i.mime_type.filter(|s| !s.is_empty()),
            provider_id: i.id.filter(|s| !s.is_empty()),
        }
    }
}

fn bad_response(what: &str) -> AppError {
    AppError::Internal(format!("unexpected rclone response for {what}"))
}

pub(crate) fn parse_list(v: Value) -> AppResult<Vec<FileEntry>> {
    #[derive(Deserialize)]
    struct R {
        #[serde(default)]
        list: Vec<RcItem>,
    }
    let r: R = serde_json::from_value(v).map_err(|_| bad_response("operations/list"))?;
    Ok(r.list.into_iter().map(FileEntry::from).collect())
}

pub(crate) fn parse_stat(v: Value) -> AppResult<Option<FileEntry>> {
    #[derive(Deserialize)]
    struct R {
        item: Option<RcItem>,
    }
    let r: R = serde_json::from_value(v).map_err(|_| bad_response("operations/stat"))?;
    Ok(r.item.map(FileEntry::from))
}

pub(crate) fn parse_job_status(v: Value) -> AppResult<RcJobStatus> {
    #[derive(Deserialize)]
    struct R {
        #[serde(default)]
        finished: bool,
        #[serde(default)]
        success: bool,
        #[serde(default)]
        error: String,
        #[serde(default)]
        duration: f64,
    }
    let r: R = serde_json::from_value(v).map_err(|_| bad_response("job/status"))?;
    Ok(RcJobStatus {
        finished: r.finished,
        success: r.success,
        error: (!r.error.is_empty()).then(|| truncate(redact::redact(&r.error))),
        duration_secs: r.duration,
    })
}

pub(crate) fn parse_group_stats(v: Value) -> AppResult<RcGroupStats> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct T {
        #[serde(default)]
        name: String,
        #[serde(default)]
        bytes: u64,
        #[serde(default = "minus_one")]
        size: i64,
        #[serde(default)]
        speed: f64,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct R {
        #[serde(default)]
        bytes: u64,
        #[serde(default)]
        total_bytes: u64,
        #[serde(default)]
        speed: f64,
        #[serde(default)]
        eta: Option<f64>,
        #[serde(default)]
        elapsed_time: f64,
        #[serde(default)]
        transfers: u64,
        #[serde(default)]
        total_transfers: u64,
        #[serde(default)]
        errors: u64,
        #[serde(default)]
        last_error: Option<String>,
        #[serde(default)]
        transferring: Vec<T>,
    }
    let r: R = serde_json::from_value(v).map_err(|_| bad_response("core/stats"))?;
    Ok(RcGroupStats {
        bytes: r.bytes,
        total_bytes: (r.total_bytes > 0).then_some(r.total_bytes),
        speed: r.speed,
        eta_secs: r.eta,
        elapsed_secs: r.elapsed_time,
        transfers: r.transfers,
        total_transfers: (r.total_transfers > 0).then_some(r.total_transfers),
        errors: r.errors,
        last_error: r
            .last_error
            .filter(|s| !s.is_empty())
            .map(|s| truncate(redact::redact(&s))),
        transferring: r
            .transferring
            .into_iter()
            .map(|t| RcTransferring {
                name: t.name,
                bytes: t.bytes,
                size: u64::try_from(t.size).ok(),
                speed: t.speed,
            })
            .collect(),
    })
}

// ---------------------------------------------------------------------------
// Request building
// ---------------------------------------------------------------------------

/// (`fs`, `remote`) addressing a *file or directory entry* on `ep`:
/// remote → (`name:`, path); local → (parent dir, final component).
fn entry_addr(ep: &Endpoint) -> AppResult<(String, String)> {
    match ep {
        Endpoint::Remote { location } => {
            location.clone().validated()?;
            Ok((location.fs(), location.path.clone()))
        }
        Endpoint::Local { path } => {
            let p = absolute_local(path)?;
            let name = p
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or_else(|| AppError::InvalidInput(format!("invalid local path: {path}")))?;
            let parent = p
                .parent()
                .and_then(|d| d.to_str())
                .ok_or_else(|| AppError::InvalidInput(format!("invalid local path: {path}")))?;
            Ok((parent.to_string(), name.to_string()))
        }
    }
}

/// `fs` string for a directory: `name:path` or the absolute local path.
fn dir_fs(ep: &Endpoint) -> AppResult<String> {
    match ep {
        Endpoint::Remote { location } => {
            location.clone().validated()?;
            Ok(format!("{}:{}", location.remote, location.path))
        }
        Endpoint::Local { path } => {
            absolute_local(path)?;
            Ok(path.clone())
        }
    }
}

/// Local paths must be absolute so they can never be parsed by rclone as a
/// `remote:path` or resolved against an unexpected working directory.
fn absolute_local(path: &str) -> AppResult<&Path> {
    let p = Path::new(path);
    if path.is_empty() || !p.is_absolute() {
        return Err(AppError::InvalidInput(format!(
            "local path must be absolute: {path:?}"
        )));
    }
    Ok(p)
}

pub(crate) fn job_request(op: &JobOp, group: &str) -> AppResult<(&'static str, Value)> {
    if group.is_empty() {
        return Err(AppError::InvalidInput("empty stats group".into()));
    }
    let (method, mut params) = match op {
        JobOp::CopyFile { src, dst } | JobOp::MoveFile { src, dst } => {
            if matches!(op, JobOp::MoveFile { .. }) {
                require_movable_source(src)?;
            }
            let (src_fs, src_remote) = entry_addr(src)?;
            let (dst_fs, dst_remote) = entry_addr(dst)?;
            let method = if matches!(op, JobOp::CopyFile { .. }) {
                "operations/copyfile"
            } else {
                "operations/movefile"
            };
            (
                method,
                json!({"srcFs": src_fs, "srcRemote": src_remote, "dstFs": dst_fs, "dstRemote": dst_remote}),
            )
        }
        JobOp::CopyDir { src, dst } => (
            "sync/copy",
            json!({"srcFs": dir_fs(src)?, "dstFs": dir_fs(dst)?, "createEmptySrcDirs": true}),
        ),
        JobOp::MoveDir { src, dst } => {
            require_movable_source(src)?;
            (
                "sync/move",
                json!({"srcFs": dir_fs(src)?, "dstFs": dir_fs(dst)?,
                   "createEmptySrcDirs": true, "deleteEmptySrcDirs": true}),
            )
        }
    };
    let obj = params.as_object_mut().expect("object literal");
    obj.insert("_async".into(), json!(true));
    obj.insert("_group".into(), json!(group));
    Ok((method, params))
}

/// A move deletes its source: refuse a remote root or a local filesystem root.
fn require_movable_source(src: &Endpoint) -> AppResult<()> {
    match src {
        Endpoint::Remote { location } => require_non_root(location, "move"),
        Endpoint::Local { path } => {
            if absolute_local(path)?.parent().is_none() {
                Err(AppError::InvalidInput(
                    "refusing to move a local filesystem root".into(),
                ))
            } else {
                Ok(())
            }
        }
    }
}

fn require_non_root(loc: &RemotePath, what: &str) -> AppResult<()> {
    if loc.is_root() {
        Err(AppError::InvalidInput(format!(
            "refusing to {what} the root of remote {}",
            loc.remote
        )))
    } else {
        Ok(())
    }
}

fn require_group(group: &str) -> AppResult<()> {
    if group.is_empty() {
        return Err(AppError::InvalidInput("empty stats group".into()));
    }
    Ok(())
}

fn fs_args(loc: &RemotePath) -> AppResult<Value> {
    let loc = loc.clone().validated()?;
    Ok(json!({"fs": loc.fs(), "remote": loc.path}))
}

#[async_trait]
impl RcloneApi for RcClient {
    async fn list_remotes(&self) -> AppResult<Vec<RemoteSummary>> {
        let v = self.call("config/listremotes", json!({})).await?;
        let names: Vec<String> = v
            .get("remotes")
            .and_then(|r| serde_json::from_value(r.clone()).ok())
            .ok_or_else(|| bad_response("config/listremotes"))?;
        let mut out = Vec::with_capacity(names.len());
        for name in names {
            // A remote that can't be described is still listed (type unknown).
            let backend_type = match self.config_summary(&name).await {
                Ok((ty, _)) => ty,
                Err(AppError::RcTerminated(m)) => return Err(AppError::RcTerminated(m)),
                Err(_) => None,
            };
            out.push(RemoteSummary { name, backend_type });
        }
        Ok(out)
    }

    async fn fs_info(&self, remote: &str) -> AppResult<RemoteCapabilities> {
        validate_remote_name(remote)?;
        let v = self
            .call("operations/fsinfo", json!({"fs": format!("{remote}:")}))
            .await?;
        let uses_trash = match self.config_summary(remote).await {
            Ok((Some(ty), opt)) => capabilities::uses_trash(&ty, opt),
            _ => None,
        };
        capabilities::parse_fsinfo(v, uses_trash).map_err(|_| bad_response("operations/fsinfo"))
    }

    async fn list_dir(&self, dir: &RemotePath) -> AppResult<Vec<FileEntry>> {
        let mut params = fs_args(dir)?;
        params["opt"] =
            json!({"recurse": false, "noModTime": false, "noMimeType": false, "showHash": false});
        let mut entries = parse_list(
            self.call_with_timeout("operations/list", params, LIST_TIMEOUT)
                .await?,
        )?;
        // Compose canonical full paths ourselves: rclone's `Path` is not
        // reliably remote-relative across versions/backends.
        for e in &mut entries {
            e.path = if dir.is_root() {
                e.name.clone()
            } else {
                format!("{}/{}", dir.path, e.name)
            };
        }
        Ok(entries)
    }

    async fn stat(&self, location: &RemotePath) -> AppResult<Option<FileEntry>> {
        let mut item = parse_stat(self.call("operations/stat", fs_args(location)?).await?)?;
        if let Some(e) = &mut item {
            e.path = location.path.clone();
        }
        Ok(item)
    }

    async fn mkdir(&self, location: &RemotePath) -> AppResult<()> {
        require_non_root(location, "create a directory at")?;
        self.call("operations/mkdir", fs_args(location)?).await?;
        Ok(())
    }

    async fn delete_file(&self, location: &RemotePath) -> AppResult<()> {
        require_non_root(location, "delete a file at")?;
        self.call("operations/deletefile", fs_args(location)?)
            .await?;
        Ok(())
    }

    async fn purge(&self, location: &RemotePath) -> AppResult<()> {
        require_non_root(location, "purge")?;
        self.call_with_timeout("operations/purge", fs_args(location)?, PURGE_TIMEOUT)
            .await?;
        Ok(())
    }

    async fn start_job(&self, op: JobOp, group: &str) -> AppResult<RcJobHandle> {
        let (method, params) = job_request(&op, group)?;
        let v = self.call(method, params).await?;
        let jobid = v
            .get("jobid")
            .and_then(Value::as_i64)
            .ok_or_else(|| bad_response(method))?;
        Ok(RcJobHandle {
            instance: self.instance,
            jobid,
        })
    }

    async fn job_status(&self, job: RcJobHandle) -> AppResult<RcJobStatus> {
        self.check_instance(job)?;
        parse_job_status(self.call("job/status", json!({"jobid": job.jobid})).await?)
    }

    async fn stop_job(&self, job: RcJobHandle) -> AppResult<()> {
        self.check_instance(job)?;
        self.call("job/stop", json!({"jobid": job.jobid})).await?;
        Ok(())
    }

    async fn group_stats(&self, group: &str) -> AppResult<RcGroupStats> {
        require_group(group)?;
        parse_group_stats(self.call("core/stats", json!({"group": group})).await?)
    }

    async fn delete_group_stats(&self, group: &str) -> AppResult<()> {
        require_group(group)?;
        self.call("core/stats-delete", json!({"group": group}))
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// Minimal HTTP/1.1 server: replies to each request with the next canned
    /// `(status, body)` and records `(path, authorization header, body)`.
    struct Mock {
        base: String,
        seen: Arc<Mutex<Vec<(String, String, Value)>>>,
    }

    async fn mock(replies: Vec<(u16, &'static str)>) -> Mock {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let seen2 = seen.clone();
        tokio::spawn(async move {
            let mut replies = replies.into_iter();
            while let Ok((mut s, _)) = listener.accept().await {
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                let (head, body) = loop {
                    let n = s.read(&mut chunk).await.unwrap_or(0);
                    if n == 0 {
                        break (String::new(), Vec::new());
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&buf[..p]).to_string();
                        let len = head
                            .lines()
                            .find_map(|l| {
                                l.to_ascii_lowercase()
                                    .strip_prefix("content-length:")
                                    .map(|v| v.trim().parse::<usize>().unwrap())
                            })
                            .unwrap_or(0);
                        while buf.len() < p + 4 + len {
                            let n = s.read(&mut chunk).await.unwrap();
                            buf.extend_from_slice(&chunk[..n]);
                        }
                        break (head, buf[p + 4..p + 4 + len].to_vec());
                    }
                };
                let path = head
                    .lines()
                    .next()
                    .unwrap_or("")
                    .split(' ')
                    .nth(1)
                    .unwrap_or("")
                    .to_string();
                let auth = head
                    .lines()
                    .find(|l| l.to_ascii_lowercase().starts_with("authorization:"))
                    .unwrap_or("")
                    .to_string();
                let json: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                seen2.lock().unwrap().push((path, auth, json));
                let (status, reply) = replies.next().unwrap_or((500, "{}"));
                let resp = format!(
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                    reply.len()
                );
                let _ = s.write_all(resp.as_bytes()).await;
            }
        });
        Mock { base, seen }
    }

    fn client(m: &Mock) -> RcClient {
        RcClient::new(m.base.clone(), "usr".into(), "pw-12345".into(), 7)
    }

    fn rp(remote: &str, path: &str) -> RemotePath {
        RemotePath::new(remote, path).unwrap()
    }

    #[test]
    fn rfc3339() {
        assert_eq!(parse_rfc3339_ms("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(
            parse_rfc3339_ms("2026-12-10T14:53:13.237093442Z"),
            Some(1_796_914_393_237)
        );
        assert_eq!(
            parse_rfc3339_ms("2026-12-10T16:53:13.5+02:00"),
            Some(1_796_914_393_500)
        );
        assert_eq!(
            parse_rfc3339_ms("2000-02-29T00:00:00Z"),
            Some(951_782_400_000)
        );
        assert_eq!(parse_rfc3339_ms("1969-12-31T23:59:59Z"), Some(-1000));
        assert_eq!(parse_rfc3339_ms("0001-01-01T00:00:00Z"), None);
        assert_eq!(parse_rfc3339_ms("garbage"), None);
        assert_eq!(parse_rfc3339_ms("2026-13-10T14:53:13Z"), None);
    }

    #[test]
    fn parses_list_and_stat_fixtures() {
        // Shapes from https://rclone.org/rc/#operations-list and -stat, verified on 1.60.
        let list = json!({"list": [
            {"Path": "dir/b.txt", "Name": "b.txt", "Size": 6, "MimeType": "text/plain; charset=utf-8",
             "ModTime": "2026-12-10T14:53:13.237093442Z", "IsDir": false, "ID": "abc"},
            {"Path": "dir/sub", "Name": "sub", "Size": -1, "MimeType": "inode/directory",
             "ModTime": "0001-01-01T00:00:00Z", "IsDir": true}
        ]});
        let e = parse_list(list).unwrap();
        assert_eq!(e.len(), 2);
        assert_eq!(e[0].size, Some(6));
        assert_eq!(e[0].mod_time, Some(1_796_914_393_237));
        assert_eq!(e[0].provider_id.as_deref(), Some("abc"));
        assert_eq!(e[0].path, "dir/b.txt");
        assert!(e[1].is_dir && e[1].size.is_none() && e[1].mod_time.is_none());
        assert_eq!(parse_stat(json!({"item": null})).unwrap(), None);
        let s = parse_stat(json!({"item": {"Path":"a","Name":"a","Size":0,"IsDir":false}}))
            .unwrap()
            .unwrap();
        assert_eq!(s.size, Some(0));
    }

    #[test]
    fn parses_stats_and_job_fixtures() {
        let stats = json!({
            "bytes": 12, "checks": 0, "deletedDirs": 0, "deletes": 0, "elapsedTime": 0.5,
            "errors": 1, "eta": null, "fatalError": false, "lastError": "boom token=abc123",
            "renames": 0, "retryError": false, "speed": 2.5, "totalBytes": 100,
            "totalChecks": 0, "totalTransfers": 2, "transferTime": 0, "transfers": 1,
            "transferring": [{"name": "a.bin", "size": 100, "bytes": 12, "percentage": 12,
                              "speed": 2.5, "speedAvg": 2.0, "eta": 30, "group": "g"},
                             {"name": "s", "size": -1, "bytes": 3, "speed": 0}]
        });
        let s = parse_group_stats(stats).unwrap();
        assert_eq!(
            (s.bytes, s.total_bytes, s.transfers, s.total_transfers),
            (12, Some(100), 1, Some(2))
        );
        assert_eq!(s.eta_secs, None);
        assert!(!s.last_error.as_deref().unwrap().contains("abc123"));
        assert_eq!(s.transferring[0].size, Some(100));
        assert_eq!(s.transferring[1].size, None);
        let empty =
            parse_group_stats(json!({"bytes":0,"totalBytes":0,"totalTransfers":0,"eta":null}))
                .unwrap();
        assert_eq!((empty.total_bytes, empty.total_transfers), (None, None));

        let j = parse_job_status(
            json!({"duration": 1.5, "endTime": "x", "error": "", "finished": true,
            "group": "job/1", "id": 1, "output": {}, "startTime": "x", "success": true}),
        )
        .unwrap();
        assert!(j.finished && j.success && j.error.is_none() && j.duration_secs == 1.5);
        let j = parse_job_status(
            json!({"finished": true, "success": false, "error": "boom password=hunter2"}),
        )
        .unwrap();
        assert!(!j.error.unwrap().contains("hunter2"));
    }

    #[test]
    fn maps_errors() {
        let body = |msg: &str, status: u16| {
            json!({"error": msg, "status": status, "path": "p", "input": {"token": "SECRET-INPUT"}})
                .to_string()
        };
        let m = |msg: &str, status: u16| map_rc_error(status, &body(msg, status));
        assert!(matches!(
            m("error in ListJSON: directory not found", 404),
            AppError::NotFound(_)
        ));
        assert!(matches!(m("object not found", 404), AppError::NotFound(_)));
        assert!(matches!(m("job not found", 500), AppError::NotFound(_)));
        assert!(matches!(
            m("didn't find section in config file", 500),
            AppError::NotFound(_)
        ));
        assert!(matches!(
            m("open /x: permission denied", 500),
            AppError::PermissionDenied(_)
        ));
        assert!(matches!(
            m("googleapi: Error 403: Forbidden", 500),
            AppError::PermissionDenied(_)
        ));
        assert!(matches!(
            m(
                "googleapi: Error 403: Rate Limit Exceeded, rateLimitExceeded",
                500
            ),
            AppError::RateLimited { .. }
        ));
        assert!(matches!(
            m("too many requests", 429),
            AppError::RateLimited { .. }
        ));
        assert!(matches!(
            m(
                "oauth2: cannot fetch token: 400 Bad Request: invalid_grant",
                500
            ),
            AppError::AuthFailed(_)
        ));
        assert!(matches!(
            m("401 Unauthorized", 500),
            AppError::AuthFailed(_)
        ));
        assert!(matches!(
            m(
                "can't copy - source file is being updated / not supported",
                500
            ),
            AppError::Unsupported(_)
        ));
        assert!(matches!(
            m("can't purge: Purge not supported", 500),
            AppError::Unsupported(_)
        ));
        assert!(matches!(
            m("write /x: no space left on device", 500),
            AppError::DiskFull(_)
        ));
        assert!(matches!(
            m("dial tcp: lookup x: no such host", 500),
            AppError::RemoteUnavailable(_)
        ));
        assert!(matches!(
            m("read tcp: i/o timeout", 500),
            AppError::Timeout(_)
        ));
        assert!(matches!(
            m("something odd", 500),
            AppError::Rclone { status: 500, .. }
        ));
        // Plain-text 401 from the RC server itself is an auth failure.
        assert!(matches!(
            map_rc_error(401, "Unauthorized\n"),
            AppError::AuthFailed(_)
        ));
        // A JSON body without `error` is never echoed.
        let e = map_rc_error(500, r#"{"input":{"pass":"SECRET-INPUT"}}"#);
        assert!(!format!("{e:?}").contains("SECRET-INPUT"));
        // The `input` echo never leaks, even into unclassified errors.
        let e = m("something odd", 500);
        assert!(!format!("{e:?}").contains("SECRET-INPUT"));
        // Non-JSON bodies still map.
        assert!(matches!(
            map_rc_error(404, "404 page not found"),
            AppError::NotFound(_)
        ));
    }

    #[test]
    fn error_messages_are_redacted() {
        redact::register_secret("registered-rc-secret");
        let e = map_rc_error(
            500,
            r#"{"error":"bad registered-rc-secret and password=hunter2","status":500}"#,
        );
        let s = format!("{e}");
        assert!(
            !s.contains("registered-rc-secret") && !s.contains("hunter2"),
            "{s}"
        );
    }

    #[test]
    fn builds_job_requests() {
        let local = |p: &str| Endpoint::Local { path: p.into() };
        let remote = |r: &str, p: &str| Endpoint::Remote { location: rp(r, p) };
        let (m, p) = job_request(
            &JobOp::CopyFile {
                src: local("/tmp/a/b.txt"),
                dst: remote("gd", "x/y.txt"),
            },
            "g1",
        )
        .unwrap();
        assert_eq!(m, "operations/copyfile");
        assert_eq!(
            p,
            json!({"srcFs": "/tmp/a", "srcRemote": "b.txt", "dstFs": "gd:", "dstRemote": "x/y.txt", "_async": true, "_group": "g1"})
        );
        let (m, p) = job_request(
            &JobOp::MoveFile {
                src: remote("gd", "x/y.txt"),
                dst: local("/tmp/z.txt"),
            },
            "g",
        )
        .unwrap();
        assert_eq!(m, "operations/movefile");
        assert_eq!(p["srcFs"], "gd:");
        assert_eq!(p["srcRemote"], "x/y.txt");
        assert_eq!(p["dstFs"], "/tmp");
        assert_eq!(p["dstRemote"], "z.txt");
        let (m, p) = job_request(
            &JobOp::CopyDir {
                src: remote("a", "d"),
                dst: local("/tmp/out"),
            },
            "g",
        )
        .unwrap();
        assert_eq!(m, "sync/copy");
        assert_eq!(
            p,
            json!({"srcFs": "a:d", "dstFs": "/tmp/out", "createEmptySrcDirs": true, "_async": true, "_group": "g"})
        );
        let (m, p) = job_request(
            &JobOp::MoveDir {
                src: remote("a", "d"),
                dst: remote("b", "x"),
            },
            "g",
        )
        .unwrap();
        assert_eq!(m, "sync/move");
        assert_eq!(p["srcFs"], "a:d");
        assert_eq!(p["dstFs"], "b:x");
        assert_eq!(p["deleteEmptySrcDirs"], true);
        // moving a remote root or a local filesystem root is refused
        assert!(job_request(
            &JobOp::MoveDir {
                src: remote("a", ""),
                dst: remote("b", "x")
            },
            "g"
        )
        .is_err());
        assert!(job_request(
            &JobOp::MoveDir {
                src: local("/"),
                dst: remote("b", "x")
            },
            "g"
        )
        .is_err());
        assert!(job_request(
            &JobOp::MoveFile {
                src: local("/"),
                dst: remote("b", "x")
            },
            "g"
        )
        .is_err());
        assert!(job_request(
            &JobOp::MoveFile {
                src: remote("a", ""),
                dst: remote("b", "x")
            },
            "g"
        )
        .is_err());
        // relative / empty local paths and empty groups are refused
        assert!(job_request(
            &JobOp::CopyDir {
                src: local("rel/dir"),
                dst: remote("b", "x")
            },
            "g"
        )
        .is_err());
        assert!(job_request(
            &JobOp::CopyDir {
                src: local("gd:evil"),
                dst: remote("b", "x")
            },
            "g"
        )
        .is_err());
        assert!(job_request(
            &JobOp::CopyDir {
                src: remote("a", "d"),
                dst: remote("b", "x")
            },
            ""
        )
        .is_err());
    }

    #[tokio::test]
    async fn purge_refuses_root_without_any_request() {
        // Nothing listens here: reaching the network would yield RcTerminated.
        let c = RcClient::new("http://127.0.0.1:9".into(), "u".into(), "pppp".into(), 1);
        let e = c.purge(&RemotePath::root("gd").unwrap()).await.unwrap_err();
        assert!(matches!(e, AppError::InvalidInput(_)), "{e:?}");
        assert!(matches!(
            c.delete_file(&RemotePath::root("gd").unwrap()).await,
            Err(AppError::InvalidInput(_))
        ));
        assert!(matches!(
            c.mkdir(&RemotePath::root("gd").unwrap()).await,
            Err(AppError::InvalidInput(_))
        ));
    }

    #[tokio::test]
    async fn stale_instance_is_rejected_before_any_request() {
        let c = RcClient::new("http://127.0.0.1:9".into(), "u".into(), "pppp".into(), 2);
        let stale = RcJobHandle {
            instance: 1,
            jobid: 5,
        };
        for r in [
            c.job_status(stale).await.map(|_| ()),
            c.stop_job(stale).await,
        ] {
            match r {
                Err(AppError::RcTerminated(m)) => assert!(m.contains("restarted"), "{m}"),
                other => panic!("{other:?}"),
            }
        }
    }

    #[tokio::test]
    async fn connection_refused_is_rc_terminated() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        drop(l);
        let c = RcClient::new(
            format!("http://127.0.0.1:{port}"),
            "u".into(),
            "pppp".into(),
            1,
        );
        let e = c.call("rc/noop", json!({})).await.unwrap_err();
        assert!(matches!(e, AppError::RcTerminated(_)), "{e:?}");
        assert!(
            !e.to_string().contains(&port.to_string()),
            "URL leaked: {e}"
        );
    }

    #[tokio::test]
    async fn list_dir_request_and_response() {
        let m = mock(vec![(200, r#"{"list":[{"Path":"d/a","Name":"a","Size":3,"IsDir":false,"ModTime":"2026-12-10T14:53:13Z"}]}"#)]).await;
        let c = client(&m);
        let entries = c.list_dir(&rp("gd", "d")).await.unwrap();
        assert_eq!(entries[0].name, "a");
        let seen = m.seen.lock().unwrap();
        let (path, auth, body) = &seen[0];
        assert_eq!(path, "/operations/list");
        assert!(auth.to_ascii_lowercase().contains("basic"), "{auth}");
        assert_eq!(
            *body,
            json!({"fs": "gd:", "remote": "d", "opt": {"recurse": false, "noModTime": false, "noMimeType": false, "showHash": false}})
        );
    }

    #[tokio::test]
    async fn list_remotes_keeps_only_type() {
        let m = mock(vec![
            (200, r#"{"remotes":["gd","loc"]}"#),
            (200, r#"{"type":"drive","token":"{\"access_token\":\"SECRET-TOKEN\"}","client_secret":"SECRET2"}"#),
            (500, r#"{"error":"didn't find section in config file","status":500}"#),
        ])
        .await;
        let r = client(&m).list_remotes().await.unwrap();
        assert_eq!(
            r,
            vec![
                RemoteSummary {
                    name: "gd".into(),
                    backend_type: Some("drive".into())
                },
                RemoteSummary {
                    name: "loc".into(),
                    backend_type: None
                },
            ]
        );
        let dbg = format!("{r:?}");
        assert!(!dbg.contains("SECRET"));
    }

    #[tokio::test]
    async fn start_job_returns_current_instance() {
        let m = mock(vec![(200, r#"{"jobid": 42}"#)]).await;
        let c = client(&m);
        let h = c
            .start_job(
                JobOp::CopyDir {
                    src: Endpoint::Remote {
                        location: rp("a", "d"),
                    },
                    dst: Endpoint::Remote {
                        location: rp("b", "d"),
                    },
                },
                "grp",
            )
            .await
            .unwrap();
        assert_eq!(
            h,
            RcJobHandle {
                instance: 7,
                jobid: 42
            }
        );
        let seen = m.seen.lock().unwrap();
        assert_eq!(seen[0].0, "/sync/copy");
        assert_eq!(seen[0].2["_async"], true);
        assert_eq!(seen[0].2["_group"], "grp");
    }

    #[tokio::test]
    async fn stat_null_item_is_none_and_errors_map() {
        let m = mock(vec![
            (200, r#"{"item":null}"#),
            (404, r#"{"error":"directory not found","status":404,"input":{},"path":"operations/list"}"#),
        ])
        .await;
        let c = client(&m);
        assert_eq!(c.stat(&rp("gd", "nope")).await.unwrap(), None);
        assert!(matches!(
            c.list_dir(&rp("gd", "nope")).await,
            Err(AppError::NotFound(_))
        ));
    }

    #[tokio::test]
    async fn fs_info_derives_trash_from_backend() {
        let m = mock(vec![
            (
                200,
                r#"{"Features":{"Copy":true,"Purge":true},"Hashes":["md5"],"Precision":1000000}"#,
            ),
            (
                200,
                r#"{"type":"drive","use_trash":"false","token":"SECRET"}"#,
            ),
        ])
        .await;
        let caps = client(&m).fs_info("gd").await.unwrap();
        assert_eq!(caps.uses_trash, Some(false));
        assert!(caps.server_side_copy && caps.purge);
    }
}
