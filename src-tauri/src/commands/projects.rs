//! Level-1 grouping: projects. Entries belong to exactly one project; the
//! entry `category` column remains the fixed level-2 type.
//!
//! Project names are metadata that can reveal client names, so they are
//! encrypted with the same per-field AAD scheme as entry metadata
//! (`project_id|name`). The seeded default project stores an empty name; the
//! UI renders the localized "Default project" label for it.

use super::Project;
use crate::database::DbState;
use crate::encryption;
use crate::state::AppState;
use sqlx::Row;
use tauri::State;

/// Seeded project id used by the migration backfill and fresh vaults.
pub const DEFAULT_PROJECT_ID: &str = "default";

/// Return the id of the oldest active project, creating (or reviving) the
/// seeded default project when the vault has none.
pub async fn default_project_id(
    conn: &mut sqlx::SqliteConnection,
    vault_id: &str,
) -> Result<String, String> {
    if let Some(id) = sqlx::query_scalar::<_, String>(
        "SELECT id FROM projects WHERE deleted_at IS NULL ORDER BY created_at ASC LIMIT 1",
    )
    .fetch_optional(&mut *conn)
    .await
    .map_err(crate::errors::redact_db)?
    {
        return Ok(id);
    }

    let now = chrono::Utc::now().to_rfc3339();
    sqlx::query(
        "INSERT INTO projects (id, vault_id, name, created_at, updated_at) VALUES (?, ?, NULL, ?, ?) \
         ON CONFLICT(id) DO UPDATE SET deleted_at = NULL, updated_at = excluded.updated_at",
    )
    .bind(DEFAULT_PROJECT_ID)
    .bind(vault_id)
    .bind(&now)
    .bind(&now)
    .execute(&mut *conn)
    .await
    .map_err(crate::errors::redact_db)?;
    Ok(DEFAULT_PROJECT_ID.to_string())
}

/// Resolve the project an entry write should land in. An explicit id must
/// point at an active project; `None`/empty falls back to the default project.
pub async fn resolve_project_id(
    conn: &mut sqlx::SqliteConnection,
    vault_id: &str,
    requested: Option<&str>,
) -> Result<String, String> {
    if let Some(req) = requested.map(str::trim).filter(|s| !s.is_empty()) {
        let found = sqlx::query_scalar::<_, String>(
            "SELECT id FROM projects WHERE id = ? AND deleted_at IS NULL",
        )
        .bind(req)
        .fetch_optional(&mut *conn)
        .await
        .map_err(crate::errors::redact_db)?;
        return found.ok_or_else(|| "Project not found".to_string());
    }
    default_project_id(conn, vault_id).await
}

pub async fn list_projects_in_pool(
    pool: &sqlx::SqlitePool,
    key: &[u8; 32],
) -> Result<Vec<Project>, String> {
    let rows = sqlx::query(
        "SELECT id, name, created_at, updated_at FROM projects WHERE deleted_at IS NULL ORDER BY created_at ASC",
    )
    .fetch_all(pool)
    .await
    .map_err(crate::errors::redact_db)?;

    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let id: String = row.get("id");
        let name_raw: Option<String> = row.get("name");
        let name = encryption::maybe_decrypt(name_raw, key, &encryption::entry_aad(&id, "name"))?
            .unwrap_or_default();
        out.push(Project {
            id,
            name,
            created_at: row.get("created_at"),
            updated_at: row.get("updated_at"),
        });
    }
    Ok(out)
}

#[tauri::command]
pub async fn get_projects(
    db: State<'_, DbState>,
    state: State<'_, AppState>,
) -> Result<Vec<Project>, String> {
    let key = state.require_key()?;
    let pool = db.get()?;
    list_projects_in_pool(&pool, key.as_bytes()).await
}

#[tauri::command]
pub async fn create_project(
    payload: super::ProjectInput,
    db: State<'_, DbState>,
    state: State<'_, AppState>,
) -> Result<Project, String> {
    let key = state.require_key()?;
    let pool = db.get()?;
    let name = payload.name.trim().to_string();
    if name.is_empty() {
        return Err("Project name is required".into());
    }

    let vault_id: String = sqlx::query_scalar("SELECT id FROM vaults LIMIT 1")
        .fetch_one(&pool)
        .await
        .map_err(crate::errors::redact_db)?;
    let id = uuid::Uuid::new_v4().to_string();
    let enc_name = encryption::maybe_encrypt(
        &Some(name.clone()),
        key.as_bytes(),
        &encryption::entry_aad(&id, "name"),
    )?;
    let now = chrono::Utc::now().to_rfc3339();

    sqlx::query(
        "INSERT INTO projects (id, vault_id, name, created_at, updated_at) VALUES (?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(&vault_id)
    .bind(&enc_name)
    .bind(&now)
    .bind(&now)
    .execute(&pool)
    .await
    .map_err(crate::errors::redact_db)?;

    Ok(Project {
        id,
        name,
        created_at: now.clone(),
        updated_at: now,
    })
}

#[tauri::command]
pub async fn update_project(
    id: String,
    payload: super::ProjectInput,
    db: State<'_, DbState>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let key = state.require_key()?;
    let pool = db.get()?;
    let name = payload.name.trim().to_string();
    if name.is_empty() {
        return Err("Project name is required".into());
    }
    let enc_name = encryption::maybe_encrypt(
        &Some(name),
        key.as_bytes(),
        &encryption::entry_aad(&id, "name"),
    )?;
    let now = chrono::Utc::now().to_rfc3339();
    let res = sqlx::query(
        "UPDATE projects SET name = ?, updated_at = ? WHERE id = ? AND deleted_at IS NULL",
    )
    .bind(&enc_name)
    .bind(&now)
    .bind(&id)
    .execute(&pool)
    .await
    .map_err(crate::errors::redact_db)?;
    if res.rows_affected() == 0 {
        return Err("Project not found".into());
    }
    Ok(())
}

/// Soft-delete a project and every active entry inside it.
#[tauri::command]
pub async fn delete_project(
    id: String,
    db: State<'_, DbState>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    state.require_authenticated()?;
    let pool = db.get()?;
    let now = chrono::Utc::now().to_rfc3339();
    let mut tx = pool.begin().await.map_err(crate::errors::redact_db)?;

    let res = sqlx::query(
        "UPDATE projects SET deleted_at = ?, updated_at = ? WHERE id = ? AND deleted_at IS NULL",
    )
    .bind(&now)
    .bind(&now)
    .bind(&id)
    .execute(&mut *tx)
    .await
    .map_err(crate::errors::redact_db)?;
    if res.rows_affected() == 0 {
        return Err("Project not found".into());
    }

    sqlx::query(
        "UPDATE entries SET deleted_at = ?, updated_at = ? WHERE project_id = ? AND deleted_at IS NULL",
    )
    .bind(&now)
    .bind(&now)
    .bind(&id)
    .execute(&mut *tx)
    .await
    .map_err(crate::errors::redact_db)?;

    tx.commit().await.map_err(crate::errors::redact_db)?;
    Ok(())
}
