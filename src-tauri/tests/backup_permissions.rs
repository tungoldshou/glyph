//! Regression tests for the startup permission sweep over the backups directory.
//!
//! Backups written by older builds were created with the process umask, i.e.
//! mode 0644, which makes them readable by every local user. That matters most
//! for `glyph_pre_sqlcipher_*.db`: those snapshots are taken *before* the vault
//! is encrypted, so they are plaintext SQLite copies of every credential in the
//! vault.
//!
//! The 0600 sweep used to live only in `get_backups_dir`, which is reached
//! exclusively from backup commands. A user who upgraded and then simply logged
//! in kept the world-readable plaintext snapshot until they happened to open the
//! backup list — and a user with automatic backups disabled could stay exposed
//! indefinitely. `ensure_data_dir` now performs the sweep unconditionally at
//! startup, and these tests pin that behaviour down.

use std::fs;
use std::path::{Path, PathBuf};

use glyph_lib::backup::tighten_backups_dir;

fn tmp_dir(tag: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let id = SEQ.fetch_add(1, Ordering::SeqCst);
    let mut p = std::env::temp_dir();
    p.push(format!("glyph-perms-{}-{}-{}", tag, std::process::id(), id));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    let mut perms = fs::metadata(path).unwrap().permissions();
    perms.set_mode(mode);
    fs::set_permissions(path, perms).unwrap();
}

#[cfg(unix)]
fn mode_of(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

/// The exact shape of the reported bug: an upgraded vault whose `backups/`
/// directory and plaintext pre-SQLCipher snapshot are still 0644.
#[cfg(unix)]
#[test]
fn startup_sweep_tightens_legacy_world_readable_backups() {
    let root = tmp_dir("legacy");
    let backups = root.join("backups");
    fs::create_dir_all(&backups).unwrap();
    set_mode(&backups, 0o755);

    let plaintext_snapshot = backups.join("glyph_pre_sqlcipher_2026-05-16_16-39-56.db");
    fs::write(&plaintext_snapshot, b"SQLite format 3\0 not really a vault").unwrap();
    set_mode(&plaintext_snapshot, 0o644);

    let regular = backups.join("glyph_backup_2026-10-23_03-53-56.db");
    fs::write(&regular, b"encrypted bytes").unwrap();
    set_mode(&regular, 0o644);

    assert_eq!(mode_of(&plaintext_snapshot), 0o644, "precondition");
    assert_eq!(mode_of(&backups), 0o755, "precondition");

    tighten_backups_dir(&backups);

    assert_eq!(
        mode_of(&plaintext_snapshot),
        0o600,
        "plaintext pre-SQLCipher snapshot must be owner-only after startup"
    );
    assert_eq!(mode_of(&regular), 0o600, "regular backups tightened too");
    assert_eq!(mode_of(&backups), 0o700, "backups dir must be owner-only");

    let _ = fs::remove_dir_all(&root);
}

/// The sweep runs at startup, before any backup command, so it must not depend
/// on the directory already existing — and it must not create it either. A
/// fresh install has no `backups/`, and inventing one would be a surprising
/// side effect of a permission fix-up.
#[test]
fn sweep_does_not_create_a_missing_backups_directory() {
    let root = tmp_dir("missing");
    let backups = root.join("backups");
    assert!(!backups.exists(), "precondition");

    tighten_backups_dir(&backups);

    assert!(
        !backups.exists(),
        "tightening must not create the backups directory"
    );

    let _ = fs::remove_dir_all(&root);
}

/// `ensure_data_dir` must never fail because of the permission fix-up: a
/// failure there would take the whole startup path down. Point the sweep at
/// something that cannot be a directory and confirm it stays quiet.
#[test]
fn sweep_is_infallible_when_the_path_is_not_a_directory() {
    let root = tmp_dir("notadir");
    let not_a_dir = root.join("backups");
    fs::write(&not_a_dir, b"i am a file, not a directory").unwrap();

    // Would panic if the sweep propagated errors or unwrapped.
    tighten_backups_dir(&not_a_dir);

    assert!(not_a_dir.is_file(), "file must be left untouched");
    let contents = fs::read(&not_a_dir).unwrap();
    assert_eq!(contents, b"i am a file, not a directory");

    let _ = fs::remove_dir_all(&root);
}

/// Files that are already tight must stay tight, and subdirectories must not be
/// treated as files (the sweep only rewrites regular files).
#[cfg(unix)]
#[test]
fn sweep_is_idempotent_and_ignores_subdirectories() {
    let root = tmp_dir("idem");
    let backups = root.join("backups");
    fs::create_dir_all(&backups).unwrap();
    set_mode(&backups, 0o700);

    let file = backups.join("glyph_backup_2026-10-24_10-00-00.db");
    fs::write(&file, b"encrypted").unwrap();
    set_mode(&file, 0o600);

    let nested = backups.join("nested");
    fs::create_dir_all(&nested).unwrap();

    tighten_backups_dir(&backups);
    tighten_backups_dir(&backups);

    assert_eq!(mode_of(&file), 0o600);
    assert_eq!(mode_of(&backups), 0o700);
    assert!(nested.is_dir(), "subdirectory must survive the sweep");

    let _ = fs::remove_dir_all(&root);
}
