//! Mapping `operations/fsinfo` and backend config to [`RemoteCapabilities`].

use serde::Deserialize;

use crate::models::RemoteCapabilities;

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct FsInfo {
    #[serde(default)]
    features: Features,
    #[serde(default)]
    hashes: Vec<String>,
    #[serde(default)]
    precision: Option<i64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Features {
    #[serde(default)]
    copy: bool,
    #[serde(rename = "Move", default)]
    move_: bool,
    #[serde(default)]
    dir_move: bool,
    #[serde(default)]
    purge: bool,
    #[serde(default)]
    case_insensitive: bool,
    #[serde(default)]
    can_have_empty_directories: bool,
}

pub(crate) fn parse_fsinfo(
    v: serde_json::Value,
    uses_trash: Option<bool>,
) -> Result<RemoteCapabilities, serde_json::Error> {
    let info: FsInfo = serde_json::from_value(v)?;
    Ok(RemoteCapabilities {
        server_side_copy: info.features.copy,
        server_side_move: info.features.move_,
        server_side_dir_move: info.features.dir_move,
        purge: info.features.purge,
        case_insensitive: info.features.case_insensitive,
        can_have_empty_directories: info.features.can_have_empty_directories,
        uses_trash,
        hashes: info.hashes,
        precision_ns: info.precision,
    })
}

/// Whether deletes on this backend go to a recoverable trash by default.
///
/// Deliberately conservative: `Some(true)` only where rclone's documented
/// default is the provider's trash, `Some(false)` where deletes are known to
/// be permanent, `None` whenever it depends on provider/account settings.
///
/// | backend            | result | basis |
/// |--------------------|--------|-------|
/// | `drive`            | `Some(true)` unless config `use_trash=false` | `--drive-use-trash` defaults to true |
/// | `onedrive`         | `Some(true)` | docs: deleted files end up in the recycle bin (no API to purge) |
/// | `local`, `s3`, `sftp`, `ftp`, `webdav` | `Some(false)` | rclone deletes permanently (webdav: server may differ; we err toward "permanent") |
/// | anything else      | `None` | unknown / provider-dependent (box, dropbox, b2 versioning, ...) |
pub(crate) fn uses_trash(backend_type: &str, use_trash_option: Option<bool>) -> Option<bool> {
    match backend_type {
        "drive" => Some(use_trash_option.unwrap_or(true)),
        "onedrive" => Some(true),
        "local" | "s3" | "sftp" | "ftp" | "webdav" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn maps_fsinfo() {
        let v = json!({
            "Features": {"Copy": true, "Move": true, "DirMove": false, "Purge": true,
                         "CaseInsensitive": true, "CanHaveEmptyDirectories": true, "About": true},
            "Hashes": ["md5", "sha1"],
            "Name": "gd", "Precision": 1000000, "Root": "", "String": "x"
        });
        let c = parse_fsinfo(v, Some(true)).unwrap();
        assert!(c.server_side_copy && c.server_side_move && c.purge && c.case_insensitive);
        assert!(!c.server_side_dir_move && c.can_have_empty_directories);
        assert_eq!(c.hashes, vec!["md5", "sha1"]);
        assert_eq!(c.precision_ns, Some(1_000_000));
        assert_eq!(c.uses_trash, Some(true));
    }

    #[test]
    fn missing_features_default_to_false() {
        let c = parse_fsinfo(json!({}), None).unwrap();
        assert_eq!(c, RemoteCapabilities::default());
    }

    #[test]
    fn trash_table() {
        assert_eq!(uses_trash("drive", None), Some(true));
        assert_eq!(uses_trash("drive", Some(false)), Some(false));
        assert_eq!(uses_trash("onedrive", None), Some(true));
        for b in ["local", "s3", "sftp", "ftp", "webdav"] {
            assert_eq!(uses_trash(b, None), Some(false), "{b}");
        }
        assert_eq!(uses_trash("box", None), None);
        assert_eq!(uses_trash("dropbox", None), None);
    }
}
