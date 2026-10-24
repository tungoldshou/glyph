-- Normalize legacy timestamp columns to RFC3339.
--
-- Older rows were written by SQLite defaults / `datetime('now')`, which produce
-- "YYYY-MM-DD HH:MM:SS" (space separator, no timezone). Everything written by
-- the app today uses `chrono::Utc::now().to_rfc3339()`, i.e.
-- "YYYY-MM-DDTHH:MM:SS+00:00".
--
-- The two formats sort differently as TEXT (space 0x20 < 'T' 0x54) and only the
-- RFC3339 form parses in the frontend, so a mixed table renders wrong dates and
-- mis-orders the list. Rewriting the stored values once is cheaper and less
-- error-prone than making every reader handle both.
--
-- Guarded with `instr(..., 'T') = 0` so the migration is idempotent and leaves
-- already-normalized values untouched.

UPDATE entries
SET created_at = replace(created_at, ' ', 'T') || '+00:00'
WHERE created_at IS NOT NULL AND instr(created_at, 'T') = 0;

UPDATE entries
SET updated_at = replace(updated_at, ' ', 'T') || '+00:00'
WHERE updated_at IS NOT NULL AND instr(updated_at, 'T') = 0;

UPDATE entries
SET deleted_at = replace(deleted_at, ' ', 'T') || '+00:00'
WHERE deleted_at IS NOT NULL AND instr(deleted_at, 'T') = 0;
