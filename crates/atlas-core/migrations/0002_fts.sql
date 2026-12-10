-- Substring search over entry names via FTS5 trigram (case-insensitive).
-- External-content table: the index stores no copy of the names.
CREATE VIRTUAL TABLE entries_fts USING fts5(
    name,
    content = 'entries',
    content_rowid = 'id',
    tokenize = 'trigram'
);

CREATE TRIGGER entries_fts_ai AFTER INSERT ON entries BEGIN
    INSERT INTO entries_fts (rowid, name) VALUES (new.id, new.name);
END;

CREATE TRIGGER entries_fts_ad AFTER DELETE ON entries BEGIN
    INSERT INTO entries_fts (entries_fts, rowid, name) VALUES ('delete', old.id, old.name);
END;

CREATE TRIGGER entries_fts_au AFTER UPDATE OF name ON entries
WHEN old.name IS NOT new.name BEGIN
    INSERT INTO entries_fts (entries_fts, rowid, name) VALUES ('delete', old.id, old.name);
    INSERT INTO entries_fts (rowid, name) VALUES (new.id, new.name);
END;

INSERT INTO entries_fts (entries_fts) VALUES ('rebuild');
