//! Master-password change. Delegates the bulk re-encryption to `rekey::reencrypt_vault`
//! which is shared with the legacy → v3 migration.

use tauri::State;
use zeroize::Zeroizing;
use crate::database::DbState;
use crate::state::{AppState, EncryptionKey};
use crate::encryption;
use sqlx::Row;

#[tauri::command]
pub async fn change_master_password(
    old_password: String,
    new_password: String,
    app_handle: tauri::AppHandle,
    db: State<'_, DbState>,
    state: State<'_, AppState>
) -> Result<(), String> {
    let old_password = Zeroizing::new(old_password);
    let new_password = Zeroizing::new(new_password);

    // 1. Fetch current vault info
    let row = sqlx::query("SELECT id, master_hash, key_salt FROM vaults LIMIT 1")
        .fetch_optional(&db.pool)
        .await
        .map_err(crate::errors::redact_db)?;

    let (vault_id, current_hash, current_salt): (String, String, String) = match row {
        Some(r) => (r.get("id"), r.get("master_hash"), r.get("key_salt")),
        None => return Err("Vault not initialized".into()),
    };

    // 2. Verify old password
    if !encryption::verify_password(&old_password, &current_hash) {
        return Err("Incorrect old password".into());
    }

    // Snapshot vault before destructive re-encryption — if anything fails mid-rekey
    // the user can recover from this backup.
    crate::backup::create_backup(app_handle).await?;

    // 3. Derive keys — wrap in EncryptionKey so the raw bytes zeroize on drop.
    let old_key = EncryptionKey::new(encryption::derive_key(&old_password, &current_salt)?);
    let new_salt = encryption::generate_salt_v3();
    let new_key = EncryptionKey::new(encryption::derive_key(&new_password, &new_salt)?);
    let new_hash = encryption::hash_password(&new_password)?;

    // 4. Re-encrypt every entry + swap vault hash/salt atomically.
    crate::rekey::reencrypt_vault(&db.pool, &vault_id, &new_hash, &new_salt, &old_key, &new_key).await?;

    // 5. Update in-memory key.
    *state.key.lock().unwrap() = Some(new_key);

    Ok(())
}
