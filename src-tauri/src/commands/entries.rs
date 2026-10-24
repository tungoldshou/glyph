//! CRUD for vault entries, including soft-delete / restore / favorite toggle.

use super::{EntryInput, VaultEntry, VaultEntryDetail};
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

#[tauri::command]
pub async fn get_entries(
    db: State<'_, DbState>,
    state: State<'_, AppState>,
) -> Result<Vec<VaultEntry>, String> {
    let key = state.require_key()?;
    let pool = db.get()?;

    let rows = sqlx::query(
        "SELECT id, title, username, url, category, is_favorite, deleted_at, created_at, updated_at FROM entries WHERE deleted_at IS NULL ORDER BY updated_at DESC LIMIT ?"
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
        let id: String = row.get("id");
        let title_raw: String = row.get("title");
        let username_raw: Option<String> = row.get("username");
        let url_raw: Option<String> = row.get("url");
        let category_raw: Option<String> = row.get("category");
        entries.push(VaultEntry {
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
            is_favorite: row.get("is_favorite"),
            deleted_at: row.get("deleted_at"),
            created_at: row.get("created_at"),
            updated_at: row.get("updated_at"),
            id,
        });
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
        "SELECT id, title, username, url, category, is_favorite, deleted_at, created_at, updated_at FROM entries WHERE deleted_at IS NOT NULL ORDER BY deleted_at DESC LIMIT ?"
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
        let id: String = row.get("id");
        let title_raw: String = row.get("title");
        let username_raw: Option<String> = row.get("username");
        let url_raw: Option<String> = row.get("url");
        let category_raw: Option<String> = row.get("category");
        entries.push(VaultEntry {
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
            is_favorite: row.get("is_favorite"),
            deleted_at: row.get("deleted_at"),
            created_at: row.get("created_at"),
            updated_at: row.get("updated_at"),
            id,
        });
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

    sqlx::query(
        r#"
        UPDATE entries
        SET title = ?, username = ?, encrypted_password = ?, encrypted_notes = ?, encrypted_totp_secret = ?, url = ?, category = ?, is_favorite = ?, updated_at = ?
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
        "SELECT id, title, username, encrypted_password, encrypted_notes, encrypted_totp_secret, url, category, is_favorite, deleted_at, created_at, updated_at FROM entries WHERE id = ?"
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

    let title_raw: String = row.get("title");
    let username_raw: Option<String> = row.get("username");
    let url_raw: Option<String> = row.get("url");
    let category_raw: Option<String> = row.get("category");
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
        is_favorite: row.get("is_favorite"),
        deleted_at: row.get("deleted_at"),
        created_at: row.get("created_at"),
        updated_at: row.get("updated_at"),
    })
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
