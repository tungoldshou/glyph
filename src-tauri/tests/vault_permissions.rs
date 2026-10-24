//! The live vault file must not be world-readable.
//!
//! `backups/` has been narrowed to 0700/0600 for a while, but the vault itself
//! was left at whatever the process umask produced (0644 on this machine). The
//! contents are SQLCipher-encrypted, so this was never a plaintext leak — it is
//! about not advertising where the vault is, and about not being the one file in
//! the directory that behaves differently from its neighbours.

use std::fs;
use std::path::{Path, PathBuf};

use glyph_lib::database;

#[cfg(unix)]
mod perms {
    use std::fs;
    use std::path::Path;

    pub fn mode(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    pub fn set_mode(path: &Path, mode: u32) {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }
}

#[cfg(not(unix))]
mod perms {
    use std::path::Path;

    pub fn mode(_path: &Path) -> u32 {
        0o600
    }

    pub fn set_mode(_path: &Path, _mode: u32) {}
}

fn tmp_dir(tag: &str) -> PathBuf {
    let mut p = std::env::temp_dir();
    p.push(format!("glyph-vault-perms-{}-{}", tag, std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

async fn create_vault(dir: &Path, passphrase: &str) -> PathBuf {
    let db_path = dir.join("glyph.db");
    let pool = database::open_encrypted_pool(&db_path, passphrase, true)
        .await
        .expect("create vault");
    pool.close().await;
    db_path
}

/// A vault opened for the first time must come out owner-only, not 0644.
#[tokio::test]
async fn a_newly_created_vault_is_owner_only() {
    let dir = tmp_dir("new");
    let db_path = create_vault(&dir, "correct horse battery").await;

    assert!(db_path.exists(), "the pool should have created the file");
    assert_eq!(
        perms::mode(&db_path),
        0o600,
        "a freshly created vault must not be world-readable"
    );
}

/// A vault written by an older build is 0644 on disk. The startup sweep has to
/// fix that without a login, because a user who never logs in again would
/// otherwise keep the wide mode forever.
#[tokio::test]
async fn the_startup_sweep_tightens_a_legacy_world_readable_vault() {
    let dir = tmp_dir("legacy");
    let db_path = create_vault(&dir, "correct horse battery").await;

    // Recreate the state an older build left behind.
    perms::set_mode(&db_path, 0o644);
    assert_eq!(
        perms::mode(&db_path),
        0o644,
        "precondition: start from 0644"
    );

    database::tighten_vault_file_perms(&db_path);

    assert_eq!(
        perms::mode(&db_path),
        0o600,
        "the sweep must narrow an existing 0644 vault"
    );
}

/// Sidecars belong to the same vault data and get narrowed with it.
#[tokio::test]
async fn wal_sidecars_are_tightened_too() {
    let dir = tmp_dir("sidecar");
    let db_path = create_vault(&dir, "correct horse battery").await;
    let wal = database::sidecar_path(&db_path, "-wal");

    // WAL mode is on, but SQLite removes the file when the last connection
    // closes. Write one by hand: what is under test is the sweep, not SQLite.
    fs::write(&wal, b"stand-in for a wal frame").unwrap();
    perms::set_mode(&wal, 0o644);

    database::tighten_vault_file_perms(&db_path);

    assert_eq!(
        perms::mode(&wal),
        0o600,
        "a readable -wal would leak the same data"
    );
}

/// The sweep runs on every startup, so it must be safe against a path that does
/// not exist, and it must not create anything.
#[test]
fn the_sweep_is_a_no_op_for_a_missing_vault() {
    let dir = tmp_dir("missing");
    let db_path = dir.join("does-not-exist.db");

    database::tighten_vault_file_perms(&db_path);

    assert!(!db_path.exists(), "the sweep must not create the vault");
    assert!(
        fs::read_dir(&dir).unwrap().next().is_none(),
        "the sweep must not leave anything behind"
    );
}

/// The directory around the vault must be owner-only too.
///
/// The vault is 0600 and `backups/` is 0700, but the app data directory itself
/// is created with the process umask (0755 here). Nothing was readable through
/// it — the files inside are all owner-only — but it did advertise that a vault
/// lives there and when it was last touched.
#[tokio::test]
async fn a_newly_created_vault_directory_is_owner_only() {
    let dir = tmp_dir("newdir");
    let db_path = create_vault(&dir, "correct horse battery").await;

    assert_eq!(
        perms::mode(&dir),
        0o700,
        "the directory holding the vault must not be listable by other users"
    );
    assert!(db_path.exists());
}

/// A directory left at 0755 by an older build has to be narrowed by the startup
/// sweep, not only when a vault is created.
#[tokio::test]
async fn the_startup_sweep_tightens_a_legacy_world_readable_directory() {
    let dir = tmp_dir("legacydir");
    let db_path = create_vault(&dir, "correct horse battery").await;

    perms::set_mode(&dir, 0o755);
    assert_eq!(perms::mode(&dir), 0o755, "precondition: start from 0755");

    database::tighten_vault_dir_perms(&db_path);

    assert_eq!(
        perms::mode(&dir),
        0o700,
        "the sweep must narrow an existing 0755 vault directory"
    );
}

/// Infallible and non-creating, exactly like the file sweep: this runs on every
/// startup, including ones where the vault has not been created yet.
#[test]
fn the_directory_sweep_is_a_no_op_for_a_missing_path() {
    let dir = tmp_dir("missingdir");
    let mode_before = perms::mode(&dir);
    let db_path = dir.join("nested").join("does-not-exist.db");

    database::tighten_vault_dir_perms(&db_path);

    assert!(
        !db_path.parent().unwrap().exists(),
        "the sweep must not create the directory"
    );
    assert_eq!(
        perms::mode(&dir),
        mode_before,
        "the sweep must leave untouched every directory it did not create"
    );
}
