-- Covers the hot list/sort query: WHERE deleted_at IS NULL ORDER BY updated_at DESC
CREATE INDEX IF NOT EXISTS idx_entries_deleted_updated ON entries(deleted_at, updated_at DESC);

-- Covers trash listing: WHERE deleted_at IS NOT NULL ORDER BY deleted_at DESC
CREATE INDEX IF NOT EXISTS idx_entries_deleted_at ON entries(deleted_at);

-- Partial index — only favorites rows. Smaller and exact for favorite filtering.
CREATE INDEX IF NOT EXISTS idx_entries_favorite_partial ON entries(is_favorite) WHERE is_favorite = 1;
