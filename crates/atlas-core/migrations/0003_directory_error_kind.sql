-- Machine-readable kind of the last refresh error (ErrorKind, camelCase), so a
-- failed snapshot can be reported as OfflineCached vs RefreshFailed later.
ALTER TABLE directories ADD COLUMN error_kind TEXT;
