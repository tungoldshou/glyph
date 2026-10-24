//! The backup list must be ordered by the same clock the rotation uses.
//!
//! `cleanup_old` keeps the newest five by *mtime*, but the list handed to the UI
//! was sorted by *filename*. That looked equivalent because every name embeds a
//! timestamp — until a file is copied, restored or touched, at which point the
//! name describes when the backup was taken and the mtime describes when it
//! landed in this directory. The two orders then disagree, and the user sees a
//! list that does not match the rotation it explains.

use std::fs;
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::Duration;

use glyph_lib::backup;

fn tmp_dir(tag: &str) -> PathBuf {
    let mut p = std::env::temp_dir();
    p.push(format!("glyph-backup-list-{}-{}", tag, std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

fn touch(dir: &Path, name: &str, body: &[u8]) {
    fs::write(dir.join(name), body).unwrap();
}

/// Newest-first by mtime, not by the timestamp baked into the name.
#[test]
fn backups_are_listed_newest_first_by_mtime() {
    let dir = tmp_dir("mtime");

    // The file whose *name* sorts higher, written first so its mtime is older.
    touch(&dir, "glyph_backup_2026-12-31_23-59-59.db", b"stale");
    // Filesystems with one-second mtime granularity would otherwise make these
    // two indistinguishable.
    sleep(Duration::from_millis(1100));
    // The file whose *name* sorts lower, but which is the newer arrival.
    touch(&dir, "glyph_backup_2026-01-01_00-00-00.db", b"fresh");

    let infos = backup::collect_backup_infos(&dir);

    let names: Vec<&str> = infos.iter().map(|i| i.filename.as_str()).collect();
    assert_eq!(
        names,
        vec![
            "glyph_backup_2026-01-01_00-00-00.db",
            "glyph_backup_2026-12-31_23-59-59.db",
        ],
        "listing must follow mtime, like `cleanup_old` does"
    );
}

/// Files that are not recognised backups are skipped, and sidecars that belong
/// to a backup must not show up as backups of their own.
#[test]
fn only_recognised_backup_files_are_listed() {
    let dir = tmp_dir("filter");
    touch(&dir, "glyph_backup_2026-01-01_00-00-00.db", b"ok");
    touch(&dir, "glyph_pre_restore_2026-01-01_00-00-00-000.db", b"ok");
    touch(&dir, "glyph_backup_2026-01-01_00-00-00.db-wal", b"wal");
    touch(&dir, "unrelated.txt", b"nope");
    fs::create_dir_all(dir.join("glyph_backup_2026-02-02_00-00-00.db")).unwrap();

    let mut names: Vec<String> = backup::collect_backup_infos(&dir)
        .into_iter()
        .map(|i| i.filename)
        .collect();
    names.sort();

    assert_eq!(
        names,
        vec![
            "glyph_backup_2026-01-01_00-00-00.db",
            "glyph_pre_restore_2026-01-01_00-00-00-000.db",
        ],
        "unknown names, `-wal` sidecars and directories must be skipped"
    );
}
