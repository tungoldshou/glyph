//! CRUD for vault entries, including soft-delete / restore / favorite toggle.

use super::{
    decode_tags, encode_tags, normalize_tags, BatchUpdateInput, EntryInput, VaultEntry,
    VaultEntryDetail,
};
use crate::database::DbState;
use crate::encryption;
use crate::state::AppState;
use sqlx::Row;
use tauri::State;

/// Hard cap on how many rows the list commands will decrypt and ship over IPC.
///
/// Every returned row costs a decrypt plus a JSON serialization, and the whole
/// vector crosses the Tauri bridge at once. Without a cap, a corrupted or
/// maliciously grown database can stall the UI or exhaust memory during login.
/// Hitting the cap is a legitimate "you have too many entries" situation, so we
/// log it rather than fail the request.
const MAX_ENTRIES_FETCH: i64 = 20_000;

/// Encrypted values for the ops-asset columns, shared by create and update.
struct OpsFields {
    tags: Option<String>,
    host: Option<String>,
    port: Option<String>,
    db_engine: Option<String>,
    db_name: Option<String>,
    encrypted_ssh_key: Option<String>,
}

fn encrypt_ops_fields(id: &str, key: &[u8; 32], payload: &EntryInput) -> Result<OpsFields, String> {
    Ok(OpsFields {
        tags: encryption::maybe_encrypt(
            &encode_tags(&payload.tags),
            key,
            &encryption::entry_aad(id, "tags"),
        )?,
        host: encryption::maybe_encrypt(&payload.host, key, &encryption::entry_aad(id, "host"))?,
        port: encryption::maybe_encrypt(&payload.port, key, &encryption::entry_aad(id, "port"))?,
        db_engine: encryption::maybe_encrypt(
            &payload.db_engine,
            key,
            &encryption::entry_aad(id, "db_engine"),
        )?,
        db_name: encryption::maybe_encrypt(
            &payload.db_name,
            key,
            &encryption::entry_aad(id, "db_name"),
        )?,
        encrypted_ssh_key: match &payload.ssh_private_key_clear {
            Some(v) if !v.trim().is_empty() => Some(encryption::encrypt_aad(
                v,
                key,
                &encryption::entry_aad(id, "ssh_key"),
            )?),
            _ => None,
        },
    })
}

fn decrypt_list_row(row: &sqlx::sqlite::SqliteRow, key: &[u8; 32]) -> Result<VaultEntry, String> {
    let id: String = row.get("id");
    let title_raw: String = row.get("title");
    let username_raw: Option<String> = row.get("username");
    let url_raw: Option<String> = row.get("url");
    let category_raw: Option<String> = row.get("category");
    let tags_raw: Option<String> = row.get("tags");
    let host_raw: Option<String> = row.get("host");
    let port_raw: Option<String> = row.get("port");
    let db_engine_raw: Option<String> = row.get("db_engine");
    let db_name_raw: Option<String> = row.get("db_name");

    let tags_plain = encryption::maybe_decrypt(tags_raw, key, &encryption::entry_aad(&id, "tags"))?;

    Ok(VaultEntry {
        title: encryption::decrypt_required(&title_raw, key, &encryption::entry_aad(&id, "title"))?,
        username: encryption::maybe_decrypt(
            username_raw,
            key,
            &encryption::entry_aad(&id, "username"),
        )?,
        url: encryption::maybe_decrypt(url_raw, key, &encryption::entry_aad(&id, "url"))?,
        category: encryption::maybe_decrypt(
            category_raw,
            key,
            &encryption::entry_aad(&id, "category"),
        )?,
        project_id: row.get("project_id"),
        tags: decode_tags(tags_plain),
        host: encryption::maybe_decrypt(host_raw, key, &encryption::entry_aad(&id, "host"))?,
        port: encryption::maybe_decrypt(port_raw, key, &encryption::entry_aad(&id, "port"))?,
        db_engine: encryption::maybe_decrypt(
            db_engine_raw,
            key,
            &encryption::entry_aad(&id, "db_engine"),
        )?,
        db_name: encryption::maybe_decrypt(
            db_name_raw,
            key,
            &encryption::entry_aad(&id, "db_name"),
        )?,
        is_favorite: row.get("is_favorite"),
        deleted_at: row.get("deleted_at"),
        created_at: row.get("created_at"),
        updated_at: row.get("updated_at"),
        id,
    })
}

#[tauri::command]
pub async fn get_entries(
    db: State<'_, DbState>,
    state: State<'_, AppState>,
) -> Result<Vec<VaultEntry>, String> {
    let key = state.require_key()?;
    let pool = db.get()?;

    let rows = sqlx::query(
        "SELECT id, title, username, url, category, project_id, tags, host, port, db_engine, db_name, is_favorite, deleted_at, created_at, updated_at FROM entries WHERE deleted_at IS NULL ORDER BY updated_at DESC LIMIT ?"
    )
    .bind(MAX_ENTRIES_FETCH)
    .fetch_all(&pool)
    .await
    .map_err(crate::errors::redact_db)?;

    if rows.len() as i64 >= MAX_ENTRIES_FETCH {
        eprintln!(
            "[glyph::entries] get_entries hit the {} row cap; results are truncated",
            MAX_ENTRIES_FETCH
        );
    }

    let mut entries = Vec::with_capacity(rows.len());
    for row in rows {
        entries.push(decrypt_list_row(&row, key.as_bytes())?);
    }
    Ok(entries)
}

#[tauri::command]
pub async fn get_trash_entries(
    db: State<'_, DbState>,
    state: State<'_, AppState>,
) -> Result<Vec<VaultEntry>, String> {
    let key = state.require_key()?;
    let pool = db.get()?;

    let rows = sqlx::query(
        "SELECT id, title, username, url, category, project_id, tags, host, port, db_engine, db_name, is_favorite, deleted_at, created_at, updated_at FROM entries WHERE deleted_at IS NOT NULL ORDER BY deleted_at DESC LIMIT ?"
    )
    .bind(MAX_ENTRIES_FETCH)
    .fetch_all(&pool)
    .await
    .map_err(crate::errors::redact_db)?;

    if rows.len() as i64 >= MAX_ENTRIES_FETCH {
        eprintln!(
            "[glyph::entries] get_trash_entries hit the {} row cap; results are truncated",
            MAX_ENTRIES_FETCH
        );
    }

    let mut entries = Vec::with_capacity(rows.len());
    for row in rows {
        entries.push(decrypt_list_row(&row, key.as_bytes())?);
    }
    Ok(entries)
}

#[tauri::command]
pub async fn create_entry(
    payload: EntryInput,
    db: State<'_, DbState>,
    state: State<'_, AppState>,
) -> Result<String, String> {
    let key = state.require_key()?;
    let pool = db.get()?;

    let id = uuid::Uuid::new_v4().to_string();
    let ops = encrypt_ops_fields(&id, key.as_bytes(), &payload)?;

    let encrypted_password = encryption::encrypt_aad(
        &payload.password_clear,
        key.as_bytes(),
        &encryption::entry_aad(&id, "password"),
    )?;
    let encrypted_notes = match payload.notes_clear {
        Some(n) => Some(encryption::encrypt_aad(
            &n,
            key.as_bytes(),
            &encryption::entry_aad(&id, "notes"),
        )?),
        None => None,
    };
    let encrypted_totp_secret = match payload.totp_secret_clear {
        Some(t) => Some(encryption::encrypt_aad(
            &t,
            key.as_bytes(),
            &encryption::entry_aad(&id, "totp"),
        )?),
        None => None,
    };

    let enc_title = encryption::encrypt_required(
        &payload.title,
        key.as_bytes(),
        &encryption::entry_aad(&id, "title"),
    )?;
    let enc_username = encryption::maybe_encrypt(
        &payload.username,
        key.as_bytes(),
        &encryption::entry_aad(&id, "username"),
    )?;
    let enc_url = encryption::maybe_encrypt(
        &payload.url,
        key.as_bytes(),
        &encryption::entry_aad(&id, "url"),
    )?;
    let enc_category = encryption::maybe_encrypt(
        &payload.category,
        key.as_bytes(),
        &encryption::entry_aad(&id, "category"),
    )?;

    let vault_id: String = sqlx::query_scalar("SELECT id FROM vaults LIMIT 1")
        .fetch_one(&pool)
        .await
        .map_err(crate::errors::redact_db)?;
    let mut conn = pool.acquire().await.map_err(crate::errors::redact_db)?;
    let project_id = crate::commands::resolve_project_id(
        &mut conn,
        &vault_id,
        payload.project_id.as_deref(),
    )
    .await?;
    drop(conn);

    crate::commands::insert_entry_row(
        &pool,
        &crate::commands::NewEntryRow {
            id: id.clone(),
            vault_id,
            title: enc_title,
            username: enc_username,
            encrypted_password,
            encrypted_notes,
            encrypted_totp_secret,
            url: enc_url,
            category: enc_category,
            is_favorite: payload.is_favorite,
            tags: ops.tags,
            host: ops.host,
            port: ops.port,
            db_engine: ops.db_engine,
            db_name: ops.db_name,
            encrypted_ssh_key: ops.encrypted_ssh_key,
            project_id: Some(project_id),
        },
    )
    .await?;

    Ok(id)
}

#[tauri::command]
pub async fn update_entry(
    id: String,
    payload: EntryInput,
    db: State<'_, DbState>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let key = state.require_key()?;
    let pool = db.get()?;
    let ops = encrypt_ops_fields(&id, key.as_bytes(), &payload)?;

    let encrypted_password = encryption::encrypt_aad(
        &payload.password_clear,
        key.as_bytes(),
        &encryption::entry_aad(&id, "password"),
    )?;
    let encrypted_notes = match payload.notes_clear {
        Some(n) => Some(encryption::encrypt_aad(
            &n,
            key.as_bytes(),
            &encryption::entry_aad(&id, "notes"),
        )?),
        None => None,
    };
    let encrypted_totp_secret = match payload.totp_secret_clear {
        Some(t) => Some(encryption::encrypt_aad(
            &t,
            key.as_bytes(),
            &encryption::entry_aad(&id, "totp"),
        )?),
        None => None,
    };

    let enc_title = encryption::encrypt_required(
        &payload.title,
        key.as_bytes(),
        &encryption::entry_aad(&id, "title"),
    )?;
    let enc_username = encryption::maybe_encrypt(
        &payload.username,
        key.as_bytes(),
        &encryption::entry_aad(&id, "username"),
    )?;
    let enc_url = encryption::maybe_encrypt(
        &payload.url,
        key.as_bytes(),
        &encryption::entry_aad(&id, "url"),
    )?;
    let enc_category = encryption::maybe_encrypt(
        &payload.category,
        key.as_bytes(),
        &encryption::entry_aad(&id, "category"),
    )?;

    let now = chrono::Utc::now().to_rfc3339();
    let vault_id: String = sqlx::query_scalar("SELECT id FROM vaults LIMIT 1")
        .fetch_one(&pool)
        .await
        .map_err(crate::errors::redact_db)?;
    let mut conn = pool.acquire().await.map_err(crate::errors::redact_db)?;
    let project_id = crate::commands::resolve_project_id(
        &mut conn,
        &vault_id,
        payload.project_id.as_deref(),
    )
    .await?;
    drop(conn);

    sqlx::query(
        r#"
        UPDATE entries
        SET title = ?, username = ?, encrypted_password = ?, encrypted_notes = ?, encrypted_totp_secret = ?, url = ?, category = ?, is_favorite = ?, tags = ?, host = ?, port = ?, db_engine = ?, db_name = ?, encrypted_ssh_key = ?, project_id = ?, updated_at = ?
        WHERE id = ?
        "#
    )
    .bind(enc_title)
    .bind(enc_username)
    .bind(encrypted_password)
    .bind(encrypted_notes)
    .bind(encrypted_totp_secret)
    .bind(enc_url)
    .bind(enc_category)
    .bind(payload.is_favorite)
    .bind(ops.tags)
    .bind(ops.host)
    .bind(ops.port)
    .bind(ops.db_engine)
    .bind(ops.db_name)
    .bind(ops.encrypted_ssh_key)
    .bind(project_id)
    .bind(now)
    .bind(id)
    .execute(&pool)
    .await
    .map_err(crate::errors::redact_db)?;

    Ok(())
}

#[tauri::command]
pub async fn get_entry(
    id: String,
    db: State<'_, DbState>,
    state: State<'_, AppState>,
) -> Result<VaultEntryDetail, String> {
    let key = state.require_key()?;
    let pool = db.get()?;

    let row = sqlx::query(
        "SELECT id, title, username, encrypted_password, encrypted_notes, encrypted_totp_secret, url, category, project_id, tags, host, port, db_engine, db_name, encrypted_ssh_key, is_favorite, deleted_at, created_at, updated_at FROM entries WHERE id = ?"
    )
    .bind(&id)
    .fetch_optional(&pool)
    .await
    .map_err(crate::errors::redact_db)?
    .ok_or("Entry not found")?;

    let encrypted_password: String = row.get("encrypted_password");
    let encrypted_notes: Option<String> = row.get("encrypted_notes");
    let encrypted_totp_secret: Option<String> = row.get("encrypted_totp_secret");

    let password_decrypted = encryption::decrypt_aad(
        &encrypted_password,
        key.as_bytes(),
        &encryption::entry_aad(&id, "password"),
    )?;
    let notes_decrypted = match encrypted_notes {
        Some(en) => Some(encryption::decrypt_aad(
            &en,
            key.as_bytes(),
            &encryption::entry_aad(&id, "notes"),
        )?),
        None => None,
    };
    let totp_secret_decrypted = match encrypted_totp_secret {
        Some(et) => Some(encryption::decrypt_aad(
            &et,
            key.as_bytes(),
            &encryption::entry_aad(&id, "totp"),
        )?),
        None => None,
    };

    let encrypted_ssh_key: Option<String> = row.get("encrypted_ssh_key");
    let ssh_private_key_decrypted = match encrypted_ssh_key {
        Some(ek) => Some(encryption::decrypt_aad(
            &ek,
            key.as_bytes(),
            &encryption::entry_aad(&id, "ssh_key"),
        )?),
        None => None,
    };

    let title_raw: String = row.get("title");
    let username_raw: Option<String> = row.get("username");
    let url_raw: Option<String> = row.get("url");
    let category_raw: Option<String> = row.get("category");
    let tags_raw: Option<String> = row.get("tags");
    let host_raw: Option<String> = row.get("host");
    let port_raw: Option<String> = row.get("port");
    let db_engine_raw: Option<String> = row.get("db_engine");
    let db_name_raw: Option<String> = row.get("db_name");

    let tags_plain = encryption::maybe_decrypt(
        tags_raw,
        key.as_bytes(),
        &encryption::entry_aad(&id, "tags"),
    )?;

    Ok(VaultEntryDetail {
        id: row.get("id"),
        title: encryption::decrypt_required(
            &title_raw,
            key.as_bytes(),
            &encryption::entry_aad(&id, "title"),
        )?,
        username: encryption::maybe_decrypt(
            username_raw,
            key.as_bytes(),
            &encryption::entry_aad(&id, "username"),
        )?,
        password_decrypted,
        notes_decrypted,
        totp_secret_decrypted,
        url: encryption::maybe_decrypt(
            url_raw,
            key.as_bytes(),
            &encryption::entry_aad(&id, "url"),
        )?,
        category: encryption::maybe_decrypt(
            category_raw,
            key.as_bytes(),
            &encryption::entry_aad(&id, "category"),
        )?,
        project_id: row.get("project_id"),
        tags: decode_tags(tags_plain),
        host: encryption::maybe_decrypt(
            host_raw,
            key.as_bytes(),
            &encryption::entry_aad(&id, "host"),
        )?,
        port: encryption::maybe_decrypt(
            port_raw,
            key.as_bytes(),
            &encryption::entry_aad(&id, "port"),
        )?,
        db_engine: encryption::maybe_decrypt(
            db_engine_raw,
            key.as_bytes(),
            &encryption::entry_aad(&id, "db_engine"),
        )?,
        db_name: encryption::maybe_decrypt(
            db_name_raw,
            key.as_bytes(),
            &encryption::entry_aad(&id, "db_name"),
        )?,
        ssh_private_key_decrypted,
        is_favorite: row.get("is_favorite"),
        deleted_at: row.get("deleted_at"),
        created_at: row.get("created_at"),
        updated_at: row.get("updated_at"),
    })
}

/// Apply tag/category updates to many entries in one transaction.
pub async fn batch_update_entries_in_pool(
    pool: &sqlx::SqlitePool,
    key: &[u8; 32],
    payload: &BatchUpdateInput,
) -> Result<u32, String> {
    let add_tags = normalize_tags(&payload.add_tags);
    let remove_tags = normalize_tags(&payload.remove_tags);
    let category_plain: Option<&str> = match payload.category.as_deref() {
        Some(cat) if !cat.trim().is_empty() => Some(cat.trim()),
        _ => None,
    };
    let project_plain: Option<&str> = match payload.project_id.as_deref() {
        Some(project) if !project.trim().is_empty() => Some(project.trim()),
        _ => None,
    };

    if payload.ids.is_empty()
        || (add_tags.is_empty()
            && remove_tags.is_empty()
            && category_plain.is_none()
            && project_plain.is_none())
    {
        return Ok(0);
    }

    let mut seen_ids = std::collections::HashSet::with_capacity(payload.ids.len());
    let now = chrono::Utc::now().to_rfc3339();
    let mut tx = pool.begin().await.map_err(crate::errors::redact_db)?;

    if let Some(project_id) = project_plain {
        let exists = sqlx::query_scalar::<_, String>(
            "SELECT id FROM projects WHERE id = ? AND deleted_at IS NULL",
        )
        .bind(project_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(crate::errors::redact_db)?;
        if exists.is_none() {
            return Err("Project not found".into());
        }
    }

    let mut updated = 0u32;

    for id in &payload.ids {
        if !seen_ids.insert(id.as_str()) {
            continue;
        }
        let row = sqlx::query(
            "SELECT tags, category, project_id FROM entries WHERE id = ? AND deleted_at IS NULL",
        )
        .bind(id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(crate::errors::redact_db)?;
        let Some(row) = row else {
            continue;
        };

        let tags_raw: Option<String> = row.get("tags");
        let tags_plain =
            encryption::maybe_decrypt(tags_raw, key, &encryption::entry_aad(id, "tags"))?;
        let mut merged = decode_tags(tags_plain);
        merged.extend(add_tags.iter().cloned());
        if !remove_tags.is_empty() {
            merged.retain(|tag| !remove_tags.contains(tag));
        }
        let tags = normalize_tags(&merged);
        let enc_tags = encryption::maybe_encrypt(
            &encode_tags(&tags),
            key,
            &encryption::entry_aad(id, "tags"),
        )?;

        let enc_category: Option<String> = match category_plain {
            Some(cat) => encryption::maybe_encrypt(
                &Some(cat.to_string()),
                key,
                &encryption::entry_aad(id, "category"),
            )?,
            None => row.get("category"),
        };
        let project_id: Option<String> = match project_plain {
            Some(project) => Some(project.to_string()),
            None => row.get("project_id"),
        };

        sqlx::query(
            "UPDATE entries SET tags = ?, category = ?, project_id = ?, updated_at = ? WHERE id = ?",
        )
        .bind(&enc_tags)
        .bind(&enc_category)
        .bind(&project_id)
        .bind(&now)
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(crate::errors::redact_db)?;
        updated += 1;
    }

    tx.commit().await.map_err(crate::errors::redact_db)?;
    Ok(updated)
}

#[tauri::command]
pub async fn batch_update_entries(
    payload: BatchUpdateInput,
    db: State<'_, DbState>,
    state: State<'_, AppState>,
) -> Result<u32, String> {
    let key = state.require_key()?;
    let pool = db.get()?;
    batch_update_entries_in_pool(&pool, key.as_bytes(), &payload).await
}

// Soft delete — sets deleted_at instead of removing the row.
#[tauri::command]
pub async fn delete_entry(
    id: String,
    db: State<'_, DbState>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    state.require_authenticated()?;
    let pool = db.get()?;

    let now = chrono::Utc::now().to_rfc3339();

    // Keep updated_at in step with deleted_at: the list is ordered by
    // updated_at, and a soft delete that left it stale would sort the entry by
    // its last edit instead of by when it was actually removed.
    sqlx::query("UPDATE entries SET deleted_at = ?, updated_at = ? WHERE id = ?")
        .bind(&now)
        .bind(&now)
        .bind(id)
        .execute(&pool)
        .await
        .map_err(crate::errors::redact_db)?;

    Ok(())
}

#[tauri::command]
pub async fn restore_entry(
    id: String,
    db: State<'_, DbState>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    state.require_authenticated()?;
    let pool = db.get()?;

    let now = chrono::Utc::now().to_rfc3339();

    sqlx::query("UPDATE entries SET deleted_at = NULL, updated_at = ? WHERE id = ?")
        .bind(&now)
        .bind(id)
        .execute(&pool)
        .await
        .map_err(crate::errors::redact_db)?;

    Ok(())
}

#[tauri::command]
pub async fn permanent_delete_entry(
    id: String,
    db: State<'_, DbState>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    state.require_authenticated()?;
    let pool = db.get()?;

    sqlx::query("DELETE FROM entries WHERE id = ?")
        .bind(id)
        .execute(&pool)
        .await
        .map_err(crate::errors::redact_db)?;

    Ok(())
}

#[tauri::command]
pub async fn toggle_favorite(
    id: String,
    is_favorite: bool,
    db: State<'_, DbState>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    state.require_authenticated()?;
    let pool = db.get()?;

    let now = chrono::Utc::now().to_rfc3339();

    sqlx::query("UPDATE entries SET is_favorite = ?, updated_at = ? WHERE id = ?")
        .bind(is_favorite)
        .bind(&now)
        .bind(id)
        .execute(&pool)
        .await
        .map_err(crate::errors::redact_db)?;

    Ok(())
}
