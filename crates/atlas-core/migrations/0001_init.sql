-- Rclone Atlas schema v1. Metadata only: never file contents or credentials.

CREATE TABLE remotes (
    id               INTEGER PRIMARY KEY,
    name             TEXT    NOT NULL UNIQUE,
    -- Non-secret identity of the config the remote came from (config path).
    config_identity  TEXT,
    backend_type     TEXT,
    last_accessed_at INTEGER,
    last_success_at  INTEGER,
    availability     TEXT    NOT NULL DEFAULT 'unknown', -- unknown|online|offline|error
    last_error       TEXT
);

-- One row per directory that has ever been listed (or attempted).
CREATE TABLE directories (
    id              INTEGER PRIMARY KEY,
    remote_id       INTEGER NOT NULL REFERENCES remotes(id) ON DELETE CASCADE,
    path            TEXT    NOT NULL,           -- canonical, '' = root
    last_success_at INTEGER,                    -- NULL = never indexed
    last_attempt_at INTEGER,
    generation      INTEGER NOT NULL DEFAULT 0, -- bumps on each committed snapshot
    entry_count     INTEGER,
    refresh_status  TEXT    NOT NULL DEFAULT 'not_indexed', -- ok|failed|not_indexed
    error_summary   TEXT,
    -- Set by mutations; forces revalidation on next access regardless of TTL.
    invalidated     INTEGER NOT NULL DEFAULT 0,
    UNIQUE (remote_id, path)
);
CREATE INDEX idx_directories_success ON directories (last_success_at);

CREATE TABLE entries (
    id           INTEGER PRIMARY KEY,
    remote_id    INTEGER NOT NULL REFERENCES remotes(id) ON DELETE CASCADE,
    parent_path  TEXT    NOT NULL,
    path         TEXT    NOT NULL,
    name         TEXT    NOT NULL,
    is_dir       INTEGER NOT NULL,
    size         INTEGER,              -- NULL = unknown
    mod_time     INTEGER,              -- epoch ms, NULL = unknown
    mime_type    TEXT,
    provider_id  TEXT,
    metadata     TEXT,                 -- optional JSON, provider-specific
    generation   INTEGER NOT NULL,
    last_seen_at INTEGER NOT NULL,
    UNIQUE (remote_id, path)
);
CREATE INDEX idx_entries_parent ON entries (remote_id, parent_path);
CREATE INDEX idx_entries_name   ON entries (name COLLATE NOCASE);

-- Bookmarks reference remotes by name so clearing cache never removes them.
CREATE TABLE bookmarks (
    id         INTEGER PRIMARY KEY,
    remote     TEXT    NOT NULL,
    path       TEXT    NOT NULL,
    name       TEXT    NOT NULL,
    position   INTEGER NOT NULL,
    created_at INTEGER NOT NULL,
    UNIQUE (remote, path)
);

CREATE TABLE preferences (
    key        TEXT PRIMARY KEY,
    value      TEXT    NOT NULL,       -- JSON
    updated_at INTEGER NOT NULL
);

CREATE TABLE transfers (
    id           TEXT PRIMARY KEY,     -- app job UUID
    kind         TEXT    NOT NULL,
    source       TEXT    NOT NULL,     -- display form
    destination  TEXT    NOT NULL,
    request_json TEXT    NOT NULL,     -- enough to retry explicitly
    state        TEXT    NOT NULL,
    bytes        INTEGER NOT NULL DEFAULT 0,
    total_bytes  INTEGER,
    error        TEXT,
    created_at   INTEGER NOT NULL,
    started_at   INTEGER,
    completed_at INTEGER
);
CREATE INDEX idx_transfers_created ON transfers (created_at);
CREATE INDEX idx_transfers_state   ON transfers (state);
