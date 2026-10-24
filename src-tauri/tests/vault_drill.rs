//! Drill the two destructive flows against a **copy of the real vault**.
//!
//! Unit tests seed their own synthetic databases, which proves the logic but
//! not that it survives contact with a vault that was written by older builds
//! (legacy salts, mixed timestamp formats, WAL sidecars, real backup files).
//! This suite takes a path to a copy of the live vault from the environment and
//! runs the exact code paths the app will run on it.
//!
//! Both tests are skipped when the env var is absent, so `cargo test` stays
//! hermetic on a machine with no vault.
//!
//! Run it with:
//!
//! ```text
//! GLYPH_DRILL_DB=/path/to/copy-of-glyph.db \
//! GLYPH_DRILL_PASSWORD='...' \
//! cargo test --test vault_drill -- --nocapture --test-threads=1
//! ```

use sqlx::Row;
use std::fs;
use std::path::{Path, PathBuf};

use glyph_lib::backup;
use glyph_lib::database::{self, DbState};
use glyph_lib::encryption;
use glyph_lib::rekey::{self, AtomicRekey};
use glyph_lib::state::{AppState, EncryptionKey};

/// Copy the drill vault into a scratch dir so the test can never touch the
/// original. Every test gets its own copy.
///
/// The `-wal`/`-shm` sidecars are copied too. This is not optional: the vault
/// runs in WAL mode, so recent commits live in the `-wal` file and a copy of
/// `glyph.db` alone silently loses them. Skipping the sidecars makes the drill
/// assert against a stale snapshot — it passes while proving nothing about the
/// data the user actually has.
///
/// Returns `None` (skip) only when the drill was not requested at all. When
/// `GLYPH_DRILL_REQUIRE=1` is set — which `scripts/drill-real-vault.sh` does —
/// a missing vault or password is a hard failure instead of a silent skip, so
/// a "passing" run can never mean "did not actually run".
fn scratch_copy(tag: &str) -> Option<(PathBuf, String)> {
    let required = std::env::var("GLYPH_DRILL_REQUIRE").is_ok_and(|v| v == "1");
    let src = std::env::var("GLYPH_DRILL_DB");
    let password = std::env::var("GLYPH_DRILL_PASSWORD");

    let (src, password) = match (src, password) {
        (Ok(src), Ok(password)) => (src, password),
        _ if required => panic!(
            "GLYPH_DRILL_REQUIRE=1 but GLYPH_DRILL_DB / GLYPH_DRILL_PASSWORD are not both set"
        ),
        _ => return None,
    };

    let mut dir = std::env::temp_dir();
    dir.push(format!(
        "glyph-drill-{}-{}-{}",
        tag,
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create scratch dir");

    let src_path = PathBuf::from(&src);
    let db_path = dir.join("glyph.db");
    fs::copy(&src_path, &db_path).expect("copy drill vault");

    // Sidecars must keep their names relative to the db file or SQLite will not
    // find them.
    for suffix in ["-wal", "-shm"] {
        let from = PathBuf::from(format!("{}{}", src_path.display(), suffix));
        if from.exists() {
            let to = PathBuf::from(format!("{}{}", db_path.display(), suffix));
            fs::copy(&from, &to).expect("copy drill vault sidecar");
        }
    }

    Some((db_path, password))
}

async fn entry_count(db_path: &Path, password: &str) -> i64 {
    let pool = database::open_encrypted_pool(db_path, password, false)
        .await
        .expect("open vault");
    let n = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM entries")
        .fetch_one(&pool)
        .await
        .expect("count entries");
    pool.close().await;
    n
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

/// Read `master_hash` / `key_salt` with `password`.
async fn read_vault_row(db_path: &Path, password: &str) -> (String, String) {
    let pool = database::open_encrypted_pool(db_path, password, false)
        .await
        .expect("open vault for metadata");
    let row = sqlx::query("SELECT master_hash, key_salt FROM vaults LIMIT 1")
        .fetch_one(&pool)
        .await
        .expect("vault row");
    let hash: String = row.get("master_hash");
    let salt: String = row.get("key_salt");
    pool.close().await;
    (hash, salt)
}

/// Decrypt every entry title with `key` — proves the column-level re-encrypt
/// really re-keyed the data and did not just rewrite ciphertext garbage.
async fn all_titles_decrypt(db_path: &Path, password: &str, key: &EncryptionKey) -> Vec<String> {
    let pool = database::open_encrypted_pool(db_path, password, false)
        .await
        .expect("open vault to read entries");
    let rows = sqlx::query("SELECT id, title FROM entries ORDER BY id")
        .fetch_all(&pool)
        .await
        .expect("read entries");
    pool.close().await;

    rows.iter()
        .map(|row| {
            let id: String = row.get("id");
            let title: String = row.get("title");
            encryption::decrypt_required(
                &title,
                key.as_bytes(),
                &encryption::entry_aad(&id, "title"),
            )
            .unwrap_or_else(|e| panic!("entry {} title must decrypt: {}", id, e))
        })
        .collect()
}

/// A real change-master-password run against a copy of the real vault.
///
/// Asserts the guarantees the user actually cares about: the old password stops
/// working, the new one works, and every entry is still readable afterwards.
#[tokio::test]
async fn real_vault_survives_a_master_password_change() {
    let Some((db_path, old_password)) = scratch_copy("rekey-ok") else {
        eprintln!("SKIPPED (no drill vault configured): this test did NOT run");
        return;
    };
    let new_password = "drill-new-master-password-2026";

    let before = entry_count(&db_path, &old_password).await;
    assert!(before > 0, "drill vault should contain entries");
    let (_old_hash, old_salt) = read_vault_row(&db_path, &old_password).await;

    // Snapshot first, exactly like the command does.
    let snapshot_path = db_path.with_file_name("pre_rekey_drill.db");
    let pool = database::open_encrypted_pool(&db_path, &old_password, false)
        .await
        .unwrap();
    database::snapshot_to_file(Some(&pool), &db_path, &snapshot_path)
        .await
        .unwrap();
    pool.close().await;

    let db = DbState::new();
    db.set(
        database::open_encrypted_pool(&db_path, &old_password, false)
            .await
            .unwrap(),
    );

    let old_key = EncryptionKey::new(encryption::derive_key(&old_password, &old_salt).unwrap());
    let new_salt = encryption::generate_salt_v3();
    let new_key = EncryptionKey::new(encryption::derive_key(new_password, &new_salt).unwrap());
    let new_hash = encryption::hash_password(new_password).unwrap();

    let vault_id: String = {
        let pool = database::open_encrypted_pool(&db_path, &old_password, false)
            .await
            .unwrap();
        let id = sqlx::query_scalar::<_, String>("SELECT id FROM vaults LIMIT 1")
            .fetch_one(&pool)
            .await
            .unwrap();
        pool.close().await;
        id
    };
    let rekey = AtomicRekey {
        db_path: &db_path,
        snapshot_path: &snapshot_path,
        vault_id: &vault_id,
        old_password: &old_password,
        new_password,
        old_key: &old_key,
        new_key: &new_key,
        new_hash: &new_hash,
        new_salt: &new_salt,
    };

    rekey::atomic_change_master_password(&db, &rekey)
        .await
        .expect("rekey of the real vault should succeed");
    db.close().await;

    assert!(
        !can_open(&db_path, &old_password).await,
        "old password must no longer open the vault"
    );
    assert!(
        can_open(&db_path, new_password).await,
        "new password must open the vault"
    );
    assert_eq!(
        entry_count(&db_path, new_password).await,
        before,
        "no entries may be lost during a rekey"
    );

    let titles = all_titles_decrypt(&db_path, new_password, &new_key).await;
    assert_eq!(titles.len() as i64, before, "every entry must decrypt");
    assert!(
        titles.iter().all(|t| !t.is_empty()),
        "decrypted titles must not be empty"
    );

    // The snapshot must still be openable with the OLD password: that is the
    // only way back if a later step goes wrong.
    assert!(
        can_open(&snapshot_path, &old_password).await,
        "pre-rekey snapshot must remain openable with the old password"
    );
}

/// Force a mid-flight failure and prove the rollback leaves the vault exactly
/// as it was — same password, same hash, same rows.
#[tokio::test]
async fn real_vault_rolls_back_a_failed_master_password_change() {
    let Some((db_path, old_password)) = scratch_copy("rekey-fail") else {
        eprintln!("SKIPPED (no drill vault configured): this test did NOT run");
        return;
    };
    let new_password = "drill-new-master-password-2026";

    let before = entry_count(&db_path, &old_password).await;
    let (old_hash, old_salt) = read_vault_row(&db_path, &old_password).await;

    let snapshot_path = db_path.with_file_name("pre_rekey_drill.db");
    let pool = database::open_encrypted_pool(&db_path, &old_password, false)
        .await
        .unwrap();
    database::snapshot_to_file(Some(&pool), &db_path, &snapshot_path)
        .await
        .unwrap();

    // Corrupt exactly one row so the per-column re-encrypt fails part-way: the
    // ciphertext is well-formed base64 but is not a valid ChaCha20-Poly1305
    // message, so `decrypt_aad` errors out *after* `PRAGMA rekey` already ran.
    let bad_id: String = sqlx::query_scalar::<_, String>("SELECT id FROM entries LIMIT 1")
        .fetch_one(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE entries SET encrypted_password = ? WHERE id = ?")
        .bind("v1:bm90LXZhbGlkLWNpcGhlcnRleHQ=")
        .bind(&bad_id)
        .execute(&pool)
        .await
        .unwrap();
    pool.close().await;

    let db = DbState::new();
    db.set(
        database::open_encrypted_pool(&db_path, &old_password, false)
            .await
            .unwrap(),
    );

    let old_key = EncryptionKey::new(encryption::derive_key(&old_password, &old_salt).unwrap());
    let new_salt = encryption::generate_salt_v3();
    let new_key = EncryptionKey::new(encryption::derive_key(new_password, &new_salt).unwrap());
    let new_hash = encryption::hash_password(new_password).unwrap();
    let vault_id: String = {
        let pool = database::open_encrypted_pool(&db_path, &old_password, false)
            .await
            .unwrap();
        let id = sqlx::query_scalar::<_, String>("SELECT id FROM vaults LIMIT 1")
            .fetch_one(&pool)
            .await
            .unwrap();
        pool.close().await;
        id
    };

    let rekey = AtomicRekey {
        db_path: &db_path,
        snapshot_path: &snapshot_path,
        vault_id: &vault_id,
        old_password: &old_password,
        new_password,
        old_key: &old_key,
        new_key: &new_key,
        new_hash: &new_hash,
        new_salt: &new_salt,
    };

    let err = rekey::atomic_change_master_password(&db, &rekey)
        .await
        .expect_err("rekey must fail on a corrupted row");
    db.close().await;
    eprintln!("[drill] rollback reported: {}", err);

    // The whole point: the vault is exactly where it started.
    assert!(
        can_open(&db_path, &old_password).await,
        "old password must still open the vault after a rollback"
    );
    assert!(
        !can_open(&db_path, new_password).await,
        "new password must NOT open the vault after a rollback"
    );
    let (hash_after, salt_after) = read_vault_row(&db_path, &old_password).await;
    assert_eq!(hash_after, old_hash, "master_hash must be unchanged");
    assert_eq!(salt_after, old_salt, "key_salt must be unchanged");
    assert_eq!(
        entry_count(&db_path, &old_password).await,
        before,
        "no rows may be lost by a rollback"
    );
}

/// Restore a real backup and assert the two behaviours the user asked about:
/// the header is validated, and the session is force-locked afterwards.
#[tokio::test]
async fn real_vault_restore_locks_the_session_and_checks_the_header() {
    let Some((db_path, password)) = scratch_copy("restore") else {
        eprintln!("SKIPPED (no drill vault configured): this test did NOT run");
        return;
    };
    let backups_dir = db_path.with_file_name("backups");
    fs::create_dir_all(&backups_dir).unwrap();

    // A genuine, openable backup of this vault.
    let good_backup = backups_dir.join("glyph_backup_drill_ok.db");
    let pool = database::open_encrypted_pool(&db_path, &password, false)
        .await
        .unwrap();
    database::snapshot_to_file(Some(&pool), &db_path, &good_backup)
        .await
        .unwrap();
    pool.close().await;

    let before = entry_count(&db_path, &password).await;

    let db = DbState::new();
    db.set(
        database::open_encrypted_pool(&db_path, &password, false)
            .await
            .unwrap(),
    );
    let state = AppState::new();
    let salt = read_vault_row(&db_path, &password).await.1;
    state.set_key(EncryptionKey::new(
        encryption::derive_key(&password, &salt).unwrap(),
    ));
    assert!(state.is_unlocked(), "precondition: vault is unlocked");

    backup::restore_vault_from_backup(&db_path, &backups_dir, &good_backup, &db, &state)
        .await
        .expect("restore of a valid backup should succeed");

    // Behaviour 1: the session is force-locked.
    assert!(
        !state.is_unlocked(),
        "restore must clear the in-memory key (forced logout)"
    );
    assert!(
        db.get().is_err(),
        "restore must leave the pool closed so the app re-prompts for the password"
    );
    assert_eq!(
        entry_count(&db_path, &password).await,
        before,
        "restore must not lose entries"
    );

    // Behaviour 2: a junk file is rejected by the header check, and the live
    // vault is rolled back rather than replaced.
    let junk = backups_dir.join("glyph_backup_drill_junk.db");
    fs::write(&junk, vec![0x41u8; 4096]).unwrap();
    assert!(
        backup::validate_restored_file(&junk).is_err(),
        "header check must reject a non-database file"
    );

    // A plaintext SQLite file must be rejected too — swapping one in would put
    // an unencrypted vault on disk under the encrypted database's name.
    let plaintext = backups_dir.join("glyph_backup_drill_plain.db");
    let mut plain_bytes = vec![0u8; 1024];
    plain_bytes[..16].copy_from_slice(b"SQLite format 3\x00");
    fs::write(&plaintext, &plain_bytes).unwrap();
    assert!(
        backup::validate_restored_file(&plaintext).is_err(),
        "header check must reject an unencrypted SQLite file"
    );

    // A zero-filled file of a plausible size must be rejected as well: it has
    // no plaintext magic, so only the entropy check can catch it.
    let zeros = backups_dir.join("glyph_backup_drill_zeros.db");
    fs::write(&zeros, vec![0u8; 4096]).unwrap();
    assert!(
        backup::validate_restored_file(&zeros).is_err(),
        "header check must reject a zero-filled file"
    );

    let db2 = DbState::new();
    db2.set(
        database::open_encrypted_pool(&db_path, &password, false)
            .await
            .unwrap(),
    );
    let state2 = AppState::new();
    state2.set_key(EncryptionKey::new(
        encryption::derive_key(&password, &salt).unwrap(),
    ));

    let err = backup::restore_vault_from_backup(&db_path, &backups_dir, &junk, &db2, &state2)
        .await
        .expect_err("restoring a junk file must fail");
    eprintln!("[drill] rejected restore reported: {}", err);

    assert!(
        !state2.is_unlocked(),
        "a rejected restore must also lock the session"
    );
    assert!(
        can_open(&db_path, &password).await,
        "the live vault must survive a rejected restore"
    );
    assert_eq!(
        entry_count(&db_path, &password).await,
        before,
        "a rejected restore must roll back to the pre-restore vault"
    );
}
