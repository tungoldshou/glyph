use std::fs;
use std::path::PathBuf;
use tauri::Manager;
use chrono::Local;

use crate::database::DB_FILENAME;

const BACKUP_PREFIX: &str = "glyph_backup_";
const LEGACY_BACKUP_PREFIX: &str = "rustvault_backup_";
const PRE_RESTORE_PREFIX: &str = "glyph_pre_restore_";

pub fn get_backups_dir(app_handle: &tauri::AppHandle) -> Result<PathBuf, String> {
    let app_data_dir = app_handle
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?;

    let backups_dir = app_data_dir.join("backups");
    if !backups_dir.exists() {
        fs::create_dir_all(&backups_dir).map_err(|e| e.to_string())?;
    }
    Ok(backups_dir)
}

pub fn get_db_path(app_handle: &tauri::AppHandle) -> Result<PathBuf, String> {
    let app_data_dir = app_handle
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?;
    Ok(app_data_dir.join(DB_FILENAME))
}

fn is_recognized_backup(filename: &str) -> bool {
    (filename.starts_with(BACKUP_PREFIX) || filename.starts_with(LEGACY_BACKUP_PREFIX))
        && filename.ends_with(".db")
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

#[tauri::command]
pub async fn create_backup(app_handle: tauri::AppHandle) -> Result<String, String> {
    let db_path = get_db_path(&app_handle)?;
    if !db_path.exists() {
        return Err("Database file not found".into());
    }

    let backups_dir = get_backups_dir(&app_handle)?;
    let timestamp = Local::now().format("%Y-%m-%d_%H-%M-%S").to_string();
    let backup_filename = format!("{}{}.db", BACKUP_PREFIX, timestamp);
    let backup_path = backups_dir.join(&backup_filename);

    fs::copy(&db_path, &backup_path).map_err(|e| format!("Failed to create backup: {}", e))?;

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

    let canonical_backup = backup_path.canonicalize().map_err(|e| e.to_string())?;
    let canonical_dir = backups_dir.canonicalize().map_err(|e| e.to_string())?;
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
            .map_err(|e| format!("Failed to backup current database: {}", e))?;
    }

    fs::copy(&backup_path, &db_path)
        .map_err(|e| format!("Failed to restore backup: {}", e))?;

    Ok(())
}

#[tauri::command]
pub async fn open_backup_dir(app_handle: tauri::AppHandle) -> Result<(), String> {
    let backups_dir = get_backups_dir(&app_handle)?;
    if !backups_dir.exists() {
        std::fs::create_dir_all(&backups_dir).map_err(|e| e.to_string())?;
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
        .map_err(|e| format!("Failed to open backup folder: {}", e))?;

    Ok(())
}

#[tauri::command]
pub async fn delete_backup(app_handle: tauri::AppHandle, filename: String) -> Result<(), String> {
    validate_backup_filename(&filename)?;

    let backups_dir = get_backups_dir(&app_handle)?;
    let backup_path = backups_dir.join(&filename);

    let canonical_backup = backup_path.canonicalize().map_err(|e| e.to_string())?;
    let canonical_dir = backups_dir.canonicalize().map_err(|e| e.to_string())?;
    if !canonical_backup.starts_with(&canonical_dir) {
        return Err("Invalid backup filename".into());
    }

    if !backup_path.exists() {
        return Err("Backup file not found".into());
    }

    fs::remove_file(&backup_path)
        .map_err(|e| format!("Failed to delete backup: {}", e))?;

    Ok(())
}

fn cleanup_old_backups(backups_dir: &PathBuf, keep_count: usize) -> Result<(), String> {
    let mut backup_files: Vec<PathBuf> = Vec::new();

    if let Ok(entries) = fs::read_dir(backups_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if let Some(filename) = path.file_name().and_then(|n| n.to_str()) {
                if is_recognized_backup(filename) {
                    backup_files.push(path);
                }
            }
        }
    }

    backup_files.sort_by(|a, b| b.cmp(a));

    for old_backup in backup_files.iter().skip(keep_count) {
        let _ = fs::remove_file(old_backup);
    }

    Ok(())
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct BackupInfo {
    pub filename: String,
    pub size: u64,
    pub modified: String,
}
