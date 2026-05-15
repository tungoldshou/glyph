use tauri::State;
use crate::database::DbState;
use crate::state::{AppState, EncryptionKey};
use crate::encryption;
use sqlx::Row;

#[derive(serde::Serialize, serde::Deserialize, sqlx::FromRow)]
pub struct VaultEntry {
    pub id: String,
    pub title: String,
    pub username: Option<String>,
    pub url: Option<String>,
    pub category: Option<String>,
    pub is_favorite: bool,
    pub deleted_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(serde::Serialize, serde::Deserialize, sqlx::FromRow)]
pub struct VaultEntryDetail {
    pub id: String,
    pub title: String,
    pub username: Option<String>,
    pub password_decrypted: String,
    pub notes_decrypted: Option<String>,
    pub totp_secret_decrypted: Option<String>,
    pub url: Option<String>,
    pub category: Option<String>,
    pub is_favorite: bool,
    pub deleted_at: Option<String>,
    pub updated_at: String,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EntryInput {
    pub title: String,
    pub username: Option<String>,
    pub password_clear: String,
    pub notes_clear: Option<String>,
    pub totp_secret_clear: Option<String>,
    pub url: Option<String>,
    pub category: Option<String>,
    pub is_favorite: bool,
}

#[tauri::command]
pub async fn is_initialized(db: State<'_, DbState>) -> Result<bool, String> {
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM vaults")
        .fetch_one(&db.pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(count > 0)
}

#[tauri::command]
pub async fn register_user(
    password: String, 
    db: State<'_, DbState>
) -> Result<(), String> {
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM vaults")
        .fetch_one(&db.pool)
        .await
        .map_err(|e| e.to_string())?;

    if count > 0 {
        return Err("Vault already initialized".into());
    }

    let hash = encryption::hash_password(&password)?;
    let key_salt = encryption::generate_salt_v2();

    let id = uuid::Uuid::new_v4().to_string();
    
    sqlx::query("INSERT INTO vaults (id, name, master_hash, key_salt) VALUES (?, ?, ?, ?)")
        .bind(id)
        .bind("Default Vault")
        .bind(hash)
        .bind(key_salt)
        .execute(&db.pool)
        .await
        .map_err(|e| e.to_string())?;

    Ok(())
}

#[tauri::command]
pub async fn login(
    password: String,
    state: State<'_, AppState>,
    db: State<'_, DbState>
) -> Result<bool, String> {
    let row = sqlx::query("SELECT master_hash, key_salt FROM vaults LIMIT 1")
        .fetch_optional(&db.pool)
        .await
        .map_err(|e| e.to_string())?;

    let (hash, key_salt): (String, String) = match row {
        Some(r) => (r.get("master_hash"), r.get("key_salt")),
        None => return Err("Vault not initialized".into()),
    };

    if encryption::verify_password(&password, &hash) {
        let key = encryption::derive_key(&password, &key_salt)?;
        *state.key.lock().unwrap() = Some(EncryptionKey::new(key));
        return Ok(true);
    }

    Ok(false)
}

#[tauri::command]
pub async fn logout(state: State<'_, AppState>) -> Result<(), String> {
    let mut guard = state.key.lock().unwrap();
    *guard = None;
    Ok(())
}

#[tauri::command]
pub async fn get_entries(
    db: State<'_, DbState>,
    state: State<'_, AppState>
) -> Result<Vec<VaultEntry>, String> {
    {
        let guard = state.key.lock().unwrap();
        guard.as_ref().ok_or("Unauthorized")?;
    }

    let rows = sqlx::query(
        "SELECT id, title, username, url, category, is_favorite, deleted_at, created_at, updated_at FROM entries WHERE deleted_at IS NULL ORDER BY updated_at DESC"
    )
    .fetch_all(&db.pool)
    .await
    .map_err(|e| e.to_string())?;

    let entries = rows.into_iter().map(|row| VaultEntry {
        id: row.get("id"),
        title: row.get("title"),
        username: row.get("username"),
        url: row.get("url"),
        category: row.get("category"),
        is_favorite: row.get("is_favorite"),
        deleted_at: row.get("deleted_at"),
        created_at: row.get("created_at"),
        updated_at: row.get("updated_at"),
    }).collect();

    Ok(entries)
}

#[tauri::command]
pub async fn get_trash_entries(
    db: State<'_, DbState>,
    state: State<'_, AppState>
) -> Result<Vec<VaultEntry>, String> {
    {
        let guard = state.key.lock().unwrap();
        guard.as_ref().ok_or("Unauthorized")?;
    }

    let rows = sqlx::query(
        "SELECT id, title, username, url, category, is_favorite, deleted_at, created_at, updated_at FROM entries WHERE deleted_at IS NOT NULL ORDER BY deleted_at DESC"
    )
    .fetch_all(&db.pool)
    .await
    .map_err(|e| e.to_string())?;

    let entries = rows.into_iter().map(|row| VaultEntry {
        id: row.get("id"),
        title: row.get("title"),
        username: row.get("username"),
        url: row.get("url"),
        category: row.get("category"),
        is_favorite: row.get("is_favorite"),
        deleted_at: row.get("deleted_at"),
        created_at: row.get("created_at"),
        updated_at: row.get("updated_at"),
    }).collect();

    Ok(entries)
}

#[tauri::command]
pub async fn create_entry(
    payload: EntryInput,
    db: State<'_, DbState>,
    state: State<'_, AppState>
) -> Result<String, String> {
    let key = {
        let guard = state.key.lock().unwrap();
        *guard.as_ref().ok_or("Unauthorized")?.as_bytes()
    };

    let encrypted_password = encryption::encrypt(&payload.password_clear, &key)?;
    let encrypted_notes = match payload.notes_clear {
        Some(n) => Some(encryption::encrypt(&n, &key)?),
        None => None,
    };
    let encrypted_totp_secret = match payload.totp_secret_clear {
        Some(t) => Some(encryption::encrypt(&t, &key)?),
        None => None,
    };

    let id = uuid::Uuid::new_v4().to_string();
    let vault_id: String = sqlx::query_scalar("SELECT id FROM vaults LIMIT 1")
        .fetch_one(&db.pool)
        .await
        .map_err(|e| e.to_string())?;

    sqlx::query(
        r#"
        INSERT INTO entries (id, vault_id, title, username, encrypted_password, encrypted_notes, encrypted_totp_secret, url, category, is_favorite)
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        "#
    )
    .bind(&id)
    .bind(vault_id)
    .bind(payload.title)
    .bind(payload.username)
    .bind(encrypted_password)
    .bind(encrypted_notes)
    .bind(encrypted_totp_secret)
    .bind(payload.url)
    .bind(payload.category)
    .bind(payload.is_favorite)
    .execute(&db.pool)
    .await
    .map_err(|e| e.to_string())?;

    Ok(id)
}

#[tauri::command]
pub async fn update_entry(
    id: String,
    payload: EntryInput,
    db: State<'_, DbState>,
    state: State<'_, AppState>
) -> Result<(), String> {
    let key = {
        let guard = state.key.lock().unwrap();
        *guard.as_ref().ok_or("Unauthorized")?.as_bytes()
    };

    let encrypted_password = encryption::encrypt(&payload.password_clear, &key)?;
    let encrypted_notes = match payload.notes_clear {
        Some(n) => Some(encryption::encrypt(&n, &key)?),
        None => None,
    };
    let encrypted_totp_secret = match payload.totp_secret_clear {
        Some(t) => Some(encryption::encrypt(&t, &key)?),
        None => None,
    };

    let now = chrono::Utc::now().to_rfc3339();

    sqlx::query(
        r#"
        UPDATE entries
        SET title = ?, username = ?, encrypted_password = ?, encrypted_notes = ?, encrypted_totp_secret = ?, url = ?, category = ?, is_favorite = ?, updated_at = ?
        WHERE id = ?
        "#
    )
    .bind(payload.title)
    .bind(payload.username)
    .bind(encrypted_password)
    .bind(encrypted_notes)
    .bind(encrypted_totp_secret)
    .bind(payload.url)
    .bind(payload.category)
    .bind(payload.is_favorite)
    .bind(now)
    .bind(id)
    .execute(&db.pool)
    .await
    .map_err(|e| e.to_string())?;

    Ok(())
}

#[tauri::command]
pub async fn get_entry(
    id: String,
    db: State<'_, DbState>,
    state: State<'_, AppState>
) -> Result<VaultEntryDetail, String> {
    let key = {
        let guard = state.key.lock().unwrap();
        *guard.as_ref().ok_or("Unauthorized")?.as_bytes()
    };

    let row = sqlx::query(
        "SELECT id, title, username, encrypted_password, encrypted_notes, encrypted_totp_secret, url, category, is_favorite, deleted_at, updated_at FROM entries WHERE id = ?"
    )
    .bind(&id)
    .fetch_optional(&db.pool)
    .await
    .map_err(|e| e.to_string())?
    .ok_or("Entry not found")?;

    let encrypted_password: String = row.get("encrypted_password");
    let encrypted_notes: Option<String> = row.get("encrypted_notes");
    let encrypted_totp_secret: Option<String> = row.get("encrypted_totp_secret");

    let password_decrypted = encryption::decrypt(&encrypted_password, &key)?;
    let notes_decrypted = match encrypted_notes {
        Some(en) => Some(encryption::decrypt(&en, &key)?),
        None => None,
    };
    let totp_secret_decrypted = match encrypted_totp_secret {
        Some(et) => Some(encryption::decrypt(&et, &key)?),
        None => None,
    };

    Ok(VaultEntryDetail {
        id: row.get("id"),
        title: row.get("title"),
        username: row.get("username"),
        password_decrypted,
        notes_decrypted,
        totp_secret_decrypted,
        url: row.get("url"),
        category: row.get("category"),
        is_favorite: row.get("is_favorite"),
        deleted_at: row.get("deleted_at"),
        updated_at: row.get("updated_at"), 
    })
}

// Soft Delete
#[tauri::command]
pub async fn delete_entry(
    id: String,
    db: State<'_, DbState>,
    state: State<'_, AppState>
) -> Result<(), String> {
    {
        if state.key.lock().unwrap().is_none() {
            return Err("Unauthorized".into());
        }
    }

    let now = chrono::Utc::now().to_rfc3339();

    sqlx::query("UPDATE entries SET deleted_at = ? WHERE id = ?")
        .bind(now)
        .bind(id)
        .execute(&db.pool)
        .await
        .map_err(|e| e.to_string())?;

    Ok(())
}

#[tauri::command]
pub async fn restore_entry(
    id: String,
    db: State<'_, DbState>,
    state: State<'_, AppState>
) -> Result<(), String> {
    {
        if state.key.lock().unwrap().is_none() {
            return Err("Unauthorized".into());
        }
    }

    sqlx::query("UPDATE entries SET deleted_at = NULL WHERE id = ?")
        .bind(id)
        .execute(&db.pool)
        .await
        .map_err(|e| e.to_string())?;

    Ok(())
}

#[tauri::command]
pub async fn permanent_delete_entry(
    id: String,
    db: State<'_, DbState>,
    state: State<'_, AppState>
) -> Result<(), String> {
    {
        if state.key.lock().unwrap().is_none() {
            return Err("Unauthorized".into());
        }
    }

    sqlx::query("DELETE FROM entries WHERE id = ?")
        .bind(id)
        .execute(&db.pool)
        .await
        .map_err(|e| e.to_string())?;

    Ok(())
}

#[tauri::command]
pub async fn toggle_favorite(
    id: String,
    is_favorite: bool,
    db: State<'_, DbState>,
    state: State<'_, AppState>
) -> Result<(), String> {
    {
        if state.key.lock().unwrap().is_none() {
            return Err("Unauthorized".into());
        }
    }

    sqlx::query("UPDATE entries SET is_favorite = ? WHERE id = ?")
        .bind(is_favorite)
        .bind(id)
        .execute(&db.pool)
        .await
        .map_err(|e| e.to_string())?;

    Ok(())
}

#[tauri::command]
pub async fn export_entries(
    db: State<'_, DbState>,
    state: State<'_, AppState>
) -> Result<String, String> {
    let key = {
        let guard = state.key.lock().unwrap();
        *guard.as_ref().ok_or("Unauthorized")?.as_bytes()
    };

    let rows = sqlx::query(
        "SELECT title, username, encrypted_password, encrypted_notes, encrypted_totp_secret, url, category FROM entries"
    )
    .fetch_all(&db.pool)
    .await
    .map_err(|e| e.to_string())?;

    let mut wtr = csv::Writer::from_writer(vec![]);

    // Write header
    wtr.write_record(["title", "username", "password", "notes", "totp", "url", "category"])
        .map_err(|e| e.to_string())?;

    for row in rows {
        let title: String = row.get("title");
        let username: Option<String> = row.get("username");
        let encrypted_password: String = row.get("encrypted_password");
        let encrypted_notes: Option<String> = row.get("encrypted_notes");
        let encrypted_totp_secret: Option<String> = row.get("encrypted_totp_secret");
        let url: Option<String> = row.get("url");
        let category: Option<String> = row.get("category");

        let password = encryption::decrypt(&encrypted_password, &key)?;
        let notes = match encrypted_notes {
            Some(n) => encryption::decrypt(&n, &key)?,
            None => "".to_string(),
        };
        let totp = match encrypted_totp_secret {
            Some(t) => encryption::decrypt(&t, &key)?,
            None => "".to_string(),
        };

        wtr.write_record(&[
            title,
            username.unwrap_or_default(),
            password,
            notes,
            totp,
            url.unwrap_or_default(),
            category.unwrap_or_default(),
        ]).map_err(|e| e.to_string())?;
    }

    let data = String::from_utf8(wtr.into_inner().map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;

    Ok(data)
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportPreviewItem {
    pub title: String,
    pub username: Option<String>,
    pub url: Option<String>,
    pub category: Option<String>,
    pub has_totp: bool,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportPreviewError {
    pub row: usize,
    pub message: String,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportPreview {
    pub valid: Vec<ImportPreviewItem>,
    pub errors: Vec<ImportPreviewError>,
}

fn opt_string(s: &str) -> Option<String> {
    if s.is_empty() { None } else { Some(s.to_string()) }
}

#[tauri::command]
pub async fn preview_import_entries(csv_data: String) -> Result<ImportPreview, String> {
    let mut rdr = csv::Reader::from_reader(csv_data.as_bytes());
    let mut valid = Vec::new();
    let mut errors = Vec::new();

    for (idx, result) in rdr.records().enumerate() {
        let row_num = idx + 2; // header is row 1, data starts at row 2
        match result {
            Err(e) => {
                errors.push(ImportPreviewError { row: row_num, message: e.to_string() });
                continue;
            }
            Ok(record) => {
                if record.len() < 3 {
                    errors.push(ImportPreviewError { row: row_num, message: format!("Need at least 3 columns (title, username, password); got {}", record.len()) });
                    continue;
                }
                let title = record.get(0).unwrap_or("").trim().to_string();
                if title.is_empty() {
                    errors.push(ImportPreviewError { row: row_num, message: "Title is empty".into() });
                    continue;
                }
                let password = record.get(2).unwrap_or("");
                if password.is_empty() {
                    errors.push(ImportPreviewError { row: row_num, message: "Password is empty".into() });
                    continue;
                }
                valid.push(ImportPreviewItem {
                    title,
                    username: record.get(1).and_then(|s| opt_string(s)),
                    url: record.get(5).and_then(|s| opt_string(s)),
                    category: record.get(6).and_then(|s| opt_string(s)),
                    has_totp: record.get(4).map(|s| !s.is_empty()).unwrap_or(false),
                });
            }
        }
    }

    Ok(ImportPreview { valid, errors })
}

#[tauri::command]
pub async fn import_entries(
    csv_data: String,
    db: State<'_, DbState>,
    state: State<'_, AppState>
) -> Result<usize, String> {
    let key = {
        let guard = state.key.lock().unwrap();
        *guard.as_ref().ok_or("Unauthorized")?.as_bytes()
    };

    let vault_id: String = sqlx::query_scalar("SELECT id FROM vaults LIMIT 1")
        .fetch_one(&db.pool)
        .await
        .map_err(|e| e.to_string())?;

    let mut rdr = csv::Reader::from_reader(csv_data.as_bytes());
    let mut count = 0;

    // Skip bad rows silently — user already saw them in preview.
    for result in rdr.records() {
        let record = match result {
            Ok(r) => r,
            Err(_) => continue,
        };
        if record.len() < 3 { continue; }
        let title = record.get(0).unwrap_or("").trim().to_string();
        if title.is_empty() { continue; }
        let password_clear = record.get(2).unwrap_or("").to_string();
        if password_clear.is_empty() { continue; }

        let username = record.get(1).and_then(|s| opt_string(s));
        let notes_clear = record.get(3).and_then(|s| opt_string(s));
        let totp_secret_clear = record.get(4).and_then(|s| opt_string(s));
        let url = record.get(5).and_then(|s| opt_string(s));
        let category = record.get(6).and_then(|s| opt_string(s));

        let encrypted_password = encryption::encrypt(&password_clear, &key)?;
        let encrypted_notes = match notes_clear {
            Some(n) => Some(encryption::encrypt(&n, &key)?),
            None => None,
        };
        let encrypted_totp_secret = match totp_secret_clear {
            Some(t) => Some(encryption::encrypt(&t, &key)?),
            None => None,
        };

        let id = uuid::Uuid::new_v4().to_string();

        sqlx::query(
            r#"
            INSERT INTO entries (id, vault_id, title, username, encrypted_password, encrypted_notes, encrypted_totp_secret, url, category)
            VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
            "#
        )
        .bind(&id)
        .bind(&vault_id)
        .bind(title)
        .bind(username)
        .bind(encrypted_password)
        .bind(encrypted_notes)
        .bind(encrypted_totp_secret)
        .bind(url)
        .bind(category)
        .execute(&db.pool)
        .await
        .map_err(|e| e.to_string())?;

        count += 1;
    }

    Ok(count)
}

#[tauri::command]
pub async fn change_master_password(
    old_password: String,
    new_password: String,
    db: State<'_, DbState>,
    state: State<'_, AppState>
) -> Result<(), String> {
    // 1. Fetch current vault info
    let row = sqlx::query("SELECT id, master_hash, key_salt FROM vaults LIMIT 1")
        .fetch_optional(&db.pool)
        .await
        .map_err(|e| e.to_string())?;

    let (vault_id, current_hash, current_salt): (String, String, String) = match row {
        Some(r) => (r.get("id"), r.get("master_hash"), r.get("key_salt")),
        None => return Err("Vault not initialized".into()),
    };

    // 2. Verify old password
    if !encryption::verify_password(&old_password, &current_hash) {
        return Err("Incorrect old password".into());
    }

    // 3. Derive keys
    let old_key = encryption::derive_key(&old_password, &current_salt)?;

    let new_salt = encryption::generate_salt_v2();
    let new_key = encryption::derive_key(&new_password, &new_salt)?;
    let new_hash = encryption::hash_password(&new_password)?;

    // 4. Fetch all entries to re-encrypt
    let rows = sqlx::query("SELECT id, encrypted_password, encrypted_notes, encrypted_totp_secret FROM entries")
        .fetch_all(&db.pool)
        .await
        .map_err(|e| e.to_string())?;

    let mut updates = Vec::new();

    for row in rows {
        let id: String = row.get("id");
        
        // Decrypt with old key
        let pwd_enc: String = row.get("encrypted_password");
        let pwd_dec = encryption::decrypt(&pwd_enc, &old_key)?;

        let notes_enc: Option<String> = row.get("encrypted_notes");
        let notes_dec = match notes_enc {
            Some(enc) => Some(encryption::decrypt(&enc, &old_key)?),
            None => None,
        };

        let totp_enc: Option<String> = row.get("encrypted_totp_secret");
        let totp_dec = match totp_enc {
            Some(enc) => Some(encryption::decrypt(&enc, &old_key)?),
            None => None,
        };

        // Re-encrypt with new key
        let new_pwd_enc = encryption::encrypt(&pwd_dec, &new_key)?;
        let new_notes_enc = match notes_dec {
            Some(dec) => Some(encryption::encrypt(&dec, &new_key)?),
            None => None,
        };
        let new_totp_enc = match totp_dec {
            Some(dec) => Some(encryption::encrypt(&dec, &new_key)?),
            None => None,
        };

        updates.push((id, new_pwd_enc, new_notes_enc, new_totp_enc));
    }

    // 5. Transaction
    let mut tx = db.pool.begin().await.map_err(|e| e.to_string())?;

    // Update Vault
    sqlx::query("UPDATE vaults SET master_hash = ?, key_salt = ? WHERE id = ?")
        .bind(&new_hash)
        .bind(&new_salt)
        .bind(&vault_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;

    // Update Entries
    for (id, pwd, notes, totp) in updates {
        sqlx::query("UPDATE entries SET encrypted_password = ?, encrypted_notes = ?, encrypted_totp_secret = ?, updated_at = datetime('now') WHERE id = ?")
            .bind(pwd)
            .bind(notes)
            .bind(totp)
            .bind(id)
            .execute(&mut *tx)
            .await
            .map_err(|e| e.to_string())?;
    }

    tx.commit().await.map_err(|e| e.to_string())?;

    // 6. Update State
    *state.key.lock().unwrap() = Some(EncryptionKey::new(new_key));

    Ok(())
}
