use std::fs;
use std::path::PathBuf;
use tauri::Manager;
use chrono::Local;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use sqlx::Executor;

use crate::database::DB_FILENAME;

const BACKUP_PREFIX: &str = "glyph_backup_";
const LEGACY_BACKUP_PREFIX: &str = "rustvault_backup_";
const PRE_RESTORE_PREFIX: &str = "glyph_pre_restore_";

pub fn get_backups_dir(app_handle: &tauri::AppHandle) -> Result<PathBuf, String> {
    let app_data_dir = app_handle
        .path()
        .app_data_dir()
        .map_err(crate::errors::redact_io)?;

    let backups_dir = app_data_dir.join("backups");
    if !backups_dir.exists() {
        fs::create_dir_all(&backups_dir).map_err(crate::errors::redact_io)?;
        restrict_dir_perms(&backups_dir);
    } else {
        // Tighten perms even on existing directories (e.g. legacy installs that
        // inherited the default umask).
        restrict_dir_perms(&backups_dir);
    }
    Ok(backups_dir)
}

#[cfg(unix)]
fn restrict_dir_perms(path: &PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o700));
}

#[cfg(unix)]
fn restrict_file_perms(path: &PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
}

#[cfg(not(unix))]
fn restrict_dir_perms(_path: &PathBuf) {}

#[cfg(not(unix))]
fn restrict_file_perms(_path: &PathBuf) {}

pub fn get_db_path(app_handle: &tauri::AppHandle) -> Result<PathBuf, String> {
    let app_data_dir = app_handle
        .path()
        .app_data_dir()
        .map_err(crate::errors::redact_io)?;
    Ok(app_data_dir.join(DB_FILENAME))
}

fn is_recognized_backup(filename: &str) -> bool {
    (filename.starts_with(BACKUP_PREFIX) || filename.starts_with(LEGACY_BACKUP_PREFIX))
        && filename.ends_with(".db")
}

fn is_pre_restore_backup(filename: &str) -> bool {
    filename.starts_with(PRE_RESTORE_PREFIX) && filename.ends_with(".db")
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

/// Flush WAL into the main DB file so a plain `fs::copy` captures a consistent snapshot.
/// Opens a brief side connection — failures here are non-fatal because WAL replay on
/// the restored copy still produces a usable database; we just log and continue.
async fn checkpoint_wal(db_path: &PathBuf) -> Result<(), String> {
    let opts = SqliteConnectOptions::new()
        .filename(db_path)
        .create_if_missing(false);
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(opts)
        .await
        .map_err(crate::errors::redact_io)?;
    pool.execute("PRAGMA wal_checkpoint(TRUNCATE);")
        .await
        .map_err(crate::errors::redact_io)?;
    pool.close().await;
    Ok(())
}

#[tauri::command]
pub async fn create_backup(app_handle: tauri::AppHandle) -> Result<String, String> {
    let db_path = get_db_path(&app_handle)?;
    if !db_path.exists() {
        return Err("Database file not found".into());
    }

    // Best-effort: flush WAL into the main file so the copy is consistent.
    let _ = checkpoint_wal(&db_path).await;

    let backups_dir = get_backups_dir(&app_handle)?;
    let timestamp = Local::now().format("%Y-%m-%d_%H-%M-%S").to_string();
    let backup_filename = format!("{}{}.db", BACKUP_PREFIX, timestamp);
    let backup_path = backups_dir.join(&backup_filename);

    fs::copy(&db_path, &backup_path).map_err(crate::errors::redact_io)?;
    restrict_file_perms(&backup_path);

    cleanup_old_backups(&backups_dir, 5)?;
    Ok(backup_filename)
}

#[tauri::command]
pub async fn list_backups(app_handle: tauri::AppHandle) -> Result<Vec<BackupInfo>, String> {
    let backups_dir = get_backups_dir(&app_handle)?;
    let mut backups: Vec<BackupInfo> = Vec::new();

    if let Ok(entries) = fs::read_dir(&backups_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if let Some(filename) = path.file_name().and_then(|n| n.to_str()) {
                if is_recognized_backup(filename) {
                    let metadata = fs::metadata(&path).ok();
                    let size = metadata.as_ref().map(|m| m.len()).unwrap_or(0);
                    let modified = metadata
                        .and_then(|m| m.modified().ok())
                        .map(|t| {
                            let datetime: chrono::DateTime<Local> = t.into();
                            datetime.format("%Y-%m-%d %H:%M:%S").to_string()
                        })
                        .unwrap_or_default();

                    backups.push(BackupInfo {
                        filename: filename.to_string(),
                        size,
                        modified,
                    });
                }
            }
        }
    }

    backups.sort_by(|a, b| b.filename.cmp(&a.filename));
    Ok(backups)
}

#[tauri::command]
pub async fn restore_backup(app_handle: tauri::AppHandle, filename: String) -> Result<(), String> {
    validate_backup_filename(&filename)?;

    let backups_dir = get_backups_dir(&app_handle)?;
    let backup_path = backups_dir.join(&filename);

    let canonical_backup = backup_path.canonicalize().map_err(crate::errors::redact_io)?;
    let canonical_dir = backups_dir.canonicalize().map_err(crate::errors::redact_io)?;
    if !canonical_backup.starts_with(&canonical_dir) {
        return Err("Invalid backup filename".into());
    }

    if !backup_path.exists() {
        return Err("Backup file not found".into());
    }

    let db_path = get_db_path(&app_handle)?;
    let timestamp = Local::now().format("%Y-%m-%d_%H-%M-%S").to_string();
    let pre_restore_backup = backups_dir.join(format!("{}{}.db", PRE_RESTORE_PREFIX, timestamp));
    if db_path.exists() {
        fs::copy(&db_path, &pre_restore_backup)
            .map_err(crate::errors::redact_io)?;
        restrict_file_perms(&pre_restore_backup);
    }

    fs::copy(&backup_path, &db_path)
        .map_err(crate::errors::redact_io)?;
    restrict_file_perms(&db_path);

    Ok(())
}

#[tauri::command]
pub async fn open_backup_dir(app_handle: tauri::AppHandle) -> Result<(), String> {
    let backups_dir = get_backups_dir(&app_handle)?;
    if !backups_dir.exists() {
        std::fs::create_dir_all(&backups_dir).map_err(crate::errors::redact_io)?;
    }

    #[cfg(target_os = "macos")]
    let cmd = "open";
    #[cfg(target_os = "windows")]
    let cmd = "explorer";
    #[cfg(target_os = "linux")]
    let cmd = "xdg-open";

    std::process::Command::new(cmd)
        .arg(&backups_dir)
        .spawn()
        .map_err(crate::errors::redact_io)?;

    Ok(())
}

#[tauri::command]
pub async fn delete_backup(app_handle: tauri::AppHandle, filename: String) -> Result<(), String> {
    validate_backup_filename(&filename)?;

    let backups_dir = get_backups_dir(&app_handle)?;
    let backup_path = backups_dir.join(&filename);

    let canonical_backup = backup_path.canonicalize().map_err(crate::errors::redact_io)?;
    let canonical_dir = backups_dir.canonicalize().map_err(crate::errors::redact_io)?;
    if !canonical_backup.starts_with(&canonical_dir) {
        return Err("Invalid backup filename".into());
    }

    if !backup_path.exists() {
        return Err("Backup file not found".into());
    }

    fs::remove_file(&backup_path)
        .map_err(crate::errors::redact_io)?;

    Ok(())
}

/// Sort by mtime (newest first) and keep `keep_count` most-recent files matching `predicate`.
/// Sorting by mtime — not filename — survives prefix changes (e.g. legacy vs. glyph) and
/// timezone-formatted filenames that don't sort lexicographically.
fn cleanup_old<F: Fn(&str) -> bool>(
    backups_dir: &PathBuf,
    keep_count: usize,
    predicate: F,
) -> Result<(), String> {
    let mut files: Vec<(PathBuf, std::time::SystemTime)> = Vec::new();

    if let Ok(entries) = fs::read_dir(backups_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(filename) = path.file_name().and_then(|n| n.to_str()) else { continue };
            if !predicate(filename) { continue; }
            let mtime = entry
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
            files.push((path, mtime));
        }
    }

    // Newest first.
    files.sort_by(|a, b| b.1.cmp(&a.1));

    for (old_backup, _) in files.iter().skip(keep_count) {
        let _ = fs::remove_file(old_backup);
    }

    Ok(())
}

fn cleanup_old_backups(backups_dir: &PathBuf, keep_count: usize) -> Result<(), String> {
    cleanup_old(backups_dir, keep_count, is_recognized_backup)?;
    // pre_restore_ backups have their own retention quota so a heavy
    // restore session doesn't evict normal backups.
    cleanup_old(backups_dir, 10, is_pre_restore_backup)?;
    Ok(())
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct BackupInfo {
    pub filename: String,
    pub size: u64,
    pub modified: String,
}
