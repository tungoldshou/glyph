use chrono::Local;
use sqlx::SqlitePool;
use std::fs;
use std::path::{Path, PathBuf};
use tauri::{Manager, State};

use crate::database::{DbState, DB_FILENAME};
use crate::state::AppState;

const BACKUP_PREFIX: &str = "glyph_backup_";
const LEGACY_BACKUP_PREFIX: &str = "rustvault_backup_";
const PRE_RESTORE_PREFIX: &str = "glyph_pre_restore_";
const PRE_SQLCIPHER_PREFIX: &str = "glyph_pre_sqlcipher_";
const PRE_REKEY_PREFIX: &str = "glyph_pre_rekey_";

/// How many rotating backups to keep of each kind.
const KEEP_REGULAR_BACKUPS: usize = 5;
const KEEP_PRE_RESTORE_BACKUPS: usize = 10;

/// SQLite's on-disk page size is always a power of two >= 512, and every
/// database file is a whole number of pages. A file whose length is not a
/// multiple of 1024 cannot be a database we wrote.
const DB_SIZE_GRANULARITY: u64 = 1024;

/// Header of an *unencrypted* SQLite file. A SQLCipher database has ciphertext
/// here, so seeing this magic means the file is a plaintext vault — which we
/// must never swap in as the live (encrypted) database.
const PLAINTEXT_SQLITE_MAGIC: &[u8; 16] = b"SQLite format 3\x00";

// ---------------------------------------------------------------------------
// Permissions
// ---------------------------------------------------------------------------

/// Restrict a file to owner read/write only. Backups are full copies of the
/// encrypted vault, and pre-migration snapshots can even be plaintext, so a
/// default-umask 0644 file would leak the whole vault to other local users.
#[cfg(unix)]
pub(crate) fn restrict_file_perms(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mut perms = fs::metadata(path)?.permissions();
    perms.set_mode(0o600);
    fs::set_permissions(path, perms)
}

#[cfg(not(unix))]
pub(crate) fn restrict_file_perms(_path: &Path) -> std::io::Result<()> {
    Ok(())
}

/// Restrict a directory to owner-only access.
#[cfg(unix)]
pub(crate) fn restrict_dir_perms(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mut perms = fs::metadata(path)?.permissions();
    perms.set_mode(0o700);
    fs::set_permissions(path, perms)
}

#[cfg(not(unix))]
pub(crate) fn restrict_dir_perms(_path: &Path) -> std::io::Result<()> {
    Ok(())
}

/// Re-apply 0600 to every file already sitting in the backups directory.
///
/// Files written by older builds were created with the process umask (0644),
/// so a one-time sweep is needed to close the window on vaults that were backed
/// up before this fix landed. Cheap enough to run on every directory access.
fn tighten_existing_backups(dir: &Path) {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) => {
            eprintln!(
                "[glyph::fs] failed to read backups dir {}: {}",
                dir.display(),
                e
            );
            return;
        }
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() {
            if let Err(e) = restrict_file_perms(&path) {
                eprintln!(
                    "[glyph::fs] failed to restrict permissions on {}: {}",
                    path.display(),
                    e
                );
            }
        }
    }
}

/// Tighten an existing backups directory without creating it.
///
/// The 0600 sweep inside [`get_backups_dir`] only runs when a backup command is
/// invoked, so a vault upgraded from an older build kept its 0644
/// `glyph_pre_sqlcipher_*.db` (a *plaintext* SQLite copy) world-readable until
/// the user happened to open the backup list. `ensure_data_dir` calls this at
/// startup to close that window immediately.
///
/// Deliberately infallible and side-effect-free when the directory is absent:
/// a missing `backups/` is the normal state for a fresh install, and the startup
/// path must never fail because of a permission fix-up.
pub fn tighten_backups_dir(dir: &Path) {
    if !dir.is_dir() {
        return;
    }
    if let Err(e) = restrict_dir_perms(dir) {
        eprintln!(
            "[glyph::fs] failed to restrict backups dir {}: {}",
            dir.display(),
            e
        );
    }
    tighten_existing_backups(dir);
}

pub fn get_backups_dir(app_handle: &tauri::AppHandle) -> Result<PathBuf, String> {
    let app_dir = app_handle
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?;
    let backups_dir = app_dir.join("backups");
    if !backups_dir.exists() {
        fs::create_dir_all(&backups_dir).map_err(|e| format!("create backups dir: {}", e))?;
    }
    restrict_dir_perms(&backups_dir).map_err(|e| format!("restrict backups dir: {}", e))?;
    tighten_existing_backups(&backups_dir);
    Ok(backups_dir)
}

pub fn get_db_path(app_handle: &tauri::AppHandle) -> Result<PathBuf, String> {
    let app_dir = app_handle
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?;
    Ok(app_dir.join(DB_FILENAME))
}

// ---------------------------------------------------------------------------
// Filename classification
// ---------------------------------------------------------------------------

/// Classify a backup filename. Returns `None` for anything we did not write.
fn backup_kind(filename: &str) -> Option<&'static str> {
    if !filename.ends_with(".db") {
        return None;
    }
    if filename.starts_with(BACKUP_PREFIX) || filename.starts_with(LEGACY_BACKUP_PREFIX) {
        Some("regular")
    } else if filename.starts_with(PRE_RESTORE_PREFIX) {
        Some("pre_restore")
    } else if filename.starts_with(PRE_SQLCIPHER_PREFIX) {
        Some("pre_sqlcipher")
    } else if filename.starts_with(PRE_REKEY_PREFIX) {
        Some("pre_rekey")
    } else {
        None
    }
}

fn is_regular_backup(filename: &str) -> bool {
    backup_kind(filename) == Some("regular")
}

fn is_pre_restore_backup(filename: &str) -> bool {
    backup_kind(filename) == Some("pre_restore")
}

/// Every backup-shaped file we are willing to list, restore, or delete.
fn is_recognized_backup(filename: &str) -> bool {
    backup_kind(filename).is_some()
}

fn validate_backup_filename(filename: &str) -> Result<(), String> {
    if filename.is_empty()
        || filename.contains('/')
        || filename.contains('\\')
        || filename.contains("..")
        || filename.contains('\0')
    {
        return Err("Invalid backup filename".into());
    }
    if !is_recognized_backup(filename) {
        return Err("Invalid backup filename".into());
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Snapshots
// ---------------------------------------------------------------------------

async fn checkpoint_wal(pool: &SqlitePool) {
    let _ = sqlx::query("PRAGMA wal_checkpoint(TRUNCATE);")
        .execute(pool)
        .await;
}

/// Create a new rotating backup and return its full path.
///
/// This is the internal entry point used both by the `create_backup` command
/// and by the master-password change flow (which needs the path of the snapshot
/// it can roll back to).
pub async fn create_backup_inner(
    app_handle: &tauri::AppHandle,
    db: &DbState,
) -> Result<PathBuf, String> {
    let db_path = get_db_path(app_handle)?;
    if !db_path.exists() {
        return Err("Database file not found".into());
    }

    // Fold the WAL back into the main file first: a plain file copy would
    // otherwise miss everything still sitting in `glyph.db-wal`.
    let pool = db.get().ok();
    if let Some(pool) = pool.as_ref() {
        checkpoint_wal(pool).await;
    }

    let backups_dir = get_backups_dir(app_handle)?;
    let stamp = Local::now().format("%Y-%m-%d_%H-%M-%S");
    let backup_path = backups_dir.join(format!("{}{}.db", BACKUP_PREFIX, stamp));

    crate::database::snapshot_to_file(pool.as_ref(), &db_path, &backup_path).await?;
    cleanup_old_backups(&backups_dir, KEEP_REGULAR_BACKUPS);
    Ok(backup_path)
}

/// Internal: create a `glyph_pre_rekey_<ts>.db` snapshot and return its path.
///
/// The rekey flow needs a snapshot that the normal 5-file rotation will never
/// evict, because it is the only way back if a rekey goes wrong halfway.
pub async fn create_pre_rekey_snapshot(
    app_handle: &tauri::AppHandle,
    db: &DbState,
) -> Result<PathBuf, String> {
    let db_path = get_db_path(app_handle)?;
    if !db_path.exists() {
        return Err("Database file not found".into());
    }
    let pool = db.get().ok();
    if let Some(pool) = pool.as_ref() {
        checkpoint_wal(pool).await;
    }

    let backups_dir = get_backups_dir(app_handle)?;
    let stamp = Local::now().format("%Y-%m-%d_%H-%M-%S");
    let snapshot_path = backups_dir.join(format!("{}{}.db", PRE_REKEY_PREFIX, stamp));
    crate::database::snapshot_to_file(pool.as_ref(), &db_path, &snapshot_path).await?;
    Ok(snapshot_path)
}

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn create_backup(
    app_handle: tauri::AppHandle,
    db: State<'_, DbState>,
    state: State<'_, AppState>,
) -> Result<String, String> {
    state.require_authenticated()?;
    let backup_path = create_backup_inner(&app_handle, db.inner()).await?;
    let filename = backup_path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .ok_or_else(|| "Invalid backup path".to_string())?;
    Ok(filename)
}

#[tauri::command]
pub async fn list_backups(
    app_handle: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<Vec<BackupInfo>, String> {
    state.require_authenticated()?;
    list_backup_files(&app_handle)
}

/// The same listing, available while the vault is **locked**, so the login
/// screen can offer recovery. Kept separate from [`list_backups`] rather than
/// loosening that one: an unlocked session should never be able to reach the
/// locked-only path, and vice versa.
#[tauri::command]
pub async fn list_backups_for_recovery(
    app_handle: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<Vec<BackupInfo>, String> {
    state.require_locked()?;
    list_backup_files(&app_handle)
}

fn list_backup_files(app_handle: &tauri::AppHandle) -> Result<Vec<BackupInfo>, String> {
    let backups_dir = get_backups_dir(app_handle)?;
    Ok(collect_backup_infos(&backups_dir))
}

/// Read `dir` and return one entry per recognised backup file.
///
/// Public so the ordering rule can be exercised against a directory of real
/// files: the command wrapper needs a `tauri::AppHandle`, which an integration
/// test cannot build, and hand-copying the loop into a test would let the
/// shipped ordering drift away from the asserted one.
pub fn collect_backup_infos(dir: &Path) -> Vec<BackupInfo> {
    // The mtime rides along with the entry, so the ordering below does not have
    // to go back and stat every file a second time.
    let mut backups: Vec<(Option<std::time::SystemTime>, BackupInfo)> = Vec::new();
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) => {
            eprintln!(
                "[glyph::fs] failed to read backups dir {}: {}",
                dir.display(),
                e
            );
            return Vec::new();
        }
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let filename = match path.file_name().and_then(|n| n.to_str()) {
            Some(name) => name.to_string(),
            None => continue,
        };
        let kind = match backup_kind(&filename) {
            Some(kind) => kind,
            None => continue,
        };
        let metadata = match fs::metadata(&path) {
            Ok(metadata) => metadata,
            Err(_) => continue,
        };
        let modified_time = metadata.modified().ok();
        let modified = modified_time
            .map(|t| {
                let dt: chrono::DateTime<Local> = t.into();
                dt.format("%Y-%m-%d %H:%M:%S").to_string()
            })
            .unwrap_or_default();
        backups.push((
            modified_time,
            BackupInfo {
                filename,
                size: metadata.len(),
                modified,
                kind: kind.to_string(),
                // A cheap 16-byte read per file; it lets the UI grey out a backup
                // that the restore path would refuse anyway (the plaintext
                // pre-migration snapshot) instead of offering an action that can
                // only fail.
                restorable: validate_restored_file(&path).is_ok(),
            },
        ));
    }

    // Newest first, by the same clock the rotation uses (`cleanup_old` sorts by
    // mtime). Ordering on the filename looked equivalent because the names embed
    // a timestamp, but the two disagree as soon as a file is copied, restored or
    // touched: the name then says when the backup was *taken*, while mtime says
    // when it landed here — which is what the user is actually looking at.
    // The filename tiebreak keeps the order stable for equal mtimes instead of
    // inheriting whatever `read_dir` happened to return.
    backups.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.filename.cmp(&a.1.filename)));
    backups.into_iter().map(|(_, info)| info).collect()
}

/// Reject a file that clearly is not a database we wrote.
///
/// These are *sanity* checks for the realistic mistake — the user picked the
/// wrong file, or a backup got truncated — not cryptographic proof. Proving a
/// SQLCipher file is openable needs the passphrase, which this function does not
/// have; the `pre_restore` snapshot taken before the swap is the safety net for
/// anything that slips through.
///
/// Public so the restore drill can assert the header check directly against
/// real files instead of trusting that the command wired it up.
pub fn validate_restored_file(path: &Path) -> Result<(), String> {
    let metadata = fs::metadata(path).map_err(|e| format!("read restored file: {}", e))?;
    if metadata.len() == 0 {
        return Err("Backup file is empty".into());
    }
    if metadata.len() % DB_SIZE_GRANULARITY != 0 {
        return Err("Backup file is not a valid database".into());
    }
    // Read only the first block: a vault can be hundreds of megabytes, and
    // `fs::read` would pull the whole file into RAM just to inspect 16 bytes.
    let mut head = [0u8; 512];
    let read = {
        use std::io::Read;
        let mut file = fs::File::open(path).map_err(|e| format!("read restored file: {}", e))?;
        file.read(&mut head)
            .map_err(|e| format!("read restored file: {}", e))?
    };
    if read < PLAINTEXT_SQLITE_MAGIC.len() {
        return Err("Backup file is not a valid database".into());
    }
    // An encrypted SQLCipher file has a random-looking header, so seeing the
    // plaintext SQLite magic here means the backup was never encrypted.
    if &head[..PLAINTEXT_SQLITE_MAGIC.len()] == PLAINTEXT_SQLITE_MAGIC {
        return Err("Backup file is not encrypted".into());
    }
    // Ciphertext is high-entropy: a run of identical bytes in the first block
    // means this is padding (zero-filled, or a test pattern), not an encrypted
    // page. Catches the "restored a preallocated/sparse file" mistake, which
    // would otherwise lock the user out of their vault.
    if head[..read].iter().all(|&b| b == head[0]) {
        return Err("Backup file is not a valid database".into());
    }
    Ok(())
}

/// Copy `source_path` next to `db_path` and validate the copy.
///
/// Staging first is what makes a rejected restore harmless: the live database is
/// still untouched when the header check runs, so picking the wrong file in the
/// dialog cannot cost the user anything. Returns the staged path, which the
/// caller must either install with `rename` or delete.
///
/// The source's `-wal` is staged alongside it when present. A snapshot taken
/// while the vault was locked could not be checkpointed, so its most recent
/// commits live in that WAL; installing the main file alone would put back a
/// vault that is silently missing its newest entries, and report success.
fn stage_verified_backup(db_path: &Path, source_path: &Path) -> Result<PathBuf, String> {
    let staged = db_path.with_extension("db.restore.tmp");
    let staged_wal = crate::database::sidecar_path(&staged, "-wal");
    let _ = fs::remove_file(&staged);
    let _ = fs::remove_file(&staged_wal);

    let result = fs::copy(source_path, &staged)
        .map_err(|e| format!("copy backup into place: {}", e))
        .and_then(|_| {
            restrict_file_perms(&staged)
                .map_err(|e| format!("restrict restored db permissions: {}", e))
        })
        .and_then(|()| validate_restored_file(&staged))
        .and_then(|()| {
            let source_wal = crate::database::sidecar_path(source_path, "-wal");
            if !source_wal.exists() {
                return Ok(());
            }
            fs::copy(&source_wal, &staged_wal)
                .map_err(|e| format!("copy backup wal into place: {}", e))?;
            restrict_file_perms(&staged_wal)
                .map_err(|e| format!("restrict restored wal permissions: {}", e))
        });

    match result {
        Ok(()) => Ok(staged),
        Err(e) => {
            let _ = fs::remove_file(&staged);
            let _ = fs::remove_file(&staged_wal);
            Err(e)
        }
    }
}

/// Move the staged snapshot into place: the main file, then its WAL if it had
/// one.
///
/// Both renames share one failure channel on purpose. A main file that lands
/// without the WAL it belongs to is a vault missing its newest commits, which is
/// exactly the state this whole path exists to avoid — so that case has to reach
/// the caller's rollback, not be swallowed as a partial success.
fn install_staged(db_path: &Path, staged: &Path) -> std::io::Result<()> {
    fs::rename(staged, db_path)?;
    let staged_wal = crate::database::sidecar_path(staged, "-wal");
    if staged_wal.exists() {
        fs::rename(&staged_wal, crate::database::sidecar_path(db_path, "-wal"))?;
    }
    Ok(())
}

/// Delete a backup together with the sidecars that belong to it.
///
/// A snapshot taken while the vault was locked is a *pair* (main + `-wal`), so
/// deleting only the main file would leave an orphan WAL behind forever and, in
/// the rotation case, quietly destroy a snapshot that was still meant to be
/// restorable as a whole.
fn remove_backup_file(path: &Path) {
    if let Err(e) = fs::remove_file(path) {
        eprintln!(
            "[glyph::fs] failed to remove old backup {}: {}",
            path.display(),
            e
        );
    }
    for suffix in ["-wal", "-shm"] {
        let sidecar = crate::database::sidecar_path(path, suffix);
        if sidecar.exists() {
            if let Err(e) = fs::remove_file(&sidecar) {
                eprintln!(
                    "[glyph::fs] failed to remove backup sidecar {}: {}",
                    sidecar.display(),
                    e
                );
            }
        }
    }
}

/// Core of `restore_backup`, with every Tauri handle stripped out so the whole
/// flow can be driven against real files from an integration test.
///
/// The security-relevant behaviour lives here and not in the command wrapper:
/// the header check (`validate_restored_file`) and the forced logout
/// (`state.clear()`), which must happen on **both** the success and failure
/// paths — the pool is closed either way, so leaving a key installed would
/// advertise an unlocked vault whose pool cannot serve a single query.
pub async fn restore_vault_from_backup(
    db_path: &Path,
    backups_dir: &Path,
    backup_path: &Path,
    db: &DbState,
    state: &AppState,
) -> Result<(), String> {
    // Snapshot the current vault before we touch it. If the backup turns out to
    // be junk, this is what we put back.
    //
    // Millisecond resolution, unlike the other snapshot names: two restores can
    // land in the same second, and a shared name means the second one writes its
    // snapshot over the first — destroying the safety net for the previous bad
    // restore. Still fixed-width, so the names keep sorting chronologically.
    let stamp = Local::now().format("%Y-%m-%d_%H-%M-%S-%3f");
    let pre_restore_path = backups_dir.join(format!("{}{}.db", PRE_RESTORE_PREFIX, stamp));
    let mut pre_restore_created = false;

    if db_path.exists() {
        let pool = db.get().ok();
        if let Some(pool) = pool.as_ref() {
            checkpoint_wal(pool).await;
        }
        crate::database::snapshot_to_file(pool.as_ref(), db_path, &pre_restore_path).await?;
        pre_restore_created = true;
    }

    // Stop the pool before swapping the file out from under it. If SQLite still
    // holds an open handle, abort: replacing the file would race a stale
    // connection and can lose the restored WAL.
    if !db.close().await {
        state.clear();
        return Err("could not close the vault before restore; try again".into());
    }

    // Validate a staged copy before the live file is touched: a backup that
    // fails the header check is rejected here, having cost the user nothing. The
    // key still goes, because the pool is already closed and a surviving key
    // would advertise a vault that cannot serve a single query.
    let staged = match stage_verified_backup(db_path, backup_path) {
        Ok(staged) => staged,
        Err(reason) => {
            eprintln!(
                "[glyph::backup] restore rejected before touching the vault: {}",
                reason
            );
            state.clear();
            return Err(reason);
        }
    };

    // From here the live database is replaced, so *every* failure has to funnel
    // through the rollback below. The WAL from the *current* database must not be
    // replayed into the file we are putting down, so it is purged first — which
    // also means recent commits now live only in the `pre_restore` snapshot.
    crate::database::purge_sidecars(db_path);
    let installed = install_staged(db_path, &staged);

    if let Err(install_err) = installed {
        let _ = fs::remove_file(&staged);
        let _ = fs::remove_file(crate::database::sidecar_path(&staged, "-wal"));
        let reason = format!("put restored database in place: {}", install_err);
        eprintln!("[glyph::backup] restore failed: {}", reason);
        state.clear();
        if pre_restore_created {
            return Err(match rollback_pre_restore(db_path, &pre_restore_path) {
                Ok(()) => format!("{}，已自动回滚到修改前状态", reason),
                Err(rollback_err) => format!(
                    "{} and rollback failed ({}); snapshot kept at {}",
                    reason,
                    rollback_err,
                    pre_restore_path.display()
                ),
            });
        }
        return Err(reason);
    }

    // No purge here: whatever sidecars exist now belong to the file we just
    // installed, and on the locked path the `-wal` *is* the newest data.

    // The vault must be re-unlocked with the restored file's own password, so
    // drop the in-memory key and leave the pool closed.
    state.clear();
    Ok(())
}

#[tauri::command]
pub async fn restore_backup(
    app_handle: tauri::AppHandle,
    filename: String,
    db: State<'_, DbState>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    state.require_authenticated()?;
    run_restore(&app_handle, &filename, &db, &state).await
}

/// Restore a backup from the **login screen**, i.e. while the vault is locked.
///
/// This exists because the only restore entry point used to be inside Settings,
/// which requires a successful login — so a user whose vault no longer opens had
/// no way back in, even with a good backup sitting on disk. It is deliberately
/// the *same* code path as [`restore_backup`]: one validator, one staging step,
/// one rollback. A second implementation would be a second thing to get wrong.
///
/// Allowing this without a password is not a privilege escalation worth worrying
/// about: the backup files live in the user's own app-data directory, and anyone
/// who can click this button can also copy the files in Finder. The `pre_restore`
/// snapshot still protects the live vault if the chosen backup turns out to be
/// wrong.
#[tauri::command]
pub async fn restore_backup_for_recovery(
    app_handle: tauri::AppHandle,
    filename: String,
    db: State<'_, DbState>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    state.require_locked()?;
    run_restore(&app_handle, &filename, &db, &state).await
}

async fn run_restore(
    app_handle: &tauri::AppHandle,
    filename: &str,
    db: &DbState,
    state: &AppState,
) -> Result<(), String> {
    let (backups_dir, backup_path) = resolve_backup_path(app_handle, filename)?;
    let db_path = get_db_path(app_handle)?;
    restore_vault_from_backup(&db_path, &backups_dir, &backup_path, db, state).await
}

/// Validate a caller-supplied backup filename and resolve it to a real path
/// inside the backups directory.
///
/// `validate_backup_filename` rejects traversal syntactically; the canonicalize
/// comparison then rejects it again after symlinks are resolved, so a link
/// planted in the backups directory cannot point the restore at `/etc/passwd`.
fn resolve_backup_path(
    app_handle: &tauri::AppHandle,
    filename: &str,
) -> Result<(PathBuf, PathBuf), String> {
    validate_backup_filename(filename)?;

    let backups_dir = get_backups_dir(app_handle)?;
    let backup_path = backups_dir.join(filename);
    let canonical_backup = backup_path
        .canonicalize()
        .map_err(|_| "Backup file not found".to_string())?;
    let canonical_dir = backups_dir
        .canonicalize()
        .map_err(|e| format!("resolve backups dir: {}", e))?;
    if !canonical_backup.starts_with(&canonical_dir) {
        return Err("Invalid backup filename".into());
    }
    if !canonical_backup.exists() {
        return Err("Backup file not found".into());
    }

    Ok((backups_dir, canonical_backup))
}

/// Put the pre-restore snapshot back after a rejected restore.
///
/// The snapshot is a *set*: a restore that happened while the vault was locked
/// could not checkpoint, so its most recent commits live in the snapshot's
/// `-wal`. Copying only the main file back would silently roll those away.
fn rollback_pre_restore(db_path: &Path, pre_restore_path: &Path) -> Result<(), String> {
    if !pre_restore_path.exists() {
        return Err("pre-restore snapshot missing".into());
    }
    crate::database::restore_snapshot_set(pre_restore_path, db_path)
}

#[tauri::command]
pub async fn open_backup_dir(
    app_handle: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    state.require_authenticated()?;
    let backups_dir = get_backups_dir(&app_handle)?;

    #[cfg(target_os = "macos")]
    let cmd = "open";
    #[cfg(target_os = "windows")]
    let cmd = "explorer";
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    let cmd = "xdg-open";

    std::process::Command::new(cmd)
        .arg(&backups_dir)
        .spawn()
        .map_err(|e| format!("failed to open backup dir: {}", e))?;
    Ok(())
}

#[tauri::command]
pub async fn delete_backup(
    app_handle: tauri::AppHandle,
    filename: String,
    state: State<'_, AppState>,
) -> Result<(), String> {
    state.require_authenticated()?;
    validate_backup_filename(&filename)?;

    let backups_dir = get_backups_dir(&app_handle)?;
    let backup_path = backups_dir.join(&filename);
    let canonical_backup = backup_path
        .canonicalize()
        .map_err(|_| "Backup file not found".to_string())?;
    let canonical_dir = backups_dir
        .canonicalize()
        .map_err(|e| format!("resolve backups dir: {}", e))?;
    if !canonical_backup.starts_with(&canonical_dir) {
        return Err("Invalid backup filename".into());
    }
    if !canonical_backup.exists() {
        return Err("Backup file not found".into());
    }

    remove_backup_file(&canonical_backup);
    if canonical_backup.exists() {
        return Err("delete backup: file is still present".into());
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Rotation
// ---------------------------------------------------------------------------

fn cleanup_old<F: Fn(&str) -> bool>(
    backups_dir: &Path,
    keep_count: usize,
    predicate: F,
) -> Result<(), String> {
    let entries = fs::read_dir(backups_dir).map_err(|e| format!("read backups dir: {}", e))?;

    let mut files: Vec<(PathBuf, std::time::SystemTime)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let name = match path.file_name().and_then(|n| n.to_str()) {
            Some(name) => name,
            None => continue,
        };
        if !predicate(name) {
            continue;
        }
        let modified = entry
            .metadata()
            .ok()
            .and_then(|m| m.modified().ok())
            .unwrap_or(std::time::UNIX_EPOCH);
        files.push((path, modified));
    }

    // Newest first; everything past `keep_count` gets removed.
    files.sort_by_key(|b| std::cmp::Reverse(b.1));

    for (old_backup, _) in files.iter().skip(keep_count) {
        remove_backup_file(old_backup);
    }
    Ok(())
}

fn cleanup_old_backups(backups_dir: &Path, keep_count: usize) {
    if let Err(e) = cleanup_old(backups_dir, keep_count, is_regular_backup) {
        eprintln!("[glyph::backup] regular backup rotation failed: {}", e);
    }
    if let Err(e) = cleanup_old(backups_dir, KEEP_PRE_RESTORE_BACKUPS, is_pre_restore_backup) {
        eprintln!("[glyph::backup] pre-restore rotation failed: {}", e);
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct BackupInfo {
    pub filename: String,
    pub size: u64,
    pub modified: String,
    /// `regular` | `pre_restore` | `pre_sqlcipher` | `pre_rekey`
    pub kind: String,
    /// Whether [`restore_vault_from_backup`] would accept this file.
    ///
    /// False for the plaintext pre-SQLCipher snapshot, which the header check
    /// rejects on purpose: swapping a plaintext vault in as the live database
    /// would silently downgrade the whole vault. The UI uses this to disable the
    /// button instead of letting the user hit an error they cannot act on.
    pub restorable: bool,
}
