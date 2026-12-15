use tauri::State;
use zeroize::Zeroizing;

use crate::database::DbState;
use crate::encryption;
use crate::state::{AppState, EncryptionKey};

#[tauri::command]
pub async fn is_initialized(app_handle: tauri::AppHandle) -> Result<bool, String> {
    let db_path = crate::database::get_db_path(&app_handle)?;
    Ok(db_path.exists()
        && std::fs::metadata(&db_path)
            .map(|m| m.len() > 0)
            .unwrap_or(false))
}

#[tauri::command]
pub async fn register_user(
    password: String,
    app_handle: tauri::AppHandle,
    _db: State<'_, DbState>,
) -> Result<(), String> {
    let password = Zeroizing::new(password);

    // Reject weak passwords before we create a vault file for them.
    encryption::validate_master_password(&password)?;

    let db_path = crate::database::get_db_path(&app_handle)?;
    if db_path.exists() {
        return Err("Vault already initialized".into());
    }

    let pool = crate::database::open_encrypted_pool(&db_path, &password, true)
        .await
        .map_err(crate::errors::redact_db)?;

    let master_hash = encryption::hash_password(&password)?;
    let key_salt = encryption::generate_salt_v3();
    let vault_id = uuid::Uuid::new_v4().to_string();

    // `vaults.created_at` carries the same `DEFAULT CURRENT_TIMESTAMP` as the
    // entries table, so bind RFC3339 here too rather than storing a second
    // timestamp format in the database.
    let now = chrono::Utc::now().to_rfc3339();

    sqlx::query(
        "INSERT INTO vaults (id, name, master_hash, key_salt, created_at) VALUES (?, ?, ?, ?, ?)",
    )
    .bind(&vault_id)
    .bind("Default Vault")
    .bind(&master_hash)
    .bind(&key_salt)
    .bind(&now)
    .execute(&pool)
    .await
    .map_err(crate::errors::redact_db)?;

    // Fresh databases run migrations while `vaults` is still empty, so the
    // default-project backfill in the migration inserts nothing. Seed it here.
    sqlx::query(
        "INSERT INTO projects (id, vault_id, name, created_at, updated_at) VALUES (?, ?, NULL, ?, ?)",
    )
    .bind(crate::commands::DEFAULT_PROJECT_ID)
    .bind(&vault_id)
    .bind(&now)
    .bind(&now)
    .execute(&pool)
    .await
    .map_err(crate::errors::redact_db)?;

    let _ = crate::database::close_pool(&pool).await;
    Ok(())
}

#[tauri::command]
pub async fn login(
    password: String,
    app_handle: tauri::AppHandle,
    state: State<'_, AppState>,
    db: State<'_, DbState>,
) -> Result<bool, String> {
    let password = Zeroizing::new(password);
    let db_path = crate::database::get_db_path(&app_handle)?;

    if !db_path.exists() {
        return Err("Vault file missing".into());
    }

    // Legacy plaintext SQLite vault: migrate it to SQLCipher on first login.
    let is_plaintext = crate::database::is_plaintext_sqlite(&db_path).unwrap_or(false);
    if is_plaintext {
        let plain_pool = crate::database::open_plaintext_pool(&db_path).await?;

        let row = sqlx::query("SELECT master_hash, key_salt FROM vaults LIMIT 1")
            .fetch_optional(&plain_pool)
            .await
            .map_err(crate::errors::redact_db)?;

        let (hash, key_salt): (String, String) = match row {
            Some(r) => (
                sqlx::Row::get(&r, "master_hash"),
                sqlx::Row::get(&r, "key_salt"),
            ),
            None => {
                let _ = crate::database::close_pool(&plain_pool).await;
                return Err("Vault not initialized".into());
            }
        };

        if !encryption::verify_password(&password, &hash) {
            let _ = crate::database::close_pool(&plain_pool).await;
            return Ok(false);
        }

        let data_key = EncryptionKey::new(encryption::derive_key(&password, &key_salt)?);
        if !crate::database::close_pool(&plain_pool).await {
            return Err("Could not close the plaintext database; try again".into());
        }

        crate::database::migrate_plaintext_to_sqlcipher(&app_handle, &db_path, &password).await?;

        let pool = crate::database::open_encrypted_pool(&db_path, &password, false)
            .await
            .map_err(crate::errors::redact_db)?;

        if !db.close().await {
            state.clear();
            return Err("Could not close the old database connection; try again".into());
        }
        db.set(pool);
        state.set_key(data_key);
        return Ok(true);
    }

    let pool = match crate::database::open_encrypted_pool(&db_path, &password, false).await {
        Ok(p) => p,
        Err(e) => {
            // A wrong passphrase makes SQLCipher report "file is not a database",
            // which is indistinguishable from corruption — surface it as a failed
            // login, not as an internal error.
            let msg = format!("{}", e);
            if msg.contains("file is not a database") || msg.contains("not a database") {
                return Ok(false);
            }
            return Err(crate::errors::redact_db(e));
        }
    };

    let row = sqlx::query("SELECT master_hash, key_salt FROM vaults LIMIT 1")
        .fetch_optional(&pool)
        .await
        .map_err(crate::errors::redact_db)?;

    let (hash, key_salt): (String, String) = match row {
        Some(r) => (
            sqlx::Row::get(&r, "master_hash"),
            sqlx::Row::get(&r, "key_salt"),
        ),
        None => {
            let _ = crate::database::close_pool(&pool).await;
            return Err("Vault not initialized".into());
        }
    };

    if !encryption::verify_password(&password, &hash) {
        let _ = crate::database::close_pool(&pool).await;
        // The file opened with this passphrase but the stored hash does not
        // match it: the vault was rekeyed without re-encrypting the auth row,
        // or the metadata was tampered with. Reporting a plain "wrong password"
        // would send the user into an infinite retry loop on a vault that can
        // never open.
        return Err("VaultCorrupted".into());
    }

    let data_key = EncryptionKey::new(encryption::derive_key(&password, &key_salt)?);

    // Drop any pool left over from a previous session before installing this one.
    if !db.close().await {
        state.clear();
        return Err("Could not close the old database connection; try again".into());
    }
    db.set(pool);
    state.set_key(data_key);
    Ok(true)
}

#[tauri::command]
pub async fn logout(state: State<'_, AppState>, db: State<'_, DbState>) -> Result<(), String> {
    state.clear();
    db.close().await;
    Ok(())
}

#[tauri::command]
pub async fn heartbeat(state: State<'_, AppState>) -> Result<(), String> {
    if state.is_unlocked() {
        state.touch_activity();
    }
    Ok(())
}

#[tauri::command]
pub async fn check_auto_lock(
    idle_secs_threshold: u64,
    state: State<'_, AppState>,
    db: State<'_, DbState>,
) -> Result<bool, String> {
    if idle_secs_threshold == 0 {
        return Ok(false);
    }

    let should_lock = {
        let last = state
            .last_activity
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        match (state.is_unlocked(), *last) {
            (true, Some(t)) => t.elapsed().as_secs() >= idle_secs_threshold,
            _ => false,
        }
    };

    if should_lock {
        state.clear();
        db.close().await;
    }

    Ok(should_lock)
}
