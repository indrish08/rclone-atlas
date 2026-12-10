//! Secret redaction for anything that may be logged or shown.
//!
//! The RC credentials and any config password are registered at runtime with
//! [`register_secret`]; [`redact`] replaces registered secrets and common
//! credential-looking patterns (`token`, `password`, `pass`, `secret`,
//! `client_secret`, `Authorization` header values) with `***`.

use std::sync::{Mutex, OnceLock};

fn secrets() -> &'static Mutex<Vec<String>> {
    static S: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(Vec::new()))
}

/// Register a runtime secret (min length 4) so it is scrubbed from all text.
pub fn register_secret(secret: &str) {
    if secret.len() >= 4 {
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
        if out.contains(s.as_str()) {
            out = out.replace(s.as_str(), "***");
        }
    }
    redact_key_values(&out)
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
}
