//! Lock-screen recovery: the pieces that let the login page offer "restore from
//! a backup".
//!
//! Two things make that feature possible and both are easy to get subtly wrong,
//! so they are pinned here:
//!
//! 1. When the vault is locked there is no pool and no password, so a snapshot
//!    cannot be `VACUUM INTO`d or checkpointed. It has to copy the main file
//!    *and* its `-wal` sidecar, otherwise the copy silently loses every
//!    committed write that has not been merged into the main file yet.
//! 2. Rolling back to a snapshot has to purge the live sidecars first. Leaving a
//!    stale `-wal` next to a freshly copied main file makes SQLite replay a log
//!    that belongs to a different database, which surfaces as
//!    "file is not a database".
//!
//! The command wrappers themselves (`list_backups_for_recovery`,
//! `restore_backup_for_recovery`) are thin on purpose: they gate on
//! `require_locked` and then call the exact same code as the in-session path.
//! `restore_rollback.rs` covers that shared code; this file covers the
//! locked-state plumbing it depends on.

use std::fs;
use std::path::{Path, PathBuf};

use glyph_lib::database;
use glyph_lib::encryption;
use glyph_lib::state::{AppState, EncryptionKey};

const PASSWORD: &str = "locked recovery test passphrase";

fn tmp_dir(tag: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let id = SEQ.fetch_add(1, Ordering::SeqCst);
    let mut p = std::env::temp_dir();
    p.push(format!(
        "glyph-locked-{}-{}-{}",
        tag,
        std::process::id(),
        id
    ));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

async fn seeded_vault(dir: &Path, titles: &[&str]) -> (sqlx::SqlitePool, PathBuf) {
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
    for title in titles {
        let id = uuid::Uuid::new_v4().to_string();
        let enc_title = encryption::encrypt_required(
            title,
            key.as_bytes(),
            &encryption::entry_aad(&id, "title"),
        )
        .unwrap();
        let enc_pw = encryption::encrypt_required(
            "pw",
            key.as_bytes(),
            &encryption::entry_aad(&id, "password"),
        )
        .unwrap();
        sqlx::query(
            "INSERT INTO entries (id, vault_id, title, username, encrypted_password, encrypted_notes, encrypted_totp_secret, url, category, is_favorite) \
             VALUES (?, ?, ?, NULL, ?, NULL, NULL, NULL, 'login', 0)",
        )
        .bind(&id)
        .bind(&vault_id)
        .bind(enc_title)
        .bind(enc_pw)
        .execute(&pool)
        .await
        .unwrap();
    }

    (pool, db_path)
}

/// A crashed session leaves the vault file with a `-wal` holding commits that
/// never made it into the main file. That is exactly the state a locked vault can
/// be in, and it is the only state where a plain file copy loses data.
///
/// This is simulated by copying the main file and its `-wal` while the pool is
/// still open, rather than relying on `SqlitePool::close` leaving a sidecar
/// behind: SQLite checkpoints and deletes the WAL on last close, so a clean
/// shutdown is *not* the interesting case.
#[tokio::test]
async fn locked_snapshot_carries_the_wal_so_no_recent_write_is_lost() {
    let dir = tmp_dir("locked-snapshot");
    let (pool, db_path) = seeded_vault(&dir, &["alpha", "beta"]).await;

    let crashed = dir.join("crashed");
    fs::create_dir_all(&crashed).unwrap();
    let crashed_db = crashed.join("glyph.db");
    fs::copy(&db_path, &crashed_db).unwrap();
    let wal = database::sidecar_path(&db_path, "-wal");
    assert!(
        wal.exists(),
        "the open pool should be holding committed frames in a -wal sidecar"
    );
    fs::copy(&wal, database::sidecar_path(&crashed_db, "-wal")).unwrap();
    assert!(
        database::close_pool(&pool).await,
        "the pool must release its file handles before snapshotting"
    );

    // A naive snapshot (main file only) loses the entries: they are still only in
    // the log.
    let naive = crashed.join("naive.db");
    fs::copy(&crashed_db, &naive).unwrap();
    assert_eq!(
        count_entries_best_effort(&naive).await,
        0,
        "the main file alone should hold no visible entries, which is why a plain \
         copy cannot be used on a lock screen"
    );

    let snapshot = dir.join("snapshot.db");
    database::snapshot_to_file(None, &crashed_db, &snapshot)
        .await
        .expect("locked snapshot should succeed");

    assert_eq!(
        count_entries_best_effort(&snapshot).await,
        2,
        "the snapshot must carry the WAL across so both entries survive"
    );
}

/// Rolling back has to clear the live sidecars: a leftover `-wal` from the
/// database we are replacing would be replayed against the snapshot.
#[tokio::test]
async fn restore_snapshot_set_replaces_the_main_file_and_clears_stale_sidecars() {
    let dir = tmp_dir("restore-set");
    let (pool, db_path) = seeded_vault(&dir, &["alpha"]).await;
    assert!(
        database::close_pool(&pool).await,
        "the pool must release its file handles before snapshotting"
    );

    let snapshot = dir.join("snapshot.db");
    database::snapshot_to_file(None, &db_path, &snapshot)
        .await
        .unwrap();

    // Reopen and add a second entry, then close again so the new row sits in the
    // live WAL.
    let pool = database::open_encrypted_pool(&db_path, PASSWORD, false)
        .await
        .unwrap();
    let vault_id: String = sqlx::query_scalar("SELECT id FROM vaults LIMIT 1")
        .fetch_one(&pool)
        .await
        .unwrap();
    let id = uuid::Uuid::new_v4().to_string();
    let key_salt: String = sqlx::query_scalar("SELECT key_salt FROM vaults LIMIT 1")
        .fetch_one(&pool)
        .await
        .unwrap();
    let key = encryption::derive_key(PASSWORD, &key_salt).unwrap();
    sqlx::query(
        "INSERT INTO entries (id, vault_id, title, username, encrypted_password, encrypted_notes, encrypted_totp_secret, url, category, is_favorite) \
         VALUES (?, ?, ?, NULL, ?, NULL, NULL, NULL, 'login', 0)",
    )
    .bind(&id)
    .bind(&vault_id)
    .bind(encryption::encrypt_required("gamma", &key, &encryption::entry_aad(&id, "title")).unwrap())
    .bind(
        encryption::encrypt_required("pw", &key, &encryption::entry_aad(&id, "password")).unwrap(),
    )
    .execute(&pool)
    .await
    .unwrap();
    assert!(
        database::close_pool(&pool).await,
        "the pool must release its file handles before restoring"
    );
    assert_eq!(count_entries_best_effort(&db_path).await, 2);

    database::restore_snapshot_set(&snapshot, &db_path).expect("rollback should succeed");

    assert_eq!(
        count_entries_best_effort(&db_path).await,
        1,
        "the snapshot from before the second entry must win"
    );
}

/// The guard that keeps the two entry points apart: recovery commands only run
/// while locked, session commands only while unlocked.
#[tokio::test]
async fn require_locked_is_the_inverse_of_require_authenticated() {
    let state = AppState::new();

    assert!(state.require_locked().is_ok(), "a fresh state is locked");
    assert!(
        state.require_authenticated().is_err(),
        "a fresh state must not pass the unlocked guard"
    );

    state.set_key(EncryptionKey::new([7u8; 32]));
    assert!(state.is_unlocked());
    assert!(
        state.require_locked().is_err(),
        "recovery must be refused while a pool is serving the UI"
    );
    assert!(state.require_authenticated().is_ok());

    state.clear();
    assert!(state.require_locked().is_ok());
}

/// Count entries by opening the vault the normal way; returns 0 when the file is
/// unreadable, which is the point of the "naive copy" assertion above.
async fn count_entries_best_effort(db_path: &Path) -> i64 {
    match database::open_encrypted_pool(db_path, PASSWORD, false).await {
        Ok(pool) => {
            let n = sqlx::query_scalar("SELECT count(*) FROM entries")
                .fetch_one(&pool)
                .await
                .unwrap_or(0);
            assert!(
                database::close_pool(&pool).await,
                "the pool must release its file handles before the next open"
            );
            n
        }
        Err(_) => 0,
    }
}

/// Closing a pool must not return while SQLite still has the database file
/// open. If it does, a restore that follows can replace `glyph.db` under the
/// stale connection and lose the newly installed `-wal`.
///
/// The race is timing-dependent and used to show up on Linux only, so this
/// test repeats the query-then-close sequence and, on Linux, checks the real
/// file descriptors instead of relying on `Pool::size()` alone.
#[tokio::test]
async fn close_pool_releases_every_database_handle() {
    let dir = tmp_dir("pool-close");
    for i in 0..20 {
        let db_path = dir.join(format!("plain-{i}.db"));
        let options = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(&db_path)
            .create_if_missing(true);
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .connect_with(options)
            .await
            .unwrap();
        sqlx::query("CREATE TABLE t (id INTEGER PRIMARY KEY)")
            .execute(&pool)
            .await
            .unwrap();
        let one: i64 = sqlx::query_scalar("SELECT 1")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(one, 1);

        assert!(
            database::close_pool(&pool).await,
            "pool {i} did not release its connections"
        );
        assert_eq!(pool.size(), 0, "pool {i} still counts open connections");

        #[cfg(target_os = "linux")]
        {
            let open = open_fds_for(&db_path);
            assert!(
                open.is_empty(),
                "pool {i} left database handles open: {:?}",
                open
            );
        }
    }
    let _ = fs::remove_dir_all(&dir);
}

#[cfg(target_os = "linux")]
fn open_fds_for(db_path: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(entries) = fs::read_dir("/proc/self/fd") {
        for entry in entries.flatten() {
            if let Ok(target) = fs::read_link(entry.path()) {
                if target.starts_with(db_path) {
                    out.push(target);
                }
            }
        }
    }
    out
}
