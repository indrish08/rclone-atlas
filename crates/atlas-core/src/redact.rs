//! Secret redaction for anything that may be logged or shown.
//!
//! The RC credentials and any config password are registered at runtime with
//! [`register_secret`]; [`redact`] replaces registered secrets and common
//! credential-looking patterns (`token`, `password`, `pass`, `secret`,
//! `client_secret`, `Authorization` header values, URL userinfo such as
//! `http://user:pass@host`) with `***`.

use std::sync::{Mutex, OnceLock};

fn secrets() -> &'static Mutex<Vec<String>> {
    static S: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(Vec::new()))
}

/// Secrets shorter than this are only redacted as whole tokens.
const SHORT_SECRET: usize = 4;

/// Register a runtime secret so it is scrubbed from all text. Secrets shorter
/// than 4 characters are only redacted when they form a whole token (delimited
/// by whitespace, quotes, `=`, `:` or similar), so ordinary text survives.
pub fn register_secret(secret: &str) {
    if !secret.is_empty() {
        let mut s = secrets().lock().unwrap();
        if !s.iter().any(|x| x == secret) {
            s.push(secret.to_string());
        }
    }
}

const KEYS: &[&str] = &[
    "access_token",
    "refresh_token",
    "client_secret",
    "password",
    "token",
    "secret",
    "pass",
    "authorization",
];

pub fn redact(input: &str) -> String {
    let mut out = input.to_string();
    for s in secrets().lock().unwrap().iter() {
        if s.chars().count() < SHORT_SECRET {
            out = replace_whole_token(&out, s);
        } else if out.contains(s.as_str()) {
            out = out.replace(s.as_str(), "***");
        }
    }
    redact_key_values(&redact_url_userinfo(&out))
}

fn is_token_delim(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            '"' | '\''
                | '='
                | ':'
                | ','
                | ';'
                | '('
                | ')'
                | '['
                | ']'
                | '{'
                | '}'
                | '<'
                | '>'
                | '\\'
        )
}

/// Replace occurrences of `secret` that are delimited on both sides by the
/// start/end of the text or a token delimiter.
fn replace_whole_token(input: &str, secret: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut last = 0;
    for (i, _) in input.match_indices(secret) {
        if i < last {
            continue;
        }
        let end = i + secret.len();
        let before_ok = input[..i].chars().next_back().map_or(true, is_token_delim);
        let after_ok = input[end..].chars().next().map_or(true, is_token_delim);
        if before_ok && after_ok {
            out.push_str(&input[last..i]);
            out.push_str("***");
            last = end;
        }
    }
    out.push_str(&input[last..]);
    out
}

/// Replace the `user:pass@` part of `scheme://user:pass@host/...` URLs.
fn redact_url_userinfo(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(pos) = rest.find("://") {
        let (head, tail) = rest.split_at(pos + 3);
        out.push_str(head);
        let end = tail
            .find(|c: char| matches!(c, '/' | '?' | '#' | '"' | '\'' | '\\') || c.is_whitespace())
            .unwrap_or(tail.len());
        let authority = &tail[..end];
        match authority.rfind('@') {
            Some(at) => {
                out.push_str("***");
                out.push_str(&authority[at..]);
            }
            None => out.push_str(authority),
        }
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
}

/// Replace values following `key=`, `key:`, `"key":` for sensitive keys.
fn redact_key_values(input: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    'outer: while i < input.len() {
        for key in KEYS {
            if lower[i..].starts_with(key) {
                // Require a non-alphanumeric char before the key.
                if i > 0 && (bytes[i - 1] as char).is_ascii_alphanumeric() {
                    continue;
                }
                let mut j = i + key.len();
                // separator: any mix of quotes, backslashes, spaces, ':' '='
                // containing at least one ':' or '='.
                let mut saw_sep = false;
                while j < bytes.len() && matches!(bytes[j], b' ' | b':' | b'=' | b'"' | b'\\') {
                    if bytes[j] == b':' || bytes[j] == b'=' {
                        saw_sep = true;
                    }
                    if saw_sep && (bytes[j] == b'"' || bytes[j] == b'\\') {
                        break;
                    }
                    j += 1;
                }
                if !saw_sep {
                    continue;
                }
                while j < bytes.len() && bytes[j] == b' ' {
                    j += 1;
                }
                // `Authorization: Basic xxx` / `Bearer xxx`: skip scheme word
                let rest = &lower[j..];
                if rest.starts_with("basic ") || rest.starts_with("bearer ") {
                    j += rest.find(' ').unwrap() + 1;
                }
                let quoted = j < bytes.len() && (bytes[j] == b'"' || bytes[j] == b'\\');
                while j < bytes.len() && (bytes[j] == b'"' || bytes[j] == b'\\') {
                    j += 1;
                }
                let val_start = j;
                while j < bytes.len() {
                    let c = bytes[j];
                    if quoted {
                        if c == b'"' || c == b'\\' {
                            break;
                        }
                    } else if c == b' '
                        || c == b','
                        || c == b'&'
                        || c == b'}'
                        || c == b'\n'
                        || c == b'"'
                    {
                        break;
                    }
                    j += 1;
                }
                if j == val_start {
                    continue;
                }
                out.push_str(&input[i..val_start]);
                out.push_str("***");
                i = j;
                continue 'outer;
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_secrets_are_redacted_only_as_whole_tokens() {
        register_secret("qz");
        assert_eq!(redact("who=qz done"), "who=*** done");
        assert_eq!(redact("\"qz\""), "\"***\"");
        assert_eq!(redact("a qzx and aqz stay"), "a qzx and aqz stay");
        register_secret("");
        assert_eq!(redact("plain"), "plain");
    }

    #[test]
    fn redacts_registered_and_keyed_secrets() {
        register_secret("s3cr3t-rc-pass");
        let r = redact("auth failed for s3cr3t-rc-pass");
        assert!(!r.contains("s3cr3t-rc-pass"));
        let r = redact(r#"{"token":"{\"access_token\":\"abc\"}","type":"drive"}"#);
        assert!(!r.contains("abc"), "{r}");
        assert!(r.contains("drive"));
        assert_eq!(redact("password=hunter2 ok"), "password=*** ok");
        assert_eq!(
            redact("Authorization: Basic dXNlcjpwYXNz"),
            "Authorization: Basic ***"
        );
        assert_eq!(redact("passage of time"), "passage of time");
    }

    #[test]
    fn redacts_url_userinfo() {
        assert_eq!(
            redact("GET http://user:p4ssw0rd@127.0.0.1:5572/rc/noop failed"),
            "GET http://***@127.0.0.1:5572/rc/noop failed"
        );
        assert_eq!(
            redact("sftp://bob@example.com/path"),
            "sftp://***@example.com/path"
        );
        // No userinfo: untouched.
        assert_eq!(
            redact("http://127.0.0.1:5572/rc/noop"),
            "http://127.0.0.1:5572/rc/noop"
        );
        // An '@' in the path is not userinfo.
        assert_eq!(
            redact("https://host.example/a@b"),
            "https://host.example/a@b"
        );
        // Inside JSON / quotes.
        let r = redact(r#"{"url":"http://u:secretpw@host:1/x"}"#);
        assert!(!r.contains("secretpw"), "{r}");
        assert!(r.contains("host:1/x"), "{r}");
        // Multiple URLs.
        let r = redact("a http://u1:pw1x@h1/ b ftp://u2:pw2x@h2/");
        assert!(!r.contains("pw1x") && !r.contains("pw2x"), "{r}");
    }

    #[test]
    fn redacts_query_strings() {
        assert_eq!(
            redact("https://x.example/cb?code=1&access_token=AAA111&state=ok"),
            "https://x.example/cb?code=1&access_token=***&state=ok"
        );
        // Unquoted values run to a space/`&`/`,`/`}`/newline: a `#` is NOT a
        // terminator, so a secret containing `#` is never partially leaked
        // (over-redaction is the safe failure mode).
        assert_eq!(
            redact("/auth?client_secret=zz#z999"),
            "/auth?client_secret=***"
        );
    }

    #[test]
    fn redacts_headers_case_insensitively() {
        assert_eq!(
            redact("authorization: Bearer abc.def.ghi"),
            "authorization: Bearer ***"
        );
        assert_eq!(
            redact("AUTHORIZATION: Basic Zm9vOmJhcg=="),
            "AUTHORIZATION: Basic ***"
        );
        assert_eq!(
            redact("Content-Type: application/json"),
            "Content-Type: application/json"
        );
    }

    #[test]
    fn redacts_json_values_and_keeps_structure() {
        let r = redact(r#"{"user":"bob","password":"hunter2","type":"sftp","pass":"abcd"}"#);
        assert_eq!(
            r,
            r#"{"user":"bob","password":"***","type":"sftp","pass":"***"}"#
        );
        let r = redact(r#"{"client_secret": "S3CRET", "n": 1}"#);
        assert!(!r.contains("S3CRET"), "{r}");
        assert!(r.contains("\"n\": 1"), "{r}");
    }

    #[test]
    fn redacts_nested_escaped_json() {
        // rclone stores OAuth tokens as a JSON string inside JSON.
        let inner = r#"{"access_token":"ya29.LEAK","token_type":"Bearer","refresh_token":"1//LEAK2","expiry":"2026-01-01T00:00:00Z"}"#;
        let outer = serde_json::json!({"type": "drive", "token": inner}).to_string();
        let r = redact(&outer);
        assert!(!r.contains("LEAK"), "{r}");
        assert!(r.contains("drive"), "{r}");
        // Doubly escaped.
        let twice = serde_json::json!({ "config": outer }).to_string();
        let r = redact(&twice);
        assert!(!r.contains("LEAK"), "{r}");
    }

    #[test]
    fn redacts_multiline_text() {
        let text =
            "ERROR : sftp: login failed\npassword = hunter2\nstill fine\ntoken: tk_12345\nend";
        let r = redact(text);
        assert!(!r.contains("hunter2") && !r.contains("tk_12345"), "{r}");
        assert!(r.contains("still fine") && r.contains("end"), "{r}");
        assert_eq!(r.lines().count(), 5);
    }

    #[test]
    fn registered_secret_is_redacted_everywhere_including_urls_and_errors() {
        register_secret("Zq9-registered-rc-secret");
        let r = redact(
            "dial http://x:Zq9-registered-rc-secret@127.0.0.1:9/ ; again Zq9-registered-rc-secret",
        );
        assert!(!r.contains("Zq9-registered-rc-secret"), "{r}");
    }

    #[test]
    fn harmless_text_is_kept() {
        assert_eq!(redact("tokenizer passes"), "tokenizer passes");
        assert_eq!(redact(""), "");
        assert_eq!(
            redact("unicode: ünï ✓ password=pä55"),
            "unicode: ünï ✓ password=***"
        );
    }
}
