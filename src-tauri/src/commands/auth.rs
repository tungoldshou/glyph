//! Vault initialization, login, and logout commands.

use tauri::{AppHandle, State};
use zeroize::Zeroizing;
use crate::database::{self, DbState};
use crate::state::{AppState, EncryptionKey};
use crate::encryption;
use sqlx::Row;

#[tauri::command]
pub async fn is_initialized(app_handle: AppHandle) -> Result<bool, String> {
    // Pre-login we can't read the DB (SQLCipher key isn't set yet), so use
    // file existence as the proxy for "vault has been set up".
    let db_path = database::get_db_path(&app_handle)?;
    Ok(db_path.exists() && std::fs::metadata(&db_path).map(|m| m.len() > 0).unwrap_or(false))
}

#[tauri::command]
pub async fn register_user(
    password: String,
    app_handle: AppHandle,
    _db: State<'_, DbState>,
) -> Result<(), String> {
    let password = Zeroizing::new(password);

    let db_path = database::get_db_path(&app_handle)?;
    if db_path.exists() && std::fs::metadata(&db_path).map(|m| m.len() > 0).unwrap_or(false) {
        return Err("Vault already initialized".into());
    }

    // Fresh vault → fresh SQLCipher file with the user's password as key.
    let pool = database::open_encrypted_pool(&db_path, &password, true)
        .await
        .map_err(crate::errors::redact_db)?;

    let hash = encryption::hash_password(&password)?;
    let key_salt = encryption::generate_salt_v3();
    let id = uuid::Uuid::new_v4().to_string();

    sqlx::query("INSERT INTO vaults (id, name, master_hash, key_salt) VALUES (?, ?, ?, ?)")
        .bind(id)
        .bind("Default Vault")
        .bind(hash)
        .bind(key_salt)
        .execute(&pool)
        .await
        .map_err(crate::errors::redact_db)?;

    pool.close().await;
    Ok(())
}

#[tauri::command]
pub async fn login(
    password: String,
    app_handle: AppHandle,
    state: State<'_, AppState>,
    db: State<'_, DbState>,
) -> Result<bool, String> {
    let password = Zeroizing::new(password);
    let db_path = database::get_db_path(&app_handle)?;

    if !db_path.exists() {
        return Err("Vault not initialized".into());
    }

    // If the existing file is still plaintext SQLite (upgraded from a pre-
    // SQLCipher install), verify the password against the legacy master_hash
    // first, then run the one-shot migration before opening encrypted.
    let was_plaintext = database::is_plaintext_sqlite(&db_path).unwrap_or(false);

    if was_plaintext {
        let plain_pool = match database::open_plaintext_pool(&db_path).await {
            Ok(p) => p,
            Err(e) => return Err(crate::errors::redact_db(e)),
        };

        let row = sqlx::query("SELECT master_hash, key_salt FROM vaults LIMIT 1")
            .fetch_optional(&plain_pool)
            .await
            .map_err(crate::errors::redact_db)?;

        let (hash, key_salt): (String, String) = match row {
            Some(r) => (r.get("master_hash"), r.get("key_salt")),
            None => {
                plain_pool.close().await;
                return Err("Vault not initialized".into());
            }
        };

        if !encryption::verify_password(&password, &hash) {
            plain_pool.close().await;
            return Ok(false);
        }

        // Password confirmed correct. Pre-derive data key while the pool is
        // still around — saves one Argon2 round in the failure path below.
        let data_key = EncryptionKey::new(encryption::derive_key(&password, &key_salt)?);

        plain_pool.close().await;

        // One-shot encrypt the existing file. Safety snapshot lands in
        // `backups/glyph_pre_sqlcipher_<ts>.db` before any destructive step.
        database::migrate_plaintext_to_sqlcipher(&app_handle, &db_path, &password).await?;

        let pool = database::open_encrypted_pool(&db_path, &password, false)
            .await
            .map_err(crate::errors::redact_db)?;
        db.set(pool);

        *state.key.lock().unwrap() = Some(data_key);
        state.touch_activity();
        return Ok(true);
    }

    // Already SQLCipher. PRAGMA key + a probe SELECT either succeeds (correct
    // password) or fails with "file is not a database" (wrong password).
    let pool = match database::open_encrypted_pool(&db_path, &password, false).await {
        Ok(p) => p,
        Err(e) => {
            // Distinguish "wrong password" from "real I/O error" by inspecting
            // the error code. SQLCipher surfaces a `SQLITE_NOTADB` (26) when
            // the key is wrong.
            let msg = format!("{}", e);
            if msg.contains("file is not a database") || msg.contains("not a database") {
                return Ok(false);
            }
            return Err(crate::errors::redact_db(e));
        }
    };

    // Belt-and-braces: also confirm the master_hash row verifies. Catches the
    // edge case where SQLCipher decrypts (page checksum is valid) but somehow
    // the contents are wrong — shouldn't happen, but cheap to check.
    let row = sqlx::query("SELECT master_hash, key_salt FROM vaults LIMIT 1")
        .fetch_optional(&pool)
        .await
        .map_err(crate::errors::redact_db)?;

    let (hash, key_salt): (String, String) = match row {
        Some(r) => (r.get("master_hash"), r.get("key_salt")),
        None => {
            pool.close().await;
            return Err("Vault not initialized".into());
        }
    };

    if !encryption::verify_password(&password, &hash) {
        pool.close().await;
        return Ok(false);
    }

    let data_key = EncryptionKey::new(encryption::derive_key(&password, &key_salt)?);
    db.set(pool);

    *state.key.lock().unwrap() = Some(data_key);
    state.touch_activity();
    Ok(true)
}

#[tauri::command]
pub async fn logout(state: State<'_, AppState>, db: State<'_, DbState>) -> Result<(), String> {
    state.clear();
    db.close().await;
    Ok(())
}

/// Frontend pings this on user activity (throttled). Refreshes the backend's
/// idle-timer baseline. Forging window events in the webview cannot reset the
/// timer because the backend owns the timestamp.
#[tauri::command]
pub async fn heartbeat(state: State<'_, AppState>) -> Result<(), String> {
    if state.key.lock().unwrap().is_some() {
        state.touch_activity();
    }
    Ok(())
}

/// Frontend polls this. If `idle_secs_threshold > 0` and the backend's recorded
/// last-activity is older than that, the key is wiped and `true` is returned so
/// the frontend can update its own auth state.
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
        let guard = state.last_activity.lock().unwrap();
        match (state.key.lock().unwrap().is_some(), *guard) {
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
