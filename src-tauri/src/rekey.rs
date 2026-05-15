use sqlx::Row;
use std::path::PathBuf;
use tauri::{Manager, State};

use crate::database::DbState;
use crate::encryption;
use crate::state::{AppState, EncryptionKey};

#[tauri::command]
pub async fn needs_rekey_migration(db: State<'_, DbState>) -> Result<bool, String> {
    let row = sqlx::query("SELECT key_salt FROM vaults LIMIT 1")
        .fetch_optional(&db.pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(match row {
        Some(r) => {
            let salt: String = r.get("key_salt");
            !encryption::is_v2_salt(&salt)
        }
        None => false,
    })
}

#[tauri::command]
pub async fn migrate_to_v2_keys(
    password: String,
    app_handle: tauri::AppHandle,
    db: State<'_, DbState>,
    state: State<'_, AppState>,
) -> Result<String, String> {
    let row = sqlx::query("SELECT id, master_hash, key_salt FROM vaults LIMIT 1")
        .fetch_optional(&db.pool)
        .await
        .map_err(|e| e.to_string())?;
    let (vault_id, current_hash, current_salt): (String, String, String) = match row {
        Some(r) => (r.get("id"), r.get("master_hash"), r.get("key_salt")),
        None => return Err("Vault not initialized".into()),
    };

    if encryption::is_v2_salt(&current_salt) {
        return Err("Vault already upgraded".into());
    }

    if !encryption::verify_password(&password, &current_hash) {
        return Err("Incorrect password".into());
    }

    let backup_dir = snapshot_for_rekey(&app_handle)?;

    let old_key = encryption::derive_key(&password, &current_salt)?;
    let new_salt = encryption::generate_salt_v2();
    let new_key = encryption::derive_key(&password, &new_salt)?;
    let new_hash = encryption::hash_password(&password)?;

    let rows = sqlx::query(
        "SELECT id, encrypted_password, encrypted_notes, encrypted_totp_secret FROM entries",
    )
    .fetch_all(&db.pool)
    .await
    .map_err(|e| e.to_string())?;

    let mut updates: Vec<(String, String, Option<String>, Option<String>)> = Vec::new();
    for row in rows {
        let id: String = row.get("id");

        let pwd_enc: String = row.get("encrypted_password");
        let pwd_dec = encryption::decrypt(&pwd_enc, &old_key)
            .map_err(|e| format!("decrypt entry {} password: {}", id, e))?;

        let notes_enc: Option<String> = row.get("encrypted_notes");
        let notes_dec = match notes_enc {
            Some(enc) => Some(
                encryption::decrypt(&enc, &old_key)
                    .map_err(|e| format!("decrypt entry {} notes: {}", id, e))?,
            ),
            None => None,
        };

        let totp_enc: Option<String> = row.get("encrypted_totp_secret");
        let totp_dec = match totp_enc {
            Some(enc) => Some(
                encryption::decrypt(&enc, &old_key)
                    .map_err(|e| format!("decrypt entry {} totp: {}", id, e))?,
            ),
            None => None,
        };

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

    let mut tx = db.pool.begin().await.map_err(|e| e.to_string())?;

    sqlx::query("UPDATE vaults SET master_hash = ?, key_salt = ? WHERE id = ?")
        .bind(&new_hash)
        .bind(&new_salt)
        .bind(&vault_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;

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

    *state.key.lock().unwrap() = Some(EncryptionKey::new(new_key));

    Ok(backup_dir.to_string_lossy().to_string())
}

fn snapshot_for_rekey(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    let db_path = crate::backup::get_db_path(app)?;
    if !db_path.exists() {
        return Err("Database file not found".into());
    }

    let doc_dir = app.path().document_dir().map_err(|e| e.to_string())?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let target_dir = doc_dir.join(format!("Glyph-Rekey-Backup-{}", stamp));
    std::fs::create_dir_all(&target_dir)
        .map_err(|e| format!("Failed to create backup dir: {}", e))?;

    let target_file = target_dir.join("glyph.db");
    std::fs::copy(&db_path, &target_file)
        .map_err(|e| format!("Failed to copy database: {}", e))?;

    Ok(target_dir)
}
