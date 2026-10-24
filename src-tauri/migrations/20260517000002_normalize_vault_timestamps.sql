-- Normalize `vaults.created_at` to RFC3339, matching the entries columns.
--
-- The previous migration (20260517000001) normalized the three `entries`
-- timestamp columns but missed `vaults.created_at`, which carries the same
-- `DEFAULT CURRENT_TIMESTAMP` definition and therefore the same
-- "YYYY-MM-DD HH:MM:SS" space-separated format.
--
-- Nothing reads this column today, so the user-visible impact was nil — but
-- leaving a second timestamp format in the schema is exactly the kind of thing
-- that bites later, when someone joins or sorts on it.
--
-- Idempotent: `instr(..., 'T') = 0` leaves already-normalized values alone.

UPDATE vaults
SET created_at = replace(created_at, ' ', 'T') || '+00:00'
WHERE created_at IS NOT NULL AND instr(created_at, 'T') = 0;
