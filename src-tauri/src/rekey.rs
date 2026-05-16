use sqlx::Row;
use std::path::PathBuf;
use tauri::{Manager, State};
use zeroize::Zeroizing;

use crate::database::DbState;
use crate::encryption;
use crate::state::{AppState, EncryptionKey};

/// Re-encrypt every entry from `old_key` to `new_key` and atomically swap the
/// vault's `master_hash`/`key_salt` to the new values. Used by both the manual
/// "change master password" flow and the one-time v2 migration.
///
/// Plaintext from the decrypt step is wrapped in `Zeroizing` so the per-row
/// buffers wipe before each iteration drops them.
pub async fn reencrypt_vault(
    pool: &sqlx::SqlitePool,
    vault_id: &str,
    new_master_hash: &str,
    new_key_salt: &str,
    old_key: &EncryptionKey,
    new_key: &EncryptionKey,
) -> Result<(), String> {
    let rows = sqlx::query(
        "SELECT id, title, username, url, category, encrypted_password, encrypted_notes, encrypted_totp_secret FROM entries",
    )
    .fetch_all(pool)
    .await
    .map_err(crate::errors::redact_db)?;

    type RekeyUpdate = (
        String,         // id
        String,         // title
        Option<String>, // username
        Option<String>, // url
        Option<String>, // category
        String,         // encrypted_password
        Option<String>, // encrypted_notes
        Option<String>, // encrypted_totp_secret
    );
    let mut updates: Vec<RekeyUpdate> = Vec::with_capacity(rows.len());

    for row in rows {
        let id: String = row.get("id");

        let pwd_aad = encryption::entry_aad(&id, "password");
        let notes_aad = encryption::entry_aad(&id, "notes");
        let totp_aad = encryption::entry_aad(&id, "totp");
        let title_aad = encryption::entry_aad(&id, "title");
        let username_aad = encryption::entry_aad(&id, "username");
        let url_aad = encryption::entry_aad(&id, "url");
        let category_aad = encryption::entry_aad(&id, "category");

        let pwd_enc: String = row.get("encrypted_password");
        let pwd_dec = Zeroizing::new(
            encryption::decrypt_aad(&pwd_enc, old_key.as_bytes(), &pwd_aad).map_err(|e| {
                eprintln!("[glyph::crypto][rekey] decrypt password for entry {}: {}", id, e);
                "CryptoError".to_string()
            })?,
        );

        let notes_enc: Option<String> = row.get("encrypted_notes");
        let notes_dec = match notes_enc {
            Some(enc) => Some(Zeroizing::new(
                encryption::decrypt_aad(&enc, old_key.as_bytes(), &notes_aad).map_err(|e| {
                    eprintln!("[glyph::crypto][rekey] decrypt notes for entry {}: {}", id, e);
                    "CryptoError".to_string()
                })?,
            )),
            None => None,
        };

        let totp_enc: Option<String> = row.get("encrypted_totp_secret");
        let totp_dec = match totp_enc {
            Some(enc) => Some(Zeroizing::new(
                encryption::decrypt_aad(&enc, old_key.as_bytes(), &totp_aad).map_err(|e| {
                    eprintln!("[glyph::crypto][rekey] decrypt totp for entry {}: {}", id, e);
                    "CryptoError".to_string()
                })?,
            )),
            None => None,
        };

        // Metadata columns: decrypt-or-passthrough (legacy plaintext stays plaintext),
        // then re-encrypt with the new key + AAD.
        let title_raw: String = row.get("title");
        let title_clear = encryption::decrypt_required(&title_raw, old_key.as_bytes(), &title_aad)
            .map_err(|e| {
                eprintln!("[glyph::crypto][rekey] decrypt title for entry {}: {}", id, e);
                "CryptoError".to_string()
            })?;
        let username_clear = encryption::maybe_decrypt(row.get("username"), old_key.as_bytes(), &username_aad)
            .map_err(|e| {
                eprintln!("[glyph::crypto][rekey] decrypt username for entry {}: {}", id, e);
                "CryptoError".to_string()
            })?;
        let url_clear = encryption::maybe_decrypt(row.get("url"), old_key.as_bytes(), &url_aad)
            .map_err(|e| {
                eprintln!("[glyph::crypto][rekey] decrypt url for entry {}: {}", id, e);
                "CryptoError".to_string()
            })?;
        let category_clear = encryption::maybe_decrypt(row.get("category"), old_key.as_bytes(), &category_aad)
            .map_err(|e| {
                eprintln!("[glyph::crypto][rekey] decrypt category for entry {}: {}", id, e);
                "CryptoError".to_string()
            })?;

        let new_pwd_enc = encryption::encrypt_aad(&pwd_dec, new_key.as_bytes(), &pwd_aad)?;
        let new_notes_enc = match notes_dec {
            Some(dec) => Some(encryption::encrypt_aad(&dec, new_key.as_bytes(), &notes_aad)?),
            None => None,
        };
        let new_totp_enc = match totp_dec {
            Some(dec) => Some(encryption::encrypt_aad(&dec, new_key.as_bytes(), &totp_aad)?),
            None => None,
        };
        let new_title = encryption::encrypt_required(&title_clear, new_key.as_bytes(), &title_aad)?;
        let new_username = encryption::maybe_encrypt(&username_clear, new_key.as_bytes(), &username_aad)?;
        let new_url = encryption::maybe_encrypt(&url_clear, new_key.as_bytes(), &url_aad)?;
        let new_category = encryption::maybe_encrypt(&category_clear, new_key.as_bytes(), &category_aad)?;

        updates.push((id, new_title, new_username, new_url, new_category, new_pwd_enc, new_notes_enc, new_totp_enc));
    }

    let mut tx = pool.begin().await.map_err(crate::errors::redact_db)?;

    sqlx::query("UPDATE vaults SET master_hash = ?, key_salt = ? WHERE id = ?")
        .bind(new_master_hash)
        .bind(new_key_salt)
        .bind(vault_id)
        .execute(&mut *tx)
        .await
        .map_err(crate::errors::redact_db)?;

    for (id, title, username, url, category, pwd, notes, totp) in updates {
        sqlx::query("UPDATE entries SET title = ?, username = ?, url = ?, category = ?, encrypted_password = ?, encrypted_notes = ?, encrypted_totp_secret = ?, updated_at = datetime('now') WHERE id = ?")
            .bind(title)
            .bind(username)
            .bind(url)
            .bind(category)
            .bind(pwd)
            .bind(notes)
            .bind(totp)
            .bind(id)
            .execute(&mut *tx)
            .await
            .map_err(crate::errors::redact_db)?;
    }

    tx.commit().await.map_err(crate::errors::redact_db)?;
    Ok(())
}

#[tauri::command]
pub async fn needs_rekey_migration(db: State<'_, DbState>) -> Result<bool, String> {
    let pool = db.get()?;
    let row = sqlx::query("SELECT key_salt FROM vaults LIMIT 1")
        .fetch_optional(&pool)
        .await
        .map_err(crate::errors::redact_db)?;
    Ok(match row {
        Some(r) => {
            let salt: String = r.get("key_salt");
            !encryption::is_modern_salt(&salt)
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
    let password = Zeroizing::new(password);

    let pool = db.get()?;
    let row = sqlx::query("SELECT id, master_hash, key_salt FROM vaults LIMIT 1")
        .fetch_optional(&pool)
        .await
        .map_err(crate::errors::redact_db)?;
    let (vault_id, current_hash, current_salt): (String, String, String) = match row {
        Some(r) => (r.get("id"), r.get("master_hash"), r.get("key_salt")),
        None => return Err("Vault not initialized".into()),
    };

    if encryption::is_modern_salt(&current_salt) {
        return Err("Vault already upgraded".into());
    }

    if !encryption::verify_password(&password, &current_hash) {
        return Err("Incorrect password".into());
    }

    let backup_dir = snapshot_for_rekey(&app_handle)?;

    let old_key = EncryptionKey::new(encryption::derive_key(&password, &current_salt)?);
    let new_salt = encryption::generate_salt_v3();
    let new_key = EncryptionKey::new(encryption::derive_key(&password, &new_salt)?);
    let new_hash = encryption::hash_password(&password)?;

    reencrypt_vault(&pool, &vault_id, &new_hash, &new_salt, &old_key, &new_key).await?;

    *state.key.lock().unwrap() = Some(new_key);

    Ok(backup_dir.to_string_lossy().to_string())
}

fn snapshot_for_rekey(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    let db_path = crate::backup::get_db_path(app)?;
    if !db_path.exists() {
        return Err("Database file not found".into());
    }

    let doc_dir = app.path().document_dir().map_err(crate::errors::redact_db)?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let target_dir = doc_dir.join(format!("Glyph-Rekey-Backup-{}", stamp));
    std::fs::create_dir_all(&target_dir)
        .map_err(crate::errors::redact_io)?;

    let target_file = target_dir.join("glyph.db");
    std::fs::copy(&db_path, &target_file)
        .map_err(crate::errors::redact_io)?;

    Ok(target_dir)
}
