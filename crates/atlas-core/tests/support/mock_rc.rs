//! A scriptable mock of rclone's remote-control (RC) HTTP server.
//!
//! Entry `Path`s are relative to the listed directory, as in real rclone.
//! Hand-rolled HTTP/1.1 on `127.0.0.1:0` (no extra dependencies). It checks
//! Basic auth, records every request, and serves responses whose shapes were
//! verified against a real `rclone rcd` v1.60.1 (see docs/RCLONE_RC_NOTES.md).
//! Tests can override any method with [`Reply`] values (errors, slow
//! responses, hangs, abrupt connection close) and kill the "daemon".

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;

pub const MOCK_USER: &str = "mock-user-Xk3";
pub const MOCK_PASS: &str = "mock-pass-9fQ-secret";

/// What the mock should do for a request.
#[derive(Debug, Clone)]
pub enum Reply {
    /// HTTP status and JSON body.
    Json(u16, Value),
    /// rclone-style error body `{error, input, path, status}`; `input` is the
    /// request body echoed back (as real rclone does).
    RcError(u16, String),
    /// Wait, then behave as the inner reply.
    Delay(Duration, Box<Reply>),
    /// Accept the request and never answer (until the mock is killed).
    Hang,
    /// Close the connection without writing anything (process death).
    Close,
    /// Write these raw bytes (e.g. a truncated/invalid response) and close.
    Raw(Vec<u8>),
}

#[derive(Debug, Clone)]
pub struct Recorded {
    pub path: String,
    pub body: Value,
    pub authorized: bool,
}

#[derive(Default)]
struct State {
    remotes: Vec<(String, String)>,
    /// (fs, remote) -> entries returned by operations/list.
    listings: HashMap<(String, String), Vec<Value>>,
    /// (fs, remote) -> item returned by operations/stat.
    items: HashMap<(String, String), Value>,
    group_stats: HashMap<String, Value>,
    jobs: HashMap<i64, Value>,
    next_job: i64,
    sticky: HashMap<String, Reply>,
    queued: HashMap<String, VecDeque<Reply>>,
    recorded: Vec<Recorded>,
}

pub struct MockRc {
    addr: std::net::SocketAddr,
    state: Arc<Mutex<State>>,
    kill: watch::Sender<bool>,
    pub auth_failures: Arc<AtomicU64>,
}

impl MockRc {
    pub async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let state = Arc::new(Mutex::new(State {
            next_job: 1,
            ..Default::default()
        }));
        let (kill, kill_rx) = watch::channel(false);
        let auth_failures = Arc::new(AtomicU64::new(0));
        let (st, af) = (state.clone(), auth_failures.clone());
        let mut krx = kill_rx.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = krx.changed() => break, // drops the listener: port closed
                    acc = listener.accept() => {
                        let Ok((sock, _)) = acc else { continue };
                        tokio::spawn(serve(sock, st.clone(), af.clone(), kill_rx.clone()));
                    }
                }
            }
        });
        Self {
            addr,
            state,
            kill,
            auth_failures,
        }
    }

    pub fn port(&self) -> u16 {
        self.addr.port()
    }
    pub fn base_url(&self) -> String {
        format!("http://{}", self.addr)
    }
    pub fn user(&self) -> &'static str {
        MOCK_USER
    }
    pub fn pass(&self) -> &'static str {
        MOCK_PASS
    }

    // ---- fixtures -------------------------------------------------------

    pub fn add_remote(&self, name: &str, backend_type: &str) {
        self.state
            .lock()
            .unwrap()
            .remotes
            .push((name.into(), backend_type.into()));
    }

    /// Entries returned by `operations/list` for `fs` (e.g. `"gd:"`) and
    /// `remote` (the path inside it). Unregistered listings answer 404
    /// "directory not found", like rclone.
    pub fn set_listing(&self, fs: &str, remote: &str, entries: Vec<Value>) {
        self.state
            .lock()
            .unwrap()
            .listings
            .insert((fs.into(), remote.into()), entries);
    }

    pub fn set_item(&self, fs: &str, remote: &str, item: Value) {
        self.state
            .lock()
            .unwrap()
            .items
            .insert((fs.into(), remote.into()), item);
    }

    pub fn set_group_stats(&self, group: &str, stats: Value) {
        self.state
            .lock()
            .unwrap()
            .group_stats
            .insert(group.into(), stats);
    }

    /// Mark a job finished (`success=false` carries `error`).
    pub fn finish_job(&self, jobid: i64, success: bool, error: &str) {
        let mut s = self.state.lock().unwrap();
        if let Some(j) = s.jobs.get_mut(&jobid) {
            j["finished"] = json!(true);
            j["success"] = json!(success);
            j["error"] = json!(error);
            j["duration"] = json!(1.5);
        }
    }

    // ---- scripting ------------------------------------------------------

    /// Always answer `method` with `reply` (until [`clear_script`]).
    pub fn on(&self, method: &str, reply: Reply) {
        self.state
            .lock()
            .unwrap()
            .sticky
            .insert(method.into(), reply);
    }

    /// Answer the next calls to `method` with these replies in order, then
    /// fall back to the default behaviour.
    pub fn on_next(&self, method: &str, replies: Vec<Reply>) {
        self.state
            .lock()
            .unwrap()
            .queued
            .insert(method.into(), replies.into());
    }

    pub fn clear_script(&self) {
        let mut s = self.state.lock().unwrap();
        s.sticky.clear();
        s.queued.clear();
    }

    /// Simulate the daemon dying: stop listening and drop every connection.
    pub fn kill(&self) {
        let _ = self.kill.send(true);
    }

    // ---- inspection -----------------------------------------------------

    pub fn requests(&self) -> Vec<Recorded> {
        self.state.lock().unwrap().recorded.clone()
    }

    pub fn requests_to(&self, path: &str) -> Vec<Recorded> {
        self.requests()
            .into_iter()
            .filter(|r| r.path == path)
            .collect()
    }
}

// ---- HTTP plumbing --------------------------------------------------------

struct Request {
    method: String,
    path: String,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

async fn read_request(sock: &mut TcpStream) -> Option<Request> {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    let head_end = loop {
        let n = sock.read(&mut tmp).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break p;
        }
        if buf.len() > 1 << 20 {
            return None;
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let method = first.next()?.to_string();
    let path = first.next()?.trim_start_matches('/').to_string();
    let headers: HashMap<String, String> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
        .collect();
    let len: usize = headers
        .get("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let mut body = buf[head_end + 4..].to_vec();
    while body.len() < len {
        let n = sock.read(&mut tmp).await.ok()?;
        if n == 0 {
            return None;
        }
        body.extend_from_slice(&tmp[..n]);
    }
    body.truncate(len);
    Some(Request {
        method,
        path,
        headers,
        body,
    })
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        _ => "Status",
    }
}

async fn write_response(sock: &mut TcpStream, status: u16, content_type: &str, body: &[u8]) {
    let www = if status == 401 {
        "WWW-Authenticate: Basic realm=\"rclone\"\r\n"
    } else {
        ""
    };
    let head = format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: {content_type}\r\n{www}Content-Length: {}\r\nConnection: close\r\n\r\n",
        reason(status),
        body.len()
    );
    let _ = sock.write_all(head.as_bytes()).await;
    let _ = sock.write_all(body).await;
    let _ = sock.shutdown().await;
}

fn authorized(req: &Request) -> bool {
    let expected =
        base64::engine::general_purpose::STANDARD.encode(format!("{MOCK_USER}:{MOCK_PASS}"));
    req.headers
        .get("authorization")
        .map(|v| v == &format!("Basic {expected}"))
        .unwrap_or(false)
}

async fn serve(
    mut sock: TcpStream,
    state: Arc<Mutex<State>>,
    auth_failures: Arc<AtomicU64>,
    mut kill: watch::Receiver<bool>,
) {
    let handle = async {
        let Some(req) = read_request(&mut sock).await else {
            return;
        };
        let ok = authorized(&req);
        let body: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
        state.lock().unwrap().recorded.push(Recorded {
            path: req.path.clone(),
            body: body.clone(),
            authorized: ok,
        });
        if !ok {
            auth_failures.fetch_add(1, Ordering::SeqCst);
            write_response(
                &mut sock,
                401,
                "text/plain; charset=utf-8",
                b"Unauthorized\n",
            )
            .await;
            return;
        }
        // Real rclone answers GET on method paths with 404.
        if req.method != "POST" {
            let b = rc_error_body(404, "couldn't find method", &req.path, &Value::Null);
            write_response(&mut sock, 404, "application/json", b.to_string().as_bytes()).await;
            return;
        }
        let reply = {
            let mut s = state.lock().unwrap();
            let queued = s.queued.get_mut(&req.path).and_then(|q| q.pop_front());
            match queued.or_else(|| s.sticky.get(&req.path).cloned()) {
                Some(r) => r,
                None => default_reply(&mut s, &req.path, &body),
            }
        };
        respond(&mut sock, reply, &req.path, &body).await;
    };
    tokio::select! {
        _ = handle => {}
        _ = kill.changed() => {} // dropping `sock` resets the connection
    }
}

async fn respond(sock: &mut TcpStream, reply: Reply, path: &str, input: &Value) {
    let mut reply = reply;
    loop {
        match reply {
            Reply::Delay(d, inner) => {
                tokio::time::sleep(d).await;
                reply = *inner;
            }
            Reply::Json(status, v) => {
                write_response(sock, status, "application/json", v.to_string().as_bytes()).await;
                return;
            }
            Reply::RcError(status, msg) => {
                let b = rc_error_body(status, &msg, path, input);
                write_response(sock, status, "application/json", b.to_string().as_bytes()).await;
                return;
            }
            Reply::Hang => {
                std::future::pending::<()>().await;
                return;
            }
            Reply::Close => return,
            Reply::Raw(bytes) => {
                let _ = sock.write_all(&bytes).await;
                let _ = sock.shutdown().await;
                return;
            }
        }
    }
}

pub fn rc_error_body(status: u16, error: &str, path: &str, input: &Value) -> Value {
    json!({"error": error, "input": input, "path": path, "status": status})
}

// ---- default (realistic) behaviour -------------------------------------

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}

fn err(status: u16, msg: &str, path: &str, input: &Value) -> Reply {
    Reply::Json(status, rc_error_body(status, msg, path, input))
}

fn zero_stats() -> Value {
    json!({
        "bytes": 0, "checks": 0, "deletedDirs": 0, "deletes": 0,
        "elapsedTime": 0.000009205, "errors": 0, "eta": null,
        "fatalError": false, "renames": 0, "retryError": false, "speed": 0,
        "totalBytes": 0, "totalChecks": 0, "totalTransfers": 0,
        "transferTime": 0, "transfers": 0
    })
}

fn default_reply(st: &mut State, path: &str, body: &Value) -> Reply {
    match path {
        "rc/noop" => Reply::Json(200, body.clone()),
        "core/version" => Reply::Json(
            200,
            json!({
                "arch": "amd64", "decomposed": [1, 60, 1], "goTags": "none",
                "goVersion": "go1.22.2", "isBeta": false, "isGit": false,
                "linking": "dynamic", "os": "linux", "version": "v1.60.1"
            }),
        ),
        "config/listremotes" => {
            let names: Vec<&String> = st.remotes.iter().map(|(n, _)| n).collect();
            Reply::Json(200, json!({ "remotes": names }))
        }
        "config/get" => {
            let name = s(body, "name");
            match st.remotes.iter().find(|(n, _)| n == name) {
                // Real rclone returns the whole section (incl. secrets); the
                // mock adds a fake token so tests can prove it is dropped.
                Some((_, t)) => Reply::Json(
                    200,
                    json!({"type": t, "token": "{\"access_token\":\"MOCK-SECRET-TOKEN\"}"}),
                ),
                None => Reply::Json(200, json!({})),
            }
        }
        "operations/list" => {
            match st
                .listings
                .get(&(s(body, "fs").into(), s(body, "remote").into()))
            {
                Some(list) => Reply::Json(200, json!({ "list": list })),
                None => err(404, "error in ListJSON: directory not found", path, body),
            }
        }
        "operations/stat" => {
            let item = st
                .items
                .get(&(s(body, "fs").into(), s(body, "remote").into()))
                .cloned()
                .unwrap_or(Value::Null);
            Reply::Json(200, json!({ "item": item }))
        }
        "operations/fsinfo" => Reply::Json(
            200,
            json!({
                "Features": {
                    "CanHaveEmptyDirectories": true, "CaseInsensitive": false,
                    "Copy": true, "DirMove": true, "Move": true, "Purge": true
                },
                "Hashes": ["md5", "sha1"],
                "Name": s(body, "fs").trim_end_matches(':'),
                "Precision": 1000000,
                "Root": "",
                "String": "mock"
            }),
        ),
        "operations/mkdir" | "operations/deletefile" | "operations/purge" | "core/stats-delete" => {
            Reply::Json(200, json!({}))
        }
        "operations/copyfile" | "operations/movefile" | "sync/copy" | "sync/move" => {
            if body.get("_async").and_then(Value::as_bool) == Some(true) {
                let id = st.next_job;
                st.next_job += 1;
                st.jobs.insert(
                    id,
                    json!({
                        "duration": 0, "endTime": "0001-01-01T00:00:00Z", "error": "",
                        "finished": false, "group": s(body, "_group"), "id": id,
                        "output": null,
                        "startTime": "2026-12-10T14:53:55.743114844Z", "success": false
                    }),
                );
                Reply::Json(200, json!({ "jobid": id }))
            } else {
                Reply::Json(200, json!({}))
            }
        }
        "job/status" => {
            let id = body.get("jobid").and_then(Value::as_i64).unwrap_or(-1);
            match st.jobs.get(&id) {
                Some(j) => Reply::Json(200, j.clone()),
                None => err(500, "job not found", path, body),
            }
        }
        "job/stop" => {
            let id = body.get("jobid").and_then(Value::as_i64).unwrap_or(-1);
            match st.jobs.get_mut(&id) {
                Some(j) => {
                    if j["finished"] == json!(false) {
                        j["finished"] = json!(true);
                        j["error"] = json!("context canceled");
                    }
                    Reply::Json(200, json!({}))
                }
                None => err(500, "job not found", path, body),
            }
        }
        "core/stats" => Reply::Json(
            200,
            st.group_stats
                .get(s(body, "group"))
                .cloned()
                .unwrap_or_else(zero_stats),
        ),
        _ => err(404, &format!("couldn't find method {:?}", path), path, body),
    }
}

/// Convenience builders for fixtures (shapes from rclone's `operations/list`).
pub fn file_entry(path: &str, size: i64) -> Value {
    let name = path.rsplit('/').next().unwrap_or(path);
    json!({
        "Path": path, "Name": name, "Size": size,
        "MimeType": "text/plain; charset=utf-8",
        "ModTime": "2026-12-10T14:53:13.237093442Z", "IsDir": false
    })
}

pub fn dir_entry(path: &str) -> Value {
    let name = path.rsplit('/').next().unwrap_or(path);
    json!({
        "Path": path, "Name": name, "Size": -1,
        "MimeType": "inode/directory",
        "ModTime": "2026-12-10T14:53:13.237093442Z", "IsDir": true
    })
}
