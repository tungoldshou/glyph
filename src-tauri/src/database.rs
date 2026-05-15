use sqlx::{sqlite::SqliteConnectOptions, SqlitePool};
use std::fs;
use std::path::Path;
use tauri::{AppHandle, Manager};

pub struct DbState {
    pub pool: SqlitePool,
}

pub const DB_FILENAME: &str = "glyph.db";

pub async fn init_db(app: &AppHandle) -> Result<SqlitePool, Box<dyn std::error::Error>> {
    let app_dir = app.path().app_data_dir()?;
    if !app_dir.exists() {
        fs::create_dir_all(&app_dir)?;
    }
    let db_path = app_dir.join(DB_FILENAME);

    if !db_path.exists() {
        let _ = try_migrate_from_legacy(app, &app_dir, &db_path);
    }

    let options = SqliteConnectOptions::new()
        .filename(&db_path)
        .create_if_missing(true);

    let pool = SqlitePool::connect_with(options).await?;
    sqlx::migrate!("./migrations").run(&pool).await?;
    Ok(pool)
}

fn try_migrate_from_legacy(
    app: &AppHandle,
    new_app_dir: &Path,
    new_db_path: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let parent = match new_app_dir.parent() {
        Some(p) => p,
        None => return Ok(()),
    };

    let legacy_ids = ["com.zc.rustvault", "com.rustvault.app", "com.tauri.dev"];
    let legacy_db_name = "rustvault.db";

    for legacy_id in legacy_ids {
        let legacy_root = parent.join(legacy_id);
        let legacy_db = legacy_root.join(legacy_db_name);
        if !legacy_db.exists() {
            continue;
        }

        if let Ok(doc_dir) = app.path().document_dir() {
            let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
            let snapshot_dir = doc_dir.join(format!("Glyph-Migration-Backup-{}", stamp));
            if fs::create_dir_all(&snapshot_dir).is_ok() {
                let _ = fs::copy(&legacy_db, snapshot_dir.join(legacy_db_name));
                let legacy_backups = legacy_root.join("backups");
                if legacy_backups.exists() {
                    let snap_backups = snapshot_dir.join("backups");
                    if fs::create_dir_all(&snap_backups).is_ok() {
                        let _ = copy_dir_shallow(&legacy_backups, &snap_backups);
                    }
                }
            }
        }

        fs::copy(&legacy_db, new_db_path)?;

        let legacy_backups = legacy_root.join("backups");
        if legacy_backups.exists() {
            let new_backups = new_app_dir.join("backups");
            fs::create_dir_all(&new_backups)?;
            let _ = copy_dir_shallow(&legacy_backups, &new_backups);
        }

        return Ok(());
    }
    Ok(())
}

fn copy_dir_shallow(src: &Path, dst: &Path) -> std::io::Result<()> {
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_file() {
            if let Some(name) = path.file_name() {
                let target = dst.join(name);
                if !target.exists() {
                    fs::copy(&path, &target)?;
                }
            }
        }
    }
    Ok(())
}
