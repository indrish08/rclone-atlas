//! Generates JSON fixtures from the Rust models and compares them with the
//! committed `tests/fixtures/models.json`, which the Vitest suite
//! (`tests/contract/models.test.ts`) validates with Zod schemas that mirror
//! `src/types/ipc.ts`. A model change therefore fails one of the two suites
//! until `models.rs`, `ipc.ts`, the fixture and the schemas agree.
//!
//! Regenerate the fixture (after an intentional model change):
//!   UPDATE_FIXTURES=1 cargo test -p atlas-core --test ipc_contract

use std::path::PathBuf;

use atlas_core::error::{ErrorDto, ErrorKind};
use atlas_core::events::AppEvent;
use atlas_core::models::*;
use serde_json::{json, Map, Value};

fn rp(remote: &str, path: &str) -> RemotePath {
    RemotePath::new(remote, path).unwrap()
}

fn err() -> ErrorDto {
    ErrorDto {
        kind: ErrorKind::RateLimited,
        message: "rate limited by provider: slow down".into(),
        retryable: true,
        retry_after_ms: Some(1500),
    }
}

fn entry(name: &str, dir: bool, size: Option<u64>) -> FileEntry {
    FileEntry {
        name: name.into(),
        path: format!("docs/{name}"),
        is_dir: dir,
        size,
        mod_time: Some(1_765_378_393_237),
        mime_type: if dir {
            Some("inode/directory".into())
        } else {
            None
        },
        provider_id: Some("1AbC".into()),
    }
}

fn job() -> TransferJob {
    TransferJob {
        id: "6f1d6a3e-5c5e-4a49-8f87-0c6a5f1d2a11".into(),
        kind: TransferKind::Upload,
        source: Endpoint::Local {
            path: "C:\\Users\\me\\a.bin".into(),
        },
        destination: Endpoint::Remote {
            location: rp("gdrive", "docs"),
        },
        label: "a.bin".into(),
        is_dir: false,
        state: TransferState::Running,
        bytes: 1024,
        total_bytes: Some(u64::MAX),
        speed: Some(2_581_926.67),
        average_speed: None,
        eta_secs: Some(5.0),
        elapsed_ms: Some(2014),
        current_file: Some("a.bin".into()),
        files_done: Some(0),
        files_total: Some(1),
        error: None,
        created_at: 1_765_378_393_000,
        started_at: Some(1_765_378_393_100),
        completed_at: None,
        retryable: false,
    }
}

fn caps() -> RemoteCapabilities {
    RemoteCapabilities {
        server_side_copy: true,
        server_side_move: true,
        server_side_dir_move: false,
        purge: true,
        case_insensitive: true,
        can_have_empty_directories: false,
        uses_trash: Some(true),
        hashes: vec!["md5".into(), "sha1".into()],
        precision_ns: Some(1_000_000),
    }
}

fn setup() -> SetupStatus {
    SetupStatus {
        phase: SetupPhase::Failed,
        rclone: Some(RcloneInfo {
            executable: "/usr/bin/rclone".into(),
            version: "1.60.1".into(),
            supported: true,
        }),
        config_path: Some("/home/u/.config/rclone/rclone.conf".into()),
        custom_executable: None,
        custom_config_path: None,
        error: Some(err()),
    }
}

fn to_v<T: serde::Serialize>(v: &T) -> Value {
    serde_json::to_value(v).unwrap()
}

pub fn fixtures() -> Value {
    let listing = DirectoryListing {
        location: rp("gdrive", "docs"),
        entries: vec![entry("a.txt", false, Some(6)), entry("sub", true, None)],
        state: CacheState::OfflineCached,
        last_refreshed_at: Some(1_765_378_393_237),
        last_attempt_at: None,
        generation: 3,
        error: Some(err()),
    };
    let status = DirectoryStatus {
        location: rp("gdrive", "docs"),
        state: CacheState::Refreshing,
        last_refreshed_at: None,
        generation: 4,
        error: None,
    };
    let remote = Remote {
        name: "gdrive".into(),
        backend_type: Some("drive".into()),
        status: RemoteStatus::Online,
        last_success_at: Some(1_765_378_393_237),
        last_error: None,
        has_cache: true,
        capabilities: Some(caps()),
    };
    let request = TransferRequest {
        kind: TransferKind::Copy,
        sources: vec![
            Endpoint::Local {
                path: "/tmp/x".into(),
            },
            Endpoint::Remote {
                location: rp("s3", "b/x"),
            },
        ],
        destination: Endpoint::Remote {
            location: rp("gdrive", ""),
        },
        conflict: ConflictPolicy::KeepBoth,
    };
    let conflict = ConflictInfo {
        source: Endpoint::Local {
            path: "/tmp/x".into(),
        },
        destination: Endpoint::Remote {
            location: rp("gdrive", "x"),
        },
        destination_is_dir: false,
        destination_size: Some(42),
        destination_mod_time: Some(1_765_378_393_237),
    };
    let query = CacheSearchQuery {
        text: "report".into(),
        scope: SearchScope::Directory {
            location: rp("gdrive", "docs"),
        },
        kind: EntryKindFilter::Files,
        extensions: vec!["pdf".into()],
        min_size: Some(1),
        max_size: None,
        modified_after: None,
        modified_before: Some(1_765_378_393_237),
        limit: 100,
    };
    let result = SearchResult {
        remote: "gdrive".into(),
        entry: entry("report.pdf", false, Some(10)),
        indexed_at: Some(1_765_378_393_237),
    };
    let prefs = Preferences {
        cache_ttl: CacheTtl::After { seconds: 600 },
        temp_limit_bytes: 1u64 << 60,
        ..Preferences::default()
    };

    let mut m = Map::new();
    let mut put = |k: &str, v: Value| {
        m.insert(k.into(), v);
    };
    put("errorDto", to_v(&err()));
    put(
        "errorDtoNoRetryAfter",
        to_v(&ErrorDto {
            retry_after_ms: None,
            ..err()
        }),
    );
    put("remotePath", to_v(&rp("gdrive", "docs/ü ñ/файл.txt")));
    put("fileEntryFile", to_v(&entry("a.txt", false, Some(6))));
    put("fileEntryDir", to_v(&entry("sub", true, None)));
    put("directoryListing", to_v(&listing));
    put("directoryStatus", to_v(&status));
    put("remoteCapabilities", to_v(&caps()));
    put("remote", to_v(&remote));
    put("setupStatus", to_v(&setup()));
    put(
        "endpointLocal",
        to_v(&Endpoint::Local {
            path: "/tmp/x".into(),
        }),
    );
    put(
        "endpointRemote",
        to_v(&Endpoint::Remote {
            location: rp("s3", "b"),
        }),
    );
    put("transferRequest", to_v(&request));
    put("conflictInfo", to_v(&conflict));
    put("transferJob", to_v(&job()));
    put(
        "throughputSample",
        to_v(&ThroughputSample {
            at: 1_765_378_393_237,
            upload_bps: 1.5,
            download_bps: 0.0,
            other_bps: 2.0,
            active_jobs: 2,
        }),
    );
    put(
        "deleteReport",
        to_v(&DeleteReport {
            deleted: vec![rp("gdrive", "a")],
            failed: vec![DeleteFailure {
                location: rp("gdrive", "b"),
                error: err(),
            }],
        }),
    );
    put(
        "openFileStarted",
        to_v(&OpenFileResult::Started {
            job_id: "abc".into(),
        }),
    );
    put(
        "openFileNeedsConfirmation",
        to_v(&OpenFileResult::NeedsConfirmation {
            reason: "executable".into(),
        }),
    );
    put(
        "tempUsage",
        to_v(&TempUsage {
            directory: "/tmp/atlas".into(),
            bytes: 5,
            files: 1,
            limit_bytes: u64::MAX,
        }),
    );
    put(
        "transferHistoryEntry",
        to_v(&TransferHistoryEntry {
            id: "h1".into(),
            kind: TransferKind::Download,
            source: "gdrive:a".into(),
            destination: "/tmp/a".into(),
            state: TransferState::Interrupted,
            bytes: 10,
            created_at: 1,
            started_at: None,
            completed_at: Some(3),
            error: Some("interrupted".into()),
        }),
    );
    put("searchScopeAll", to_v(&SearchScope::All));
    put(
        "searchScopeRemote",
        to_v(&SearchScope::Remote {
            remote: "gdrive".into(),
        }),
    );
    put("cacheSearchQuery", to_v(&query));
    put("searchResult", to_v(&result));
    put(
        "liveSearchResults",
        to_v(&LiveSearchEvent::Results {
            search_id: "s1".into(),
            results: vec![result.clone()],
        }),
    );
    put(
        "liveSearchProgress",
        to_v(&LiveSearchEvent::Progress {
            search_id: "s1".into(),
            directories_scanned: 7,
        }),
    );
    put(
        "liveSearchFinished",
        to_v(&LiveSearchEvent::Finished {
            search_id: "s1".into(),
            cancelled: true,
            error: Some(err()),
        }),
    );
    put(
        "cacheStats",
        to_v(&CacheStats {
            directories: 2,
            entries: 10,
            database_bytes: 4096,
            remotes: vec![RemoteCacheStats {
                remote: "gdrive".into(),
                directories: 2,
                entries: 10,
                last_refreshed_at: None,
            }],
        }),
    );
    put(
        "cacheClearDirectory",
        to_v(&CacheClearScope::Directory {
            location: rp("gdrive", "d"),
        }),
    );
    put(
        "cacheClearRemote",
        to_v(&CacheClearScope::Remote {
            remote: "gdrive".into(),
        }),
    );
    put(
        "cacheClearAll",
        to_v(&CacheClearScope::All { confirmed: false }),
    );
    put(
        "bookmark",
        to_v(&Bookmark {
            id: 1,
            location: rp("gdrive", "docs"),
            name: "Docs".into(),
            position: 0,
            created_at: 5,
        }),
    );
    put("preferences", to_v(&prefs));
    put("preferencesDefault", to_v(&Preferences::default()));
    put("cacheTtlAlways", to_v(&CacheTtl::Always));
    put("cacheTtlManual", to_v(&CacheTtl::Manual));
    put(
        "events",
        json!({
            "directory:listing": event(&AppEvent::DirectoryListing(listing.clone())),
            "directory:status": event(&AppEvent::DirectoryStatus(status)),
            "remotes:updated": event(&AppEvent::RemotesUpdated(vec![remote])),
            "setup:status": event(&AppEvent::SetupStatus(setup())),
            "transfers:job": event(&AppEvent::TransferJob(job())),
            "transfers:stats": event(&AppEvent::TransferStats(ThroughputSample { at: 1, upload_bps: 0.0, download_bps: 0.0, other_bps: 0.0, active_jobs: 0 })),
            "search:live": event(&AppEvent::LiveSearch(LiveSearchEvent::Progress { search_id: "s".into(), directories_scanned: 1 })),
        }),
    );
    Value::Object(m)
}

fn event(e: &AppEvent) -> Value {
    json!({ "name": e.name(), "payload": e.payload() })
}

fn fixture_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/models.json")
}

#[test]
fn fixtures_match_committed_file() {
    let generated = serde_json::to_string_pretty(&fixtures()).unwrap() + "\n";
    let path = fixture_path();
    if std::env::var("UPDATE_FIXTURES").is_ok() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &generated).unwrap();
        return;
    }
    let committed = std::fs::read_to_string(&path)
        .unwrap_or_else(|_| panic!("missing {}: run with UPDATE_FIXTURES=1", path.display()));
    assert_eq!(
        committed.replace("\r\n", "\n"),
        generated,
        "tests/fixtures/models.json is stale; run `UPDATE_FIXTURES=1 cargo test -p atlas-core --test ipc_contract`"
    );
}

#[test]
fn byte_counts_serialise_as_number_or_string() {
    let f = fixtures();
    assert_eq!(f["fileEntryFile"]["size"], json!(6));
    assert_eq!(f["fileEntryDir"]["size"], Value::Null);
    // 2^64-1 exceeds 2^53-1 => decimal string
    assert_eq!(
        f["transferJob"]["totalBytes"],
        json!("18446744073709551615")
    );
    assert_eq!(f["tempUsage"]["limitBytes"], json!("18446744073709551615"));
    assert_eq!(
        f["preferences"]["tempLimitBytes"],
        json!("1152921504606846976")
    );
    // boundary: 2^53-1 stays a number, 2^53 becomes a string
    #[derive(serde::Serialize)]
    struct B(#[serde(with = "atlas_core::models::bytes_serde")] u64);
    assert_eq!(
        serde_json::to_value(B((1 << 53) - 1)).unwrap(),
        json!(9007199254740991u64)
    );
    assert_eq!(
        serde_json::to_value(B(1 << 53)).unwrap(),
        json!("9007199254740992")
    );
}
