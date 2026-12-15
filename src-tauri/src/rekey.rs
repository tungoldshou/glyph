use sqlx::Row;
use std::path::{Path, PathBuf};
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
        "SELECT id, title, username, url, category, encrypted_password, encrypted_notes, encrypted_totp_secret, tags, host, port, db_engine, db_name, encrypted_ssh_key FROM entries",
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
        Option<String>, // tags
        Option<String>, // host
        Option<String>, // port
        Option<String>, // db_engine
        Option<String>, // db_name
        Option<String>, // encrypted_ssh_key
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
        let tags_aad = encryption::entry_aad(&id, "tags");
        let host_aad = encryption::entry_aad(&id, "host");
        let port_aad = encryption::entry_aad(&id, "port");
        let db_engine_aad = encryption::entry_aad(&id, "db_engine");
        let db_name_aad = encryption::entry_aad(&id, "db_name");
        let ssh_key_aad = encryption::entry_aad(&id, "ssh_key");

        let pwd_enc: String = row.get("encrypted_password");
        let pwd_dec = Zeroizing::new(
            encryption::decrypt_aad(&pwd_enc, old_key.as_bytes(), &pwd_aad).map_err(|e| {
                eprintln!(
                    "[glyph::crypto][rekey] decrypt password for entry {}: {}",
                    id, e
                );
                "CryptoError".to_string()
            })?,
        );

        let notes_enc: Option<String> = row.get("encrypted_notes");
        let notes_dec = match notes_enc {
            Some(enc) => Some(Zeroizing::new(
                encryption::decrypt_aad(&enc, old_key.as_bytes(), &notes_aad).map_err(|e| {
                    eprintln!(
                        "[glyph::crypto][rekey] decrypt notes for entry {}: {}",
                        id, e
                    );
                    "CryptoError".to_string()
                })?,
            )),
            None => None,
        };

        let totp_enc: Option<String> = row.get("encrypted_totp_secret");
        let totp_dec = match totp_enc {
            Some(enc) => Some(Zeroizing::new(
                encryption::decrypt_aad(&enc, old_key.as_bytes(), &totp_aad).map_err(|e| {
                    eprintln!(
                        "[glyph::crypto][rekey] decrypt totp for entry {}: {}",
                        id, e
                    );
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
                eprintln!(
                    "[glyph::crypto][rekey] decrypt title for entry {}: {}",
                    id, e
                );
                "CryptoError".to_string()
            })?;
        let username_clear =
            encryption::maybe_decrypt(row.get("username"), old_key.as_bytes(), &username_aad)
                .map_err(|e| {
                    eprintln!(
                        "[glyph::crypto][rekey] decrypt username for entry {}: {}",
                        id, e
                    );
                    "CryptoError".to_string()
                })?;
        let url_clear = encryption::maybe_decrypt(row.get("url"), old_key.as_bytes(), &url_aad)
            .map_err(|e| {
                eprintln!("[glyph::crypto][rekey] decrypt url for entry {}: {}", id, e);
                "CryptoError".to_string()
            })?;
        let category_clear =
            encryption::maybe_decrypt(row.get("category"), old_key.as_bytes(), &category_aad)
                .map_err(|e| {
                    eprintln!(
                        "[glyph::crypto][rekey] decrypt category for entry {}: {}",
                        id, e
                    );
                    "CryptoError".to_string()
                })?;
        let tags_clear = encryption::maybe_decrypt(row.get("tags"), old_key.as_bytes(), &tags_aad)
            .map_err(|e| {
                eprintln!(
                    "[glyph::crypto][rekey] decrypt tags for entry {}: {}",
                    id, e
                );
                "CryptoError".to_string()
            })?;
        let host_clear = encryption::maybe_decrypt(row.get("host"), old_key.as_bytes(), &host_aad)
            .map_err(|e| {
                eprintln!(
                    "[glyph::crypto][rekey] decrypt host for entry {}: {}",
                    id, e
                );
                "CryptoError".to_string()
            })?;
        let port_clear = encryption::maybe_decrypt(row.get("port"), old_key.as_bytes(), &port_aad)
            .map_err(|e| {
                eprintln!(
                    "[glyph::crypto][rekey] decrypt port for entry {}: {}",
                    id, e
                );
                "CryptoError".to_string()
            })?;
        let db_engine_clear =
            encryption::maybe_decrypt(row.get("db_engine"), old_key.as_bytes(), &db_engine_aad)
                .map_err(|e| {
                    eprintln!(
                        "[glyph::crypto][rekey] decrypt db_engine for entry {}: {}",
                        id, e
                    );
                    "CryptoError".to_string()
                })?;
        let db_name_clear =
            encryption::maybe_decrypt(row.get("db_name"), old_key.as_bytes(), &db_name_aad)
                .map_err(|e| {
                    eprintln!(
                        "[glyph::crypto][rekey] decrypt db_name for entry {}: {}",
                        id, e
                    );
                    "CryptoError".to_string()
                })?;

        let ssh_key_enc: Option<String> = row.get("encrypted_ssh_key");
        let ssh_key_clear = match ssh_key_enc {
            Some(enc) => Some(Zeroizing::new(
                encryption::decrypt_aad(&enc, old_key.as_bytes(), &ssh_key_aad).map_err(|e| {
                    eprintln!(
                        "[glyph::crypto][rekey] decrypt ssh key for entry {}: {}",
                        id, e
                    );
                    "CryptoError".to_string()
                })?,
            )),
            None => None,
        };

        let new_pwd_enc = encryption::encrypt_aad(&pwd_dec, new_key.as_bytes(), &pwd_aad)?;
        let new_notes_enc = match notes_dec {
            Some(dec) => Some(encryption::encrypt_aad(
                &dec,
                new_key.as_bytes(),
                &notes_aad,
            )?),
            None => None,
        };
        let new_totp_enc = match totp_dec {
            Some(dec) => Some(encryption::encrypt_aad(
                &dec,
                new_key.as_bytes(),
                &totp_aad,
            )?),
            None => None,
        };
        let new_title = encryption::encrypt_required(&title_clear, new_key.as_bytes(), &title_aad)?;
        let new_username =
            encryption::maybe_encrypt(&username_clear, new_key.as_bytes(), &username_aad)?;
        let new_url = encryption::maybe_encrypt(&url_clear, new_key.as_bytes(), &url_aad)?;
        let new_category =
            encryption::maybe_encrypt(&category_clear, new_key.as_bytes(), &category_aad)?;
        let new_tags = encryption::maybe_encrypt(&tags_clear, new_key.as_bytes(), &tags_aad)?;
        let new_host = encryption::maybe_encrypt(&host_clear, new_key.as_bytes(), &host_aad)?;
        let new_port = encryption::maybe_encrypt(&port_clear, new_key.as_bytes(), &port_aad)?;
        let new_db_engine =
            encryption::maybe_encrypt(&db_engine_clear, new_key.as_bytes(), &db_engine_aad)?;
        let new_db_name =
            encryption::maybe_encrypt(&db_name_clear, new_key.as_bytes(), &db_name_aad)?;
        let new_ssh_key = match ssh_key_clear {
            Some(dec) => Some(encryption::encrypt_aad(
                &dec,
                new_key.as_bytes(),
                &ssh_key_aad,
            )?),
            None => None,
        };

        updates.push((
            id,
            new_title,
            new_username,
            new_url,
            new_category,
            new_pwd_enc,
            new_notes_enc,
            new_totp_enc,
            new_tags,
            new_host,
            new_port,
            new_db_engine,
            new_db_name,
            new_ssh_key,
        ));
    }

    // Project names are encrypted metadata too (`project_id|name`).
    let project_rows = sqlx::query("SELECT id, name FROM projects")
        .fetch_all(pool)
        .await
        .map_err(crate::errors::redact_db)?;
    let mut project_updates: Vec<(String, Option<String>)> = Vec::with_capacity(project_rows.len());
    for row in project_rows {
        let id: String = row.get("id");
        let aad = encryption::entry_aad(&id, "name");
        let name_clear = encryption::maybe_decrypt(row.get("name"), old_key.as_bytes(), &aad)
            .map_err(|e| {
                eprintln!(
                    "[glyph::crypto][rekey] decrypt project name for project {}: {}",
                    id, e
                );
                "CryptoError".to_string()
            })?;
        let new_name = encryption::maybe_encrypt(&name_clear, new_key.as_bytes(), &aad)?;
        project_updates.push((id, new_name));
    }

    let mut tx = pool.begin().await.map_err(crate::errors::redact_db)?;

    sqlx::query("UPDATE vaults SET master_hash = ?, key_salt = ? WHERE id = ?")
        .bind(new_master_hash)
        .bind(new_key_salt)
        .bind(vault_id)
        .execute(&mut *tx)
        .await
        .map_err(crate::errors::redact_db)?;

    // Timestamps must match the RFC3339 format the rest of the app writes.
    // `datetime('now')` produces "YYYY-MM-DD HH:MM:SS", which sorts and parses
    // differently from `Utc::now().to_rfc3339()`.
    let now = chrono::Utc::now().to_rfc3339();

    for (
        id,
        title,
        username,
        url,
        category,
        pwd,
        notes,
        totp,
        tags,
        host,
        port,
        db_engine,
        db_name,
        ssh_key,
    ) in updates
    {
        sqlx::query("UPDATE entries SET title = ?, username = ?, url = ?, category = ?, encrypted_password = ?, encrypted_notes = ?, encrypted_totp_secret = ?, tags = ?, host = ?, port = ?, db_engine = ?, db_name = ?, encrypted_ssh_key = ?, updated_at = ? WHERE id = ?")
            .bind(title)
            .bind(username)
            .bind(url)
            .bind(category)
            .bind(pwd)
            .bind(notes)
            .bind(totp)
            .bind(tags)
            .bind(host)
            .bind(port)
            .bind(db_engine)
            .bind(db_name)
            .bind(ssh_key)
            .bind(&now)
            .bind(id)
            .execute(&mut *tx)
            .await
            .map_err(crate::errors::redact_db)?;
    }

    for (id, name) in project_updates {
        sqlx::query("UPDATE projects SET name = ?, updated_at = ? WHERE id = ?")
            .bind(name)
            .bind(&now)
            .bind(id)
            .execute(&mut *tx)
            .await
            .map_err(crate::errors::redact_db)?;
    }

    tx.commit().await.map_err(crate::errors::redact_db)?;
    Ok(())
}

/// Everything the atomic rekey needs. Kept as a plain struct (no Tauri handles)
/// so the whole flow can be exercised from an integration test against a real
/// SQLCipher file.
pub struct AtomicRekey<'a> {
    pub db_path: &'a Path,
    /// Snapshot taken *before* anything was touched; the only way back.
    pub snapshot_path: &'a Path,
    pub vault_id: &'a str,
    pub old_password: &'a str,
    pub new_password: &'a str,
    pub old_key: &'a EncryptionKey,
    pub new_key: &'a EncryptionKey,
    pub new_hash: &'a str,
    pub new_salt: &'a str,
}

/// Change the SQLCipher passphrase **and** re-encrypt every row, all-or-nothing.
///
/// Ordering is load-bearing:
///
/// 1. `PRAGMA rekey` first — it rewrites the file with the new passphrase.
/// 2. Reopen with the **new** passphrase. This step is mandatory: after a rekey
///    the existing pool still holds the old key and every read fails with
///    `file is not a database`, so the column-level re-encrypt cannot run on it.
/// 3. Re-encrypt every column from the old data key to the new one and swap
///    `master_hash` / `key_salt` in one transaction.
///
/// If any of those fail, the snapshot is copied back over the database (with
/// stale `-wal`/`-shm` sidecars purged first, otherwise SQLite replays the old
/// WAL into the restored file and corrupts it) and the vault is reopened with
/// the old passphrase. The caller's `state.key` is only replaced after success.
pub async fn atomic_change_master_password(
    db: &DbState,
    rekey: &AtomicRekey<'_>,
) -> Result<(), String> {
    match run_rekey(db, rekey).await {
        Ok(()) => Ok(()),
        Err(reason) => {
            eprintln!("[glyph::rekey] change failed, rolling back: {}", reason);
            match rollback(db, rekey).await {
                Ok(()) => Err(format!("{}，已自动回滚到修改前状态", reason)),
                Err(rollback_err) => Err(format!(
                    "{}；自动回滚失败（{}），备份文件位于 {}",
                    reason,
                    rollback_err,
                    rekey.snapshot_path.display()
                )),
            }
        }
    }
}

async fn run_rekey(db: &DbState, rekey: &AtomicRekey<'_>) -> Result<(), String> {
    // Start from a clean slate: whatever pool is live holds the old key. Do not
    // touch the file until SQLite has actually released every handle.
    if !db.close().await {
        return Err("无法关闭当前数据库连接，已取消重新加密".into());
    }

    // --- Step 1: rekey the file itself -------------------------------------
    let pool = crate::database::open_encrypted_pool(rekey.db_path, rekey.old_password, false)
        .await
        .map_err(|e| format!("reopen vault with current password: {}", e))?;

    let rekey_sql = format!(
        "PRAGMA rekey = {};",
        crate::database::sqlcipher_pragma_key_literal(rekey.new_password)
    );
    if let Err(e) = sqlx::query(&rekey_sql).execute(&pool).await {
        let _ = crate::database::close_pool(&pool).await;
        return Err(format!("rekey database file: {}", e));
    }

    // --- Step 2: reopen with the new passphrase ----------------------------
    // The pool above is unusable now (it is still keyed with the old
    // passphrase and SQLCipher cannot read a file rekeyed under it).
    //
    // Do NOT purge the sidecars here. In WAL mode `PRAGMA rekey` writes the new
    // database header into the `-wal` file, so deleting it would throw away the
    // rekey itself and leave a file that neither passphrase can open. Closing
    // the pool is enough: SQLite checkpoints the WAL on the last connection.
    if !crate::database::close_pool(&pool).await {
        return Err("无法关闭重新加密后的数据库连接".into());
    }

    let pool = crate::database::open_encrypted_pool(rekey.db_path, rekey.new_password, false)
        .await
        .map_err(|e| format!("reopen vault with new password: {}", e))?;

    // --- Step 3: re-encrypt every column ----------------------------------
    if let Err(e) = reencrypt_vault(
        &pool,
        rekey.vault_id,
        rekey.new_hash,
        rekey.new_salt,
        rekey.old_key,
        rekey.new_key,
    )
    .await
    {
        let _ = crate::database::close_pool(&pool).await;
        return Err(e);
    }

    db.set(pool);
    Ok(())
}

async fn rollback(db: &DbState, rekey: &AtomicRekey<'_>) -> Result<(), String> {
    if !db.close().await {
        return Err("无法关闭当前数据库连接，已取消回滚".into());
    }
    let pool =
        crate::database::restore_snapshot(rekey.db_path, rekey.snapshot_path, rekey.old_password)
            .await?;
    db.set(pool);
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

    let backup_dir = snapshot_for_rekey(&app_handle, &pool).await?;

    let old_key = EncryptionKey::new(encryption::derive_key(&password, &current_salt)?);
    let new_salt = encryption::generate_salt_v3();
    let new_key = EncryptionKey::new(encryption::derive_key(&password, &new_salt)?);
    let new_hash = encryption::hash_password(&password)?;

    reencrypt_vault(&pool, &vault_id, &new_hash, &new_salt, &old_key, &new_key).await?;

    state.set_key(new_key);

    Ok(backup_dir.to_string_lossy().to_string())
}

/// Copy the vault into `Documents/Glyph-Rekey-Backup-<stamp>/` before a
/// structural key change. Returns the directory so the UI can point the user at
/// it if something later goes wrong.
async fn snapshot_for_rekey(
    app: &tauri::AppHandle,
    pool: &sqlx::SqlitePool,
) -> Result<PathBuf, String> {
    let db_path = crate::backup::get_db_path(app)?;
    if !db_path.exists() {
        return Err("Database file not found".into());
    }

    let doc_dir = app
        .path()
        .document_dir()
        .map_err(crate::errors::redact_db)?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let target_dir = doc_dir.join(format!("Glyph-Rekey-Backup-{}", stamp));
    std::fs::create_dir_all(&target_dir).map_err(crate::errors::redact_io)?;
    crate::backup::restrict_dir_perms(&target_dir).map_err(crate::errors::redact_io)?;

    let target_file = target_dir.join("glyph.db");
    // A consistent, same-key snapshot; also drops it to 0600 for us.
    crate::database::snapshot_to_file(Some(pool), &db_path, &target_file).await?;

    Ok(target_dir)
}
