-- Directory generations come from one monotonic counter that survives
-- deleting directory rows (clear, move, delete), so a directory's generation
-- never goes backwards even when its row is dropped and later recreated.
CREATE TABLE generation_counter (
    id    INTEGER PRIMARY KEY CHECK (id = 1),
    value INTEGER NOT NULL
);
INSERT INTO generation_counter (id, value)
    SELECT 1, COALESCE(MAX(generation), 0) FROM directories;
