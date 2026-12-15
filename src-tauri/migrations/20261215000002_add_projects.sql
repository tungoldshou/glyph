-- Level-1 grouping: a project owns entries; entries keep `category` as the
-- fixed type (login / server / database / secure_note / other).

CREATE TABLE IF NOT EXISTS projects (
    id TEXT PRIMARY KEY NOT NULL,
    vault_id TEXT NOT NULL REFERENCES vaults(id) ON DELETE CASCADE,
    name TEXT DEFAULT NULL,
    created_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
    deleted_at DATETIME DEFAULT NULL
);

CREATE INDEX IF NOT EXISTS idx_projects_vault_deleted ON projects(vault_id, deleted_at);

ALTER TABLE entries ADD COLUMN project_id TEXT DEFAULT NULL REFERENCES projects(id);
CREATE INDEX IF NOT EXISTS idx_entries_project_id ON entries(project_id);

-- Backfill: every existing vault gets a seeded "default" project (empty name;
-- the UI renders the localized default label) and all existing entries move
-- into it. Brand-new vaults get this row created in register_user instead,
-- because vaults is still empty when migrations run on a fresh database.
INSERT INTO projects (id, vault_id, name, created_at, updated_at)
SELECT 'default', id, NULL, created_at, created_at FROM vaults LIMIT 1;

UPDATE entries SET project_id = 'default' WHERE project_id IS NULL;
