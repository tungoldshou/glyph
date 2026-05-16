//! Vault initialization, login, and logout commands.

use tauri::State;
use zeroize::Zeroizing;
use crate::database::DbState;
use crate::state::{AppState, EncryptionKey};
use crate::encryption;
use sqlx::Row;

#[tauri::command]
pub async fn is_initialized(db: State<'_, DbState>) -> Result<bool, String> {
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM vaults")
        .fetch_one(&db.pool)
        .await
        .map_err(crate::errors::redact_db)?;
    Ok(count > 0)
}

#[tauri::command]
pub async fn register_user(
    password: String,
    db: State<'_, DbState>
) -> Result<(), String> {
    let password = Zeroizing::new(password);

    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM vaults")
        .fetch_one(&db.pool)
        .await
        .map_err(crate::errors::redact_db)?;

    if count > 0 {
        return Err("Vault already initialized".into());
    }

    let hash = encryption::hash_password(&password)?;
    let key_salt = encryption::generate_salt_v3();

    let id = uuid::Uuid::new_v4().to_string();

    sqlx::query("INSERT INTO vaults (id, name, master_hash, key_salt) VALUES (?, ?, ?, ?)")
        .bind(id)
        .bind("Default Vault")
        .bind(hash)
        .bind(key_salt)
        .execute(&db.pool)
        .await
        .map_err(crate::errors::redact_db)?;

    Ok(())
}

#[tauri::command]
pub async fn login(
    password: String,
    state: State<'_, AppState>,
    db: State<'_, DbState>
) -> Result<bool, String> {
    let password = Zeroizing::new(password);

    let row = sqlx::query("SELECT master_hash, key_salt FROM vaults LIMIT 1")
        .fetch_optional(&db.pool)
        .await
        .map_err(crate::errors::redact_db)?;

    let (hash, key_salt): (String, String) = match row {
        Some(r) => (r.get("master_hash"), r.get("key_salt")),
        None => return Err("Vault not initialized".into()),
    };

    if encryption::verify_password(&password, &hash) {
        // EncryptionKey wraps the derived bytes so the intermediate is zeroized on move/drop.
        let key = EncryptionKey::new(encryption::derive_key(&password, &key_salt)?);
        *state.key.lock().unwrap() = Some(key);
        state.touch_activity();
        return Ok(true);
    }

    Ok(false)
}

#[tauri::command]
pub async fn logout(state: State<'_, AppState>) -> Result<(), String> {
    state.clear();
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
    }
    Ok(should_lock)
}
