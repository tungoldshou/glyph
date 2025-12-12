-- Add favorite column
ALTER TABLE entries ADD COLUMN is_favorite BOOLEAN DEFAULT 0;

-- Add deleted_at column for soft deletes
ALTER TABLE entries ADD COLUMN deleted_at DATETIME DEFAULT NULL;
