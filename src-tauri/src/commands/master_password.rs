use sqlx::Row;
use tauri::State;
use zeroize::Zeroizing;

use crate::database::DbState;
use crate::encryption;
use crate::rekey::AtomicRekey;
use crate::state::{AppState, EncryptionKey};

/// Change the master password: rewrite the SQLCipher file passphrase, then
/// re-encrypt every row under a key derived from the new password. Either both
/// happen or the vault is restored from the snapshot taken up front.
///
/// The old implementation ran the column re-encrypt first and then rekeyed the
/// file with no rollback path, so a failure in between left a vault whose rows
/// were encrypted with a key derived from the new password while the file was
/// still keyed with the old one — permanently unopenable.
#[tauri::command]
pub async fn change_master_password(
    old_password: String,
    new_password: String,
    app_handle: tauri::AppHandle,
    db: State<'_, DbState>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let old_password = Zeroizing::new(old_password);
    let new_password = Zeroizing::new(new_password);

    // 1. Authenticate against the currently unlocked vault.
    let pool = db.get()?;
    let row = sqlx::query("SELECT id, master_hash, key_salt FROM vaults LIMIT 1")
        .fetch_optional(&pool)
        .await
        .map_err(crate::errors::redact_db)?;
    let (vault_id, current_hash, current_salt): (String, String, String) = match row {
        Some(r) => (r.get("id"), r.get("master_hash"), r.get("key_salt")),
        None => return Err("Vault not initialized".into()),
    };
    if !encryption::verify_password(&old_password, &current_hash) {
        return Err("Incorrect old password".into());
    }

    // 2. Validate the new password before touching anything.
    encryption::validate_master_password(&new_password)?;

    if old_password.as_str() == new_password.as_str() {
        return Err("New password must differ from the current one".into());
    }

    // 3. Take the rollback snapshot. `pre_rekey` snapshots live outside the
    //    normal 5-file rotation, so they cannot be evicted mid-operation.
    let snapshot_path = crate::backup::create_pre_rekey_snapshot(&app_handle, &db).await?;

    // 4. Derive both keys before the file is touched, so a derivation failure
    //    cannot leave the file rekeyed with no way to re-encrypt the rows.
    let old_key = EncryptionKey::new(encryption::derive_key(&old_password, &current_salt)?);
    let new_salt = encryption::generate_salt_v3();
    let new_key = EncryptionKey::new(encryption::derive_key(&new_password, &new_salt)?);
    let new_hash = encryption::hash_password(&new_password)?;

    let db_path = crate::database::get_db_path(&app_handle)?;
    let rekey = AtomicRekey {
        db_path: &db_path,
        snapshot_path: &snapshot_path,
        vault_id: &vault_id,
        old_password: &old_password,
        new_password: &new_password,
        old_key: &old_key,
        new_key: &new_key,
        new_hash: &new_hash,
        new_salt: &new_salt,
    };

    // 5-7. rekey file -> reopen with new passphrase -> re-encrypt rows, with
    //      automatic rollback to the snapshot on any failure.
    crate::rekey::atomic_change_master_password(&db, &rekey).await?;

    // Only now is the new key authoritative in memory.
    state.set_key(new_key);
    Ok(())
}
