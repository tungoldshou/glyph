use std::fs;
use std::path::PathBuf;
use tauri::Manager;
use chrono::Local;

/// Get the backups directory path
pub fn get_backups_dir(app_handle: &tauri::AppHandle) -> Result<PathBuf, String> {
    let app_data_dir = app_handle
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?;
    
    let backups_dir = app_data_dir.join("backups");
    
    // Create directory if it doesn't exist
    if !backups_dir.exists() {
        fs::create_dir_all(&backups_dir).map_err(|e| e.to_string())?;
    }
    
    Ok(backups_dir)
}

/// Get the main database path
pub fn get_db_path(app_handle: &tauri::AppHandle) -> Result<PathBuf, String> {
    let app_data_dir = app_handle
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?;
    
    Ok(app_data_dir.join("rustvault.db"))
}

/// Create a backup of the database
#[tauri::command]
pub async fn create_backup(app_handle: tauri::AppHandle) -> Result<String, String> {
    let db_path = get_db_path(&app_handle)?;
    
    if !db_path.exists() {
        return Err("Database file not found".into());
    }
    
    let backups_dir = get_backups_dir(&app_handle)?;
    
    // Generate backup filename with timestamp
    let timestamp = Local::now().format("%Y-%m-%d_%H-%M-%S").to_string();
    let backup_filename = format!("rustvault_backup_{}.db", timestamp);
    let backup_path = backups_dir.join(&backup_filename);
    
    // Copy database to backup location
    fs::copy(&db_path, &backup_path).map_err(|e| format!("Failed to create backup: {}", e))?;
    
    // Cleanup old backups (keep last 5)
    cleanup_old_backups(&backups_dir, 5)?;
    
    Ok(backup_filename)
}

/// List all available backups
#[tauri::command]
pub async fn list_backups(app_handle: tauri::AppHandle) -> Result<Vec<BackupInfo>, String> {
    let backups_dir = get_backups_dir(&app_handle)?;
    
    let mut backups: Vec<BackupInfo> = Vec::new();
    
    if let Ok(entries) = fs::read_dir(&backups_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().map(|e| e == "db").unwrap_or(false) {
                if let Some(filename) = path.file_name().and_then(|n| n.to_str()) {
                    if filename.starts_with("rustvault_backup_") {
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
    }
    
    // Sort by filename (newest first)
    backups.sort_by(|a, b| b.filename.cmp(&a.filename));
    
    Ok(backups)
}

/// Restore from a backup file
#[tauri::command]
pub async fn restore_backup(app_handle: tauri::AppHandle, filename: String) -> Result<(), String> {
    let backups_dir = get_backups_dir(&app_handle)?;
    let backup_path = backups_dir.join(&filename);
    
    if !backup_path.exists() {
        return Err("Backup file not found".into());
    }
    
    let db_path = get_db_path(&app_handle)?;
    
    // Create a backup of current database before restoring
    let timestamp = Local::now().format("%Y-%m-%d_%H-%M-%S").to_string();
    let pre_restore_backup = backups_dir.join(format!("rustvault_pre_restore_{}.db", timestamp));
    if db_path.exists() {
        fs::copy(&db_path, &pre_restore_backup)
            .map_err(|e| format!("Failed to backup current database: {}", e))?;
    }
    
    // Restore the backup
    fs::copy(&backup_path, &db_path)
        .map_err(|e| format!("Failed to restore backup: {}", e))?;
    
    Ok(())
}

/// Cleanup old backups, keeping only the most recent `keep_count` backups
fn cleanup_old_backups(backups_dir: &PathBuf, keep_count: usize) -> Result<(), String> {
    let mut backup_files: Vec<PathBuf> = Vec::new();
    
    if let Ok(entries) = fs::read_dir(backups_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if let Some(filename) = path.file_name().and_then(|n| n.to_str()) {
                if filename.starts_with("rustvault_backup_") && filename.ends_with(".db") {
                    backup_files.push(path);
                }
            }
        }
    }
    
    // Sort by filename (newest first due to timestamp format)
    backup_files.sort_by(|a, b| b.cmp(a));
    
    // Remove old backups beyond keep_count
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
