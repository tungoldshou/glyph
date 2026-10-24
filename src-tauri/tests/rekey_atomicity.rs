//! End-to-end tests for master-password rotation.
//!
//! These drive the real SQLCipher pool, the real snapshot/restore path and the
//! real rekey code — no mocks, no in-memory databases. That is deliberate: the
//! bug being fixed was an ordering bug between `PRAGMA rekey` (which rewrites
//! the file header) and the per-column re-encrypt (which rewrites rows), and
//! nothing short of an actual encrypted file on disk can catch it.
//!
//! Two guarantees are covered:
//! 1. A successful change leaves a file that the **old** password cannot open
//!    and the **new** one can, with entries decryptable under the new key.
//! 2. A failure part-way through leaves the vault exactly as it was: the old
//!    password still opens it and `master_hash` is still the old value.

use sqlx::{Executor, Row, SqlitePool};
use std::fs;
use std::path::{Path, PathBuf};

use glyph_lib::database::{self, DbState};
use glyph_lib::encryption;
use glyph_lib::rekey::{self, AtomicRekey};
use glyph_lib::state::EncryptionKey;

const OLD_PASSWORD: &str = "correct horse battery staple";
const NEW_PASSWORD: &str = "a completely different passphrase";

fn tmp_dir(tag: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let id = SEQ.fetch_add(1, Ordering::SeqCst);
    let mut p = std::env::temp_dir();
    p.push(format!("glyph-rekey-{}-{}-{}", tag, std::process::id(), id));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

/// Seed a vault with one decryptable entry, all under `password`.
async fn seed_vault(db_path: &Path, password: &str) -> (String, String, String, String) {
    let pool = database::open_encrypted_pool(db_path, password, true)
        .await
        .expect("create encrypted vault");

    let vault_id = uuid::Uuid::new_v4().to_string();
    let master_hash = encryption::hash_password(password).unwrap();
    let key_salt = encryption::generate_salt_v3();

    sqlx::query("INSERT INTO vaults (id, name, master_hash, key_salt) VALUES (?, ?, ?, ?)")
        .bind(&vault_id)
        .bind("Default Vault")
        .bind(&master_hash)
        .bind(&key_salt)
        .execute(&pool)
        .await
        .unwrap();

    let key = EncryptionKey::new(encryption::derive_key(password, &key_salt).unwrap());
    let entry_id = uuid::Uuid::new_v4().to_string();

    let title = encryption::encrypt_required(
        "example.com",
        key.as_bytes(),
        &encryption::entry_aad(&entry_id, "title"),
    )
    .unwrap();
    let username = encryption::maybe_encrypt(
        &Some("alice".to_string()),
        key.as_bytes(),
        &encryption::entry_aad(&entry_id, "username"),
    )
    .unwrap();
    let password_enc = encryption::encrypt_required(
        "s3cret-entry-password",
        key.as_bytes(),
        &encryption::entry_aad(&entry_id, "password"),
    )
    .unwrap();
    let notes = encryption::maybe_encrypt(
        &Some("note text".to_string()),
        key.as_bytes(),
        &encryption::entry_aad(&entry_id, "notes"),
    )
    .unwrap();

    sqlx::query(
        "INSERT INTO entries (id, vault_id, title, username, encrypted_password, encrypted_notes, url, category, is_favorite) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, 0)",
    )
    .bind(&entry_id)
    .bind(&vault_id)
    .bind(title)
    .bind(username)
    .bind(password_enc)
    .bind(notes)
    .bind(Option::<String>::None)
    .bind(Some("login".to_string()))
    .execute(&pool)
    .await
    .unwrap();

    pool.close().await;
    (vault_id, master_hash, key_salt, entry_id)
}

async fn can_open(db_path: &Path, password: &str) -> bool {
    match database::open_encrypted_pool(db_path, password, false).await {
        Ok(pool) => {
            let ok = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM sqlite_master")
                .fetch_one(&pool)
                .await
                .is_ok();
            pool.close().await;
            ok
        }
        Err(_) => false,
    }
}

/// Read `master_hash` / `key_salt` straight out of the file with `password`.
async fn read_vault_row(db_path: &Path, password: &str) -> (String, String) {
    let pool = database::open_encrypted_pool(db_path, password, false)
        .await
        .expect("open vault to read metadata");
    let row = sqlx::query("SELECT master_hash, key_salt FROM vaults LIMIT 1")
        .fetch_one(&pool)
        .await
        .expect("vault row");
    let hash: String = row.get("master_hash");
    let salt: String = row.get("key_salt");
    pool.close().await;
    (hash, salt)
}

/// Decrypt the seeded entry's password column with `key`.
async fn read_entry_password(db_path: &Path, password: &str, key: &EncryptionKey) -> String {
    let pool = database::open_encrypted_pool(db_path, password, false)
        .await
        .expect("open vault to read entry");
    let row = sqlx::query("SELECT id, encrypted_password FROM entries LIMIT 1")
        .fetch_one(&pool)
        .await
        .expect("entry row");
    let id: String = row.get("id");
    let enc: String = row.get("encrypted_password");
    pool.close().await;
    encryption::decrypt_aad(
        &enc,
        key.as_bytes(),
        &encryption::entry_aad(&id, "password"),
    )
    .expect("decrypt entry with the expected key")
}

#[tokio::test]
async fn rekey_succeeds_and_old_password_no_longer_opens_the_vault() {
    let dir = tmp_dir("success");
    let db_path = dir.join("glyph.db");
    let snapshot_path = dir.join("pre_rekey.db");

    let (vault_id, old_hash, old_salt, _entry_id) = seed_vault(&db_path, OLD_PASSWORD).await;

    // Snapshot exactly as the command does, before touching the file.
    let pool = database::open_encrypted_pool(&db_path, OLD_PASSWORD, false)
        .await
        .unwrap();
    database::snapshot_to_file(Some(&pool), &db_path, &snapshot_path)
        .await
        .unwrap();
    pool.close().await;

    let db = DbState::new();
    db.set(
        database::open_encrypted_pool(&db_path, OLD_PASSWORD, false)
            .await
            .unwrap(),
    );

    let old_key = EncryptionKey::new(encryption::derive_key(OLD_PASSWORD, &old_salt).unwrap());
    let new_salt = encryption::generate_salt_v3();
    let new_key = EncryptionKey::new(encryption::derive_key(NEW_PASSWORD, &new_salt).unwrap());
    let new_hash = encryption::hash_password(NEW_PASSWORD).unwrap();

    let rekey = AtomicRekey {
        db_path: &db_path,
        snapshot_path: &snapshot_path,
        vault_id: &vault_id,
        old_password: OLD_PASSWORD,
        new_password: NEW_PASSWORD,
        old_key: &old_key,
        new_key: &new_key,
        new_hash: &new_hash,
        new_salt: &new_salt,
    };

    rekey::atomic_change_master_password(&db, &rekey)
        .await
        .expect("rekey should succeed");
    db.close().await;

    // The file passphrase really changed: old key must be rejected, new accepted.
    assert!(
        !can_open(&db_path, OLD_PASSWORD).await,
        "the old master password must no longer open the vault"
    );
    assert!(
        can_open(&db_path, NEW_PASSWORD).await,
        "the new master password must open the vault"
    );

    // Metadata points at the new credentials.
    let (hash_after, salt_after) = read_vault_row(&db_path, NEW_PASSWORD).await;
    assert_eq!(hash_after, new_hash, "master_hash must be the new hash");
    assert_eq!(salt_after, new_salt, "key_salt must be the new salt");
    assert_ne!(hash_after, old_hash, "master_hash must have changed");

    // And the row ciphertext was re-encrypted under the new data key.
    let decrypted = read_entry_password(&db_path, NEW_PASSWORD, &new_key).await;
    assert_eq!(
        decrypted, "s3cret-entry-password",
        "entries must decrypt with the new key"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn rekey_rolls_back_when_column_reencryption_fails() {
    let dir = tmp_dir("rollback");
    let db_path = dir.join("glyph.db");
    let snapshot_path = dir.join("pre_rekey.db");

    let (vault_id, old_hash, old_salt, entry_id) = seed_vault(&db_path, OLD_PASSWORD).await;

    // Force the column re-encrypt to fail *after* `PRAGMA rekey` has already
    // rewritten the file header: a row whose ciphertext cannot be decrypted.
    // This is the exact window the old implementation had no recovery from.
    {
        let pool = database::open_encrypted_pool(&db_path, OLD_PASSWORD, false)
            .await
            .unwrap();
        sqlx::query("UPDATE entries SET encrypted_password = ? WHERE id = ?")
            .bind("v1:bm90LXZhbGlkLWNpcGhlcnRleHQ=")
            .bind(&entry_id)
            .execute(&pool)
            .await
            .unwrap();
        pool.close().await;
    }

    // Snapshot captures that state, so a correct rollback restores it verbatim.
    let pool = database::open_encrypted_pool(&db_path, OLD_PASSWORD, false)
        .await
        .unwrap();
    database::snapshot_to_file(Some(&pool), &db_path, &snapshot_path)
        .await
        .unwrap();
    pool.close().await;

    let db = DbState::new();
    db.set(
        database::open_encrypted_pool(&db_path, OLD_PASSWORD, false)
            .await
            .unwrap(),
    );

    let old_key = EncryptionKey::new(encryption::derive_key(OLD_PASSWORD, &old_salt).unwrap());
    let new_salt = encryption::generate_salt_v3();
    let new_key = EncryptionKey::new(encryption::derive_key(NEW_PASSWORD, &new_salt).unwrap());
    let new_hash = encryption::hash_password(NEW_PASSWORD).unwrap();

    let rekey = AtomicRekey {
        db_path: &db_path,
        snapshot_path: &snapshot_path,
        vault_id: &vault_id,
        old_password: OLD_PASSWORD,
        new_password: NEW_PASSWORD,
        old_key: &old_key,
        new_key: &new_key,
        new_hash: &new_hash,
        new_salt: &new_salt,
    };

    let err = rekey::atomic_change_master_password(&db, &rekey)
        .await
        .expect_err("rekey must fail when a row cannot be re-encrypted");
    assert!(
        err.contains("已自动回滚到修改前状态"),
        "error must state that the vault was rolled back, got: {}",
        err
    );
    db.close().await;

    // The rollback really undid the file-level rekey.
    assert!(
        can_open(&db_path, OLD_PASSWORD).await,
        "after rollback the OLD password must open the vault again"
    );
    assert!(
        !can_open(&db_path, NEW_PASSWORD).await,
        "after rollback the NEW password must not open the vault"
    );

    // And the auth metadata was never swapped.
    let (hash_after, salt_after) = read_vault_row(&db_path, OLD_PASSWORD).await;
    assert_eq!(
        hash_after, old_hash,
        "master_hash must still be the old value after rollback"
    );
    assert_eq!(
        salt_after, old_salt,
        "key_salt must still be the old value after rollback"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn rekey_rollback_survives_stale_wal_sidecars() {
    // Same failure path, but with the WAL left behind by the rekeyed file. If
    // the restore copied the snapshot back without purging -wal/-shm first,
    // SQLite would replay the stale WAL into it and the vault would not open
    // under any password.
    let dir = tmp_dir("wal");
    let db_path = dir.join("glyph.db");
    let snapshot_path = dir.join("pre_rekey.db");

    let (vault_id, _old_hash, old_salt, entry_id) = seed_vault(&db_path, OLD_PASSWORD).await;

    {
        let pool = database::open_encrypted_pool(&db_path, OLD_PASSWORD, false)
            .await
            .unwrap();
        sqlx::query("UPDATE entries SET encrypted_password = ? WHERE id = ?")
            .bind("v1:bm90LXZhbGlkLWNpcGhlcnRleHQ=")
            .bind(&entry_id)
            .execute(&pool)
            .await
            .unwrap();
        // Make sure a -wal file actually exists on disk.
        pool.execute("PRAGMA wal_checkpoint(PASSIVE);").await.ok();
        pool.close().await;
    }

    let pool = database::open_encrypted_pool(&db_path, OLD_PASSWORD, false)
        .await
        .unwrap();
    database::snapshot_to_file(Some(&pool), &db_path, &snapshot_path)
        .await
        .unwrap();
    pool.close().await;

    let db = DbState::new();
    db.set(
        database::open_encrypted_pool(&db_path, OLD_PASSWORD, false)
            .await
            .unwrap(),
    );

    let old_key = EncryptionKey::new(encryption::derive_key(OLD_PASSWORD, &old_salt).unwrap());
    let new_salt = encryption::generate_salt_v3();
    let new_key = EncryptionKey::new(encryption::derive_key(NEW_PASSWORD, &new_salt).unwrap());
    let new_hash = encryption::hash_password(NEW_PASSWORD).unwrap();

    let rekey = AtomicRekey {
        db_path: &db_path,
        snapshot_path: &snapshot_path,
        vault_id: &vault_id,
        old_password: OLD_PASSWORD,
        new_password: NEW_PASSWORD,
        old_key: &old_key,
        new_key: &new_key,
        new_hash: &new_hash,
        new_salt: &new_salt,
    };

    rekey::atomic_change_master_password(&db, &rekey)
        .await
        .expect_err("rekey must fail");
    db.close().await;

    assert!(
        can_open(&db_path, OLD_PASSWORD).await,
        "restored vault must open with the old password even with WAL sidecars present"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn snapshot_is_a_consistent_copy_of_the_live_database() {
    // The rollback path is only as good as the snapshot, so assert the snapshot
    // is a real, openable copy of the vault taken while the pool is live.
    let dir = tmp_dir("snapshot");
    let db_path = dir.join("glyph.db");
    let snapshot_path = dir.join("snap.db");

    let (_vault_id, _hash, _salt, _entry_id) = seed_vault(&db_path, OLD_PASSWORD).await;

    let pool = database::open_encrypted_pool(&db_path, OLD_PASSWORD, false)
        .await
        .unwrap();
    database::snapshot_to_file(Some(&pool), &db_path, &snapshot_path)
        .await
        .unwrap();
    // Snapshot must be readable while the source pool is still open.
    let snap_pool = database::open_encrypted_pool(&snapshot_path, OLD_PASSWORD, false)
        .await
        .expect("snapshot must open with the same passphrase");
    let count = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM entries")
        .fetch_one(&snap_pool)
        .await
        .unwrap();
    snap_pool.close().await;
    pool.close().await;

    assert_eq!(count, 1, "snapshot must contain the seeded entry");

    // A snapshot must not be readable as plaintext SQLite.
    assert!(
        !database::is_plaintext_sqlite(&snapshot_path).unwrap(),
        "the snapshot must be encrypted, not a plaintext SQLite file"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn password_policy_rejects_weak_input() {
    assert!(encryption::validate_master_password("short").is_err());
    assert!(encryption::validate_master_password("        ").is_err());
    assert!(encryption::validate_master_password("has\0nul!!").is_err());
    assert!(encryption::validate_master_password("long enough").is_ok());
    // Length is counted in characters, so a short CJK passphrase still passes.
    assert!(encryption::validate_master_password("密码密码密码密码").is_ok());
}

#[tokio::test]
async fn restored_snapshot_reports_a_pool_ready_for_use() {
    // `restore_snapshot` returns the reopened pool rather than closing it, so
    // the caller can install it into DbState without a second open. Guard that
    // contract: the returned pool must be usable.
    let dir = tmp_dir("restore");
    let db_path = dir.join("glyph.db");
    let snapshot_path = dir.join("snap.db");

    let (_vault_id, _hash, _salt, _entry_id) = seed_vault(&db_path, OLD_PASSWORD).await;

    let pool = database::open_encrypted_pool(&db_path, OLD_PASSWORD, false)
        .await
        .unwrap();
    database::snapshot_to_file(Some(&pool), &db_path, &snapshot_path)
        .await
        .unwrap();
    pool.close().await;

    // Overwrite the live file with garbage, then restore.
    fs::write(&db_path, b"not a database").unwrap();
    let restored = database::restore_snapshot(&db_path, &snapshot_path, OLD_PASSWORD)
        .await
        .expect("restore must succeed");
    let count = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM entries")
        .fetch_one(&restored)
        .await
        .expect("returned pool must be usable");
    restored.close().await;

    assert_eq!(count, 1, "restored vault must still hold the entry");

    let _ = fs::remove_dir_all(&dir);
}

// Keep `SqlitePool` in scope for the type annotation above.
#[allow(dead_code)]
fn _assert_pool_type(_: Option<SqlitePool>) {}
