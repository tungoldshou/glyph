//! Restore-path tests that do not need the real vault.
//!
//! `vault_drill.rs` covers restore against a copy of the user's actual vault,
//! but it is gated behind `GLYPH_DRILL_*` and therefore never runs in CI. These
//! use a synthetic vault so the guarantees are checked on every `cargo test`:
//!
//! 1. A successful restore locks the session - the pool is gone, so a surviving
//!    key would advertise an unlocked vault that cannot serve a single query.
//! 2. A failure **while the file is being swapped in** rolls the live vault back
//!    and locks the session. This is the regression test for a real bug: the
//!    swap used `?` on `fs::copy`, which truncates the destination before it
//!    writes, so an I/O error part-way through returned early - vault truncated,
//!    `pre_restore` snapshot unrestored, key still installed.

use sqlx::Row;
use std::fs;
use std::path::{Path, PathBuf};

use glyph_lib::backup;
use glyph_lib::database::{self, DbState};
use glyph_lib::encryption;
use glyph_lib::state::{AppState, EncryptionKey};

const PASSWORD: &str = "restore rollback test passphrase";
const SEEDED_ENTRIES: i64 = 3;

fn tmp_dir(tag: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let id = SEQ.fetch_add(1, Ordering::SeqCst);
    let mut p = std::env::temp_dir();
    p.push(format!(
        "glyph-restore-{}-{}-{}",
        tag,
        std::process::id(),
        id
    ));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

/// Create an encrypted vault with a few entries and return its path.
async fn seed_vault(dir: &Path) -> PathBuf {
    let db_path = dir.join("glyph.db");
    let pool = database::open_encrypted_pool(&db_path, PASSWORD, true)
        .await
        .expect("create encrypted vault");

    let vault_id = uuid::Uuid::new_v4().to_string();
    let master_hash = encryption::hash_password(PASSWORD).unwrap();
    let key_salt = encryption::generate_salt_v3();

    sqlx::query("INSERT INTO vaults (id, name, master_hash, key_salt) VALUES (?, ?, ?, ?)")
        .bind(&vault_id)
        .bind("Default Vault")
        .bind(&master_hash)
        .bind(&key_salt)
        .execute(&pool)
        .await
        .unwrap();

    let key = EncryptionKey::new(encryption::derive_key(PASSWORD, &key_salt).unwrap());

    for title in ["alpha", "beta", "gamma"] {
        let entry_id = uuid::Uuid::new_v4().to_string();
        let encrypted_title = encryption::encrypt_required(
            title,
            key.as_bytes(),
            &encryption::entry_aad(&entry_id, "title"),
        )
        .unwrap();
        let encrypted_password = encryption::encrypt_required(
            "s3cret",
            key.as_bytes(),
            &encryption::entry_aad(&entry_id, "password"),
        )
        .unwrap();

        sqlx::query(
            "INSERT INTO entries (id, vault_id, title, encrypted_password, is_favorite) \
             VALUES (?, ?, ?, ?, 0)",
        )
        .bind(&entry_id)
        .bind(&vault_id)
        .bind(encrypted_title)
        .bind(encrypted_password)
        .execute(&pool)
        .await
        .unwrap();
    }

    pool.close().await;
    db_path
}

/// Produce a backup the way the product does.
///
/// A plain `fs::copy` of a live vault is **not** a valid backup: commits sit in
/// `glyph.db-wal` and `SqlitePool::close()` does not checkpoint them, so the
/// copy comes out empty. Building the fixture through `snapshot_to_file` (which
/// uses `VACUUM INTO`) is the only way to get a file worth restoring.
async fn make_backup(db_path: &Path, backup_path: &Path) {
    let pool = database::open_encrypted_pool(db_path, PASSWORD, false)
        .await
        .expect("open vault to snapshot");
    database::snapshot_to_file(Some(&pool), db_path, backup_path)
        .await
        .expect("snapshot the vault");
    pool.close().await;
}

/// Open the vault and return how many entries it holds. Panics if the password
/// no longer works, which is exactly what we need to detect.
async fn entry_count(db_path: &Path) -> i64 {
    let pool = database::open_encrypted_pool(db_path, PASSWORD, false)
        .await
        .expect("vault must still open with its original password");
    let count = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM entries")
        .fetch_one(&pool)
        .await
        .unwrap();
    pool.close().await;
    count
}

/// Unlock a `DbState`/`AppState` pair the way `login` would.
async fn unlocked(db_path: &Path) -> (DbState, AppState) {
    let pool = database::open_encrypted_pool(db_path, PASSWORD, false)
        .await
        .expect("open vault");
    let row = sqlx::query("SELECT key_salt FROM vaults LIMIT 1")
        .fetch_one(&pool)
        .await
        .unwrap();
    let key_salt: String = row.get("key_salt");

    let db = DbState::new();
    db.set(pool);

    let state = AppState::new();
    state.set_key(EncryptionKey::new(
        encryption::derive_key(PASSWORD, &key_salt).unwrap(),
    ));
    (db, state)
}

/// A restore that succeeds must leave the vault locked, because the pool it was
/// using has been closed.
#[tokio::test]
async fn successful_restore_locks_the_session() {
    let dir = tmp_dir("ok");
    let db_path = seed_vault(&dir).await;
    let backups_dir = dir.join("backups");
    fs::create_dir_all(&backups_dir).unwrap();

    let backup_path = backups_dir.join("glyph_backup_copy.db");
    make_backup(&db_path, &backup_path).await;
    assert_eq!(
        entry_count(&backup_path).await,
        SEEDED_ENTRIES,
        "the backup fixture itself must contain the entries"
    );

    let (db, state) = unlocked(&db_path).await;
    assert!(state.is_unlocked(), "precondition: session is unlocked");

    backup::restore_vault_from_backup(&db_path, &backups_dir, &backup_path, &db, &state)
        .await
        .expect("restore of a valid backup should succeed");

    assert!(
        !state.is_unlocked(),
        "restore must clear the in-memory key so the app re-prompts for a password"
    );
    assert!(db.get().is_err(), "restore must leave the pool closed");
    assert_eq!(
        entry_count(&db_path).await,
        SEEDED_ENTRIES,
        "restore must not lose entries"
    );
}

/// The regression test: a failure while the backup is being brought in must
/// lock the session, not leave a key installed over a closed pool.
///
/// The failure is produced by handing `fs::copy` a directory as the source, which
/// fails on the first read. `fs::copy` refuses a non-regular source before it
/// would truncate a destination, so the live vault survives this particular
/// trigger — but before the fix the `?` on that call returned early, skipping
/// `state.clear()` and leaving an unlocked session whose pool was already gone,
/// erroring on every command until the app was restarted.
#[tokio::test]
async fn failed_swap_locks_the_session_instead_of_leaving_it_unlocked() {
    let dir = tmp_dir("fail");
    let db_path = seed_vault(&dir).await;
    let backups_dir = dir.join("backups");
    fs::create_dir_all(&backups_dir).unwrap();

    let (db, state) = unlocked(&db_path).await;
    assert!(state.is_unlocked(), "precondition: session is unlocked");

    let broken_source = backups_dir.join("not-a-file");
    fs::create_dir(&broken_source).unwrap();

    let err =
        backup::restore_vault_from_backup(&db_path, &backups_dir, &broken_source, &db, &state)
            .await
            .expect_err("restore must fail when the copy dies");
    eprintln!("[restore] failed swap reported: {}", err);

    assert!(
        !state.is_unlocked(),
        "a failed restore must lock the session, not leave a keyless pool behind"
    );
    assert!(
        db.get().is_err(),
        "a failed restore must leave the pool closed"
    );
    assert_eq!(
        entry_count(&db_path).await,
        SEEDED_ENTRIES,
        "a failed swap must not destroy the live vault"
    );
}

/// A backup that fails the header check is rejected **before** the live database
/// is touched, so the worst outcome is "nothing happened, log in again".
#[tokio::test]
async fn junk_backup_is_rejected_without_touching_the_vault() {
    let dir = tmp_dir("junk");
    let db_path = seed_vault(&dir).await;
    let backups_dir = dir.join("backups");
    fs::create_dir_all(&backups_dir).unwrap();

    let junk = backups_dir.join("glyph_backup_junk.db");
    fs::write(&junk, vec![0x41u8; 4096]).unwrap();

    let (db, state) = unlocked(&db_path).await;

    let err = backup::restore_vault_from_backup(&db_path, &backups_dir, &junk, &db, &state)
        .await
        .expect_err("a junk backup must be rejected");
    eprintln!("[restore] junk reported: {}", err);

    assert!(
        err.contains("not a valid database"),
        "the rejection should say what is wrong, got: {}",
        err
    );
    assert!(
        !state.is_unlocked(),
        "a rejected restore must still lock the session"
    );
    assert_eq!(
        entry_count(&db_path).await,
        SEEDED_ENTRIES,
        "a rejected backup must leave the live vault untouched"
    );
    assert!(
        !db_path.with_extension("db.restore.tmp").exists(),
        "the staging file must be cleaned up on rejection"
    );
}

/// A snapshot taken while the vault was locked is a *pair*: the main file plus a
/// `-wal` holding every commit that never made it into the main file.
///
/// Restoring such a snapshot must install both halves. Installing only the main
/// file is the worst outcome the backup path can produce — a vault that opens,
/// looks fine, and has silently lost its newest entries — and it is precisely the
/// file a user picks to undo a bad restore.
///
/// This is the regression test for that bug: the staging step used to copy
/// `source_path` alone and then purge the live sidecars, so the WAL was dropped
/// after the main file had already replaced the vault.
#[tokio::test]
async fn restoring_a_snapshot_with_a_wal_keeps_the_commits_in_it() {
    // Source vault, left open so its commits stay in the WAL. `seed_vault`
    // closes its pool at the end, which checkpoints and removes the WAL — the
    // opposite of what this test needs — so it is re-opened and kept alive while
    // the snapshot is taken.
    let src_dir = tmp_dir("wal-src");
    let src_db_path = seed_vault(&src_dir).await;
    let src_pool = database::open_encrypted_pool(&src_db_path, PASSWORD, false)
        .await
        .expect("re-open source vault");

    // A commit made *after* the clean close above: this is the one that lives
    // only in the WAL. Without it the main file would already be complete and
    // the test could not tell a WAL-installing restore from a WAL-dropping one.
    let vault_row = sqlx::query("SELECT id, key_salt FROM vaults LIMIT 1")
        .fetch_one(&src_pool)
        .await
        .expect("read source vault row");
    let src_vault_id: String = vault_row.get("id");
    let src_key_salt: String = vault_row.get("key_salt");
    let src_key = encryption::derive_key(PASSWORD, &src_key_salt).expect("derive source key");
    let entry_id = uuid::Uuid::new_v4().to_string();
    sqlx::query(
        "INSERT INTO entries (id, vault_id, title, encrypted_password, is_favorite) \
         VALUES (?, ?, ?, ?, 0)",
    )
    .bind(&entry_id)
    .bind(&src_vault_id)
    .bind(
        encryption::encrypt_required(
            "wal-only-entry",
            &src_key,
            &encryption::entry_aad(&entry_id, "title"),
        )
        .unwrap(),
    )
    .bind(
        encryption::encrypt_required(
            "s3cret",
            &src_key,
            &encryption::entry_aad(&entry_id, "password"),
        )
        .unwrap(),
    )
    .execute(&src_pool)
    .await
    .expect("insert the WAL-only entry");

    let backup_path = src_dir.join("glyph_backup_locked.db");
    database::snapshot_to_file(None, &src_db_path, &backup_path)
        .await
        .expect("take a locked-mode snapshot");

    assert!(
        database::sidecar_path(&backup_path, "-wal").exists(),
        "precondition: the locked-mode snapshot must carry a WAL, otherwise this test proves nothing"
    );
    drop(src_pool);

    // Target vault that gets replaced.
    let dst_dir = tmp_dir("wal-dst");
    let dst_db_path = seed_vault(&dst_dir).await;
    assert_eq!(entry_count(&dst_db_path).await, SEEDED_ENTRIES);

    let (db, state) = unlocked(&dst_db_path).await;
    backup::restore_vault_from_backup(&dst_db_path, &dst_dir, &backup_path, &db, &state)
        .await
        .expect("restore the WAL-carrying snapshot");

    assert!(!state.is_unlocked(), "a restore must lock the session");

    // If only the main file had been installed, this open would fail outright:
    // the schema and every row live in the WAL, so the main file alone is a bare
    // 4 KiB header.
    assert_eq!(
        entry_count(&dst_db_path).await,
        SEEDED_ENTRIES + 1,
        "the restored vault must contain the entry that lived only in the snapshot's WAL — \
         dropping it is a silent partial restore, not a failed one"
    );
}

// ---------------------------------------------------------------------------
// `pre_restore` snapshot naming
// ---------------------------------------------------------------------------

/// Names of the `pre_restore` snapshots sitting in `dir`, sorted.
fn pre_restore_names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .flatten()
        .filter_map(|e| e.file_name().to_str().map(str::to_string))
        .filter(|n| n.starts_with("glyph_pre_restore_") && n.ends_with(".db"))
        .collect();
    names.sort();
    names
}

/// Block until the start of a fresh wall-clock second.
///
/// The point of the test below is that two restores land in the *same* second.
/// Without this alignment a second-resolution name could still produce two
/// files by crossing a boundary, and the test would pass on the buggy code.
fn wait_for_fresh_second() {
    use std::time::{Duration, SystemTime, UNIX_EPOCH};
    loop {
        let elapsed = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        if elapsed.subsec_millis() < 40 {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Two restores inside the same wall-clock second must keep two snapshots.
///
/// The snapshot name was second-resolution, so the second restore wrote its
/// snapshot over the first one's: the safety net for one bad restore silently
/// destroyed the safety net for the previous one.
#[tokio::test]
async fn two_restores_in_the_same_second_keep_both_snapshots() {
    let src_dir = tmp_dir("pr-src");
    let src_db_path = seed_vault(&src_dir).await;
    let backup_path = src_dir.join("glyph_backup_src.db");
    make_backup(&src_db_path, &backup_path).await;

    let dst_dir = tmp_dir("pr-dst");
    let dst_db_path = seed_vault(&dst_dir).await;

    // Unlock once, outside the timed window: `unlocked()` derives a key with
    // Argon2 (~0.6 s), which would push the two restores into different seconds
    // and hide the very collision this test is about. The first restore uses the
    // live pool; the second one runs on the locked path, because a restore closes
    // the pool and clears the key.
    let (db, state) = unlocked(&dst_db_path).await;

    wait_for_fresh_second();

    for attempt in 1..=2 {
        backup::restore_vault_from_backup(&dst_db_path, &dst_dir, &backup_path, &db, &state)
            .await
            .unwrap_or_else(|e| panic!("restore #{attempt} failed: {e}"));
    }

    let names = pre_restore_names(&dst_dir);
    assert_eq!(
        names.len(),
        2,
        "each restore must keep its own snapshot; got {names:?}"
    );

    // Fixed-width, sortable, and fine-grained enough to tell two restores in the
    // same second apart: `%Y-%m-%d_%H-%M-%S-%3f`.
    let stamp = names[0]
        .trim_start_matches("glyph_pre_restore_")
        .trim_end_matches(".db");
    assert_eq!(
        stamp.len(),
        "2026-01-01_00-00-00-000".len(),
        "snapshot stamp must carry milliseconds, got {stamp:?}"
    );
}
