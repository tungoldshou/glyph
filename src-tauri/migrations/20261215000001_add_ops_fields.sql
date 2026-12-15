-- Add ops asset metadata and free-form tags columns (all nullable & encrypted at app layer).
ALTER TABLE entries ADD COLUMN tags TEXT DEFAULT NULL;
ALTER TABLE entries ADD COLUMN host TEXT DEFAULT NULL;
ALTER TABLE entries ADD COLUMN port TEXT DEFAULT NULL;
ALTER TABLE entries ADD COLUMN db_engine TEXT DEFAULT NULL;
ALTER TABLE entries ADD COLUMN db_name TEXT DEFAULT NULL;
ALTER TABLE entries ADD COLUMN encrypted_ssh_key TEXT DEFAULT NULL;
