//! Helpers that run a real `rclone rcd` against temporary local directories.
//!
//! Safety: always an explicit temp `--config` (and `RCLONE_CONFIG` pointing to
//! it); never the user's config. Tests skip (with a printed note) when the
//! `rclone` executable is not available.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde_json::{json, Value};
use tempfile::TempDir;
use tokio::process::{Child, Command};

pub const RCD_USER: &str = "real-user-aZ1";
pub const RCD_PASS: &str = "real-pass-Q7-secret";
pub const REMOTE: &str = "atlas_test";

/// Locate rclone (PATH, then /usr/bin). `None` => tests should skip.
pub fn rclone_path() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("ATLAS_TEST_RCLONE") {
        return Some(PathBuf::from(p));
    }
    for dir in std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
        .unwrap_or_default()
    {
        for name in ["rclone", "rclone.exe"] {
            let c = dir.join(name);
            if c.is_file() {
                return Some(c);
            }
        }
    }
    None
}

pub struct RealRcd {
    pub tmp: TempDir,
    pub config: PathBuf,
    pub port: u16,
    child: Child,
    http: reqwest::Client,
}

impl RealRcd {
    /// Start rcd with credentials passed through environment variables only.
    pub async fn start(rclone: &Path, extra_args: &[&str]) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let config = tmp.path().join("rclone.conf");
        std::fs::write(&config, format!("[{REMOTE}]\ntype = local\n")).unwrap();
        let port = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let mut cmd = Command::new(rclone);
        cmd.arg("rcd")
            .arg("--rc-addr")
            .arg(format!("127.0.0.1:{port}"))
            .arg("--config")
            .arg(&config)
            .args(extra_args)
            .env("RCLONE_CONFIG", &config)
            .env("RCLONE_RC_USER", RCD_USER)
            .env("RCLONE_RC_PASS", RCD_PASS)
            .env("RCLONE_ASK_PASSWORD", "false")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        let child = cmd.spawn().expect("spawn rclone rcd");
        let http = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(20))
            .build()
            .unwrap();
        let rcd = Self {
            tmp,
            config,
            port,
            child,
            http,
        };
        rcd.wait_ready().await;
        rcd
    }

    async fn wait_ready(&self) {
        for _ in 0..100 {
            if let Ok(r) = self.call_raw("rc/noop", &json!({}), true).await {
                if r.0 == 200 {
                    return;
                }
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("rclone rcd did not become ready");
    }

    /// POST, returning `(status, parsed body)`.
    pub async fn call_raw(
        &self,
        method: &str,
        body: &Value,
        auth: bool,
    ) -> Result<(u16, Value), reqwest::Error> {
        let mut req = self
            .http
            .post(format!("http://127.0.0.1:{}/{method}", self.port))
            .json(body);
        if auth {
            req = req.basic_auth(RCD_USER, Some(RCD_PASS));
        }
        let resp = req.send().await?;
        let status = resp.status().as_u16();
        let text = resp.text().await?;
        Ok((
            status,
            serde_json::from_str(&text).unwrap_or(Value::String(text)),
        ))
    }

    pub async fn call(&self, method: &str, body: Value) -> (u16, Value) {
        self.call_raw(method, &body, true).await.unwrap()
    }

    /// A fresh directory inside the temp dir, addressed as `atlas_test:<abs>`.
    pub fn make_dir(&self, name: &str) -> (PathBuf, String) {
        let p = self.tmp.path().join(name);
        std::fs::create_dir_all(&p).unwrap();
        let fs = format!("{REMOTE}:{}", p.display());
        (p, fs)
    }

    pub fn pid(&self) -> Option<u32> {
        self.child.id()
    }

    /// `core/quit`, then wait for the process to exit.
    pub async fn quit(&mut self) -> bool {
        let _ = self.call_raw("core/quit", &json!({}), true).await;
        tokio::time::timeout(Duration::from_secs(5), self.child.wait())
            .await
            .is_ok()
    }
}
