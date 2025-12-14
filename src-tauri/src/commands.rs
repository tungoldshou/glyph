use tauri::State;
use crate::database::DbState;
use crate::state::AppState;
use crate::encryption;
use sqlx::Row;

#[derive(serde::Serialize, serde::Deserialize, sqlx::FromRow)]
pub struct VaultEntry {
    pub id: String,
    pub title: String,
    pub username: Option<String>,
    pub url: Option<String>,
    pub category: Option<String>,
    pub notes_decrypted: Option<String>,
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
    let key_salt = uuid::Uuid::new_v4().to_string(); // Stable salt for key derivation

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
        let key = encryption::derive_key(&password, &key_salt);
        *state.key.lock().unwrap() = Some(key);
        return Ok(true);
    }

    Ok(false)
}

#[tauri::command]
pub async fn get_entries(
    db: State<'_, DbState>,
    state: State<'_, AppState>
) -> Result<Vec<VaultEntry>, String> {
    let key = {
        let guard = state.key.lock().unwrap();
        guard.clone().ok_or("Unauthorized")?
    };

    // Only fetch non-deleted entries
    let rows = sqlx::query(
        "SELECT id, title, username, url, category, is_favorite, deleted_at, created_at, updated_at, encrypted_notes FROM entries WHERE deleted_at IS NULL ORDER BY updated_at DESC"
    )
    .fetch_all(&db.pool)
    .await
    .map_err(|e| e.to_string())?;

    let mut entries = Vec::new();
    for row in rows {
        let notes_enc: Option<String> = row.get("encrypted_notes");
        let notes_decrypted = match notes_enc {
            Some(enc) => match encryption::decrypt(&enc, &key) {
                Ok(dec) => Some(dec),
                Err(_) => None, // Fail gracefully if decryption fails
            },
            None => None,
        };

        entries.push(VaultEntry {
            id: row.get("id"),
            title: row.get("title"),
            username: row.get("username"),
            url: row.get("url"),
            category: row.get("category"),
            notes_decrypted,
            is_favorite: row.get("is_favorite"),
            deleted_at: row.get("deleted_at"),
            created_at: row.get("created_at"),
            updated_at: row.get("updated_at"),
        });
    }

    Ok(entries)
}

#[tauri::command]
pub async fn get_trash_entries(
    db: State<'_, DbState>,
    state: State<'_, AppState>
) -> Result<Vec<VaultEntry>, String> {
    let key = {
        let guard = state.key.lock().unwrap();
        guard.clone().ok_or("Unauthorized")?
    };

    // Only fetch deleted entries
    let rows = sqlx::query(
        "SELECT id, title, username, url, category, is_favorite, deleted_at, created_at, updated_at, encrypted_notes FROM entries WHERE deleted_at IS NOT NULL ORDER BY deleted_at DESC"
    )
    .fetch_all(&db.pool)
    .await
    .map_err(|e| e.to_string())?;

    let mut entries = Vec::new();
    for row in rows {
        let notes_enc: Option<String> = row.get("encrypted_notes");
        let notes_decrypted = match notes_enc {
            Some(enc) => match encryption::decrypt(&enc, &key) {
                Ok(dec) => Some(dec),
                Err(_) => None, // Fail gracefully
            },
            None => None,
        };

        entries.push(VaultEntry {
            id: row.get("id"),
            title: row.get("title"),
            username: row.get("username"),
            url: row.get("url"),
            category: row.get("category"),
            notes_decrypted,
            is_favorite: row.get("is_favorite"),
            deleted_at: row.get("deleted_at"),
            created_at: row.get("created_at"),
            updated_at: row.get("updated_at"),
        });
    }

    Ok(entries)
}

#[tauri::command]
pub async fn create_entry(
    title: String,
    username: Option<String>,
    password_clear: String,
    notes_clear: Option<String>,
    totp_secret_clear: Option<String>,
    url: Option<String>,
    category: Option<String>,
    is_favorite: bool,
    db: State<'_, DbState>,
    state: State<'_, AppState>
) -> Result<String, String> {
    let key = {
        let guard = state.key.lock().unwrap();
        guard.clone().ok_or("Unauthorized")?
    };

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
    // Get vault id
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
    .bind(title)
    .bind(username)
    .bind(encrypted_password)
    .bind(encrypted_notes)
    .bind(encrypted_totp_secret)
    .bind(url)
    .bind(category)
    .bind(is_favorite)
    .execute(&db.pool)
    .await
    .map_err(|e| e.to_string())?;

    Ok(id)
}

#[tauri::command]
pub async fn update_entry(
    id: String,
    title: String,
    username: Option<String>,
    password_clear: String,
    notes_clear: Option<String>,
    totp_secret_clear: Option<String>,
    url: Option<String>,
    category: Option<String>,
    is_favorite: bool,
    db: State<'_, DbState>,
    state: State<'_, AppState>
) -> Result<(), String> {
    let key = {
        let guard = state.key.lock().unwrap();
        guard.clone().ok_or("Unauthorized")?
    };

    let encrypted_password = encryption::encrypt(&password_clear, &key)?;
    let encrypted_notes = match notes_clear {
        Some(n) => Some(encryption::encrypt(&n, &key)?),
        None => None,
    };
    let encrypted_totp_secret = match totp_secret_clear {
        Some(t) => Some(encryption::encrypt(&t, &key)?),
        None => None,
    };
    
    // Check if entry exists first? Or just update.
    let now = chrono::Utc::now().to_rfc3339();

    sqlx::query(
        r#"
        UPDATE entries 
        SET title = ?, username = ?, encrypted_password = ?, encrypted_notes = ?, encrypted_totp_secret = ?, url = ?, category = ?, is_favorite = ?, updated_at = ?
        WHERE id = ?
        "#
    )
    .bind(title)
    .bind(username)
    .bind(encrypted_password)
    .bind(encrypted_notes)
    .bind(encrypted_totp_secret)
    .bind(url)
    .bind(category)
    .bind(is_favorite)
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
        guard.clone().ok_or("Unauthorized")?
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
        guard.clone().ok_or("Unauthorized")?
    };

    let rows = sqlx::query(
        "SELECT title, username, encrypted_password, encrypted_notes, encrypted_totp_secret, url, category FROM entries"
    )
    .fetch_all(&db.pool)
    .await
    .map_err(|e| e.to_string())?;

    let mut wtr = csv::Writer::from_writer(vec![]);

    // Write header
    wtr.write_record(&["title", "username", "password", "notes", "totp", "url", "category"])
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

#[tauri::command]
pub async fn import_entries(
    csv_data: String,
    db: State<'_, DbState>,
    state: State<'_, AppState>
) -> Result<usize, String> {
    let key = {
        let guard = state.key.lock().unwrap();
        guard.clone().ok_or("Unauthorized")?
    };

    // Get vault id
    let vault_id: String = sqlx::query_scalar("SELECT id FROM vaults LIMIT 1")
        .fetch_one(&db.pool)
        .await
        .map_err(|e| e.to_string())?;

    let mut rdr = csv::Reader::from_reader(csv_data.as_bytes());
    let mut count = 0;

    for result in rdr.records() {
        let record = result.map_err(|e| e.to_string())?;
        // Expected columns: title, username, password, notes, totp, url, category
        if record.len() < 3 { continue; } // Minimal check

        let title = record.get(0).unwrap_or("Imported Entry").to_string();
        let username = record.get(1).map(|s| if s.is_empty() { None } else { Some(s.to_string()) }).unwrap_or(None);
        let password_clear = record.get(2).unwrap_or("").to_string();
        let notes_clear = record.get(3).map(|s| if s.is_empty() { None } else { Some(s.to_string()) }).unwrap_or(None);
        let totp_secret_clear = record.get(4).map(|s| if s.is_empty() { None } else { Some(s.to_string()) }).unwrap_or(None);
        let url = record.get(5).map(|s| if s.is_empty() { None } else { Some(s.to_string()) }).unwrap_or(None);
        let category = record.get(6).map(|s| if s.is_empty() { None } else { Some(s.to_string()) }).unwrap_or(None);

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
    let old_key = encryption::derive_key(&old_password, &current_salt);
    
    let new_salt = uuid::Uuid::new_v4().to_string();
    let new_key = encryption::derive_key(&new_password, &new_salt);
    let new_hash = encryption::hash_password(&new_password)?;

    // 4. Fetch all entries to re-encrypt
    let rows = sqlx::query("SELECT id, title, username, password_encrypted, notes_encrypted, totp_secret_encrypted, url, category FROM entries")
        .fetch_all(&db.pool)
        .await
        .map_err(|e| e.to_string())?;

    let mut updates = Vec::new();

    for row in rows {
        let id: String = row.get("id");
        let _title: String = row.get("title"); // Not encrypted
        let _username: Option<String> = row.get("username"); // Not encrypted
        let _url: Option<String> = row.get("url"); // Not encrypted
        let _category: Option<String> = row.get("category"); // Not encrypted
        
        // Decrypt
        let pwd_enc: String = row.get("password_encrypted");
        let pwd_dec = encryption::decrypt(&pwd_enc, &old_key)?;

        let notes_enc: Option<String> = row.get("notes_encrypted");
        let notes_dec = match notes_enc {
            Some(enc) => Some(encryption::decrypt(&enc, &old_key)?),
            None => None,
        };

        let totp_enc: Option<String> = row.get("totp_secret_encrypted");
        let totp_dec = match totp_enc {
            Some(enc) => Some(encryption::decrypt(&enc, &old_key)?),
            None => None,
        };

        // Re-encrypt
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
        sqlx::query("UPDATE entries SET password_encrypted = ?, notes_encrypted = ?, totp_secret_encrypted = ?, updated_at = datetime('now') WHERE id = ?")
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
    *state.key.lock().unwrap() = Some(new_key);

    Ok(())
}
