// Learn more about Tauri commands at https://tauri.app/develop/calling-rust/

mod backup;
mod commands;
mod database;
mod encryption;
#[cfg(test)]
mod encryption_tests;
mod errors;
mod rekey;
mod state;
use database::DbState;
use state::AppState;
use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .manage(AppState::new())
        .setup(|app| {
            let handle = app.handle().clone();
            // Initialize the DB pool synchronously inside setup so that any IPC
            // command fired in the first frames (e.g. `is_initialized` on the
            // login screen) cannot race with `handle.manage(DbState { ... })`.
            let pool = tauri::async_runtime::block_on(async {
                database::init_db(&handle).await
            }).expect("failed to init db");
            handle.manage(DbState { pool });

            // Warm up Argon2 self-calibration off the UI thread so the first
            // login derive doesn't pay the bench cost.
            std::thread::spawn(|| {
                let (m, t) = encryption::calibrated_argon2_params();
                eprintln!("[glyph] argon2 calibrated: m={} KiB, t={}", m, t);
            });

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::is_initialized,
            commands::register_user,
            commands::login,
            commands::logout,
            commands::heartbeat,
            commands::check_auto_lock,
            commands::create_entry,
            commands::get_entries,
            commands::update_entry,
            commands::get_entry,
            commands::delete_entry,
            commands::export_entries,
            commands::import_entries,
            commands::change_master_password,
            commands::get_trash_entries,
            commands::restore_entry,
            commands::permanent_delete_entry,
            commands::toggle_favorite,
            backup::create_backup,
            backup::list_backups,
            backup::restore_backup,
            backup::delete_backup,
            backup::open_backup_dir,
            commands::preview_import_entries,
            commands::preview_import_csv,
            commands::import_csv,
            rekey::needs_rekey_migration,
            rekey::migrate_to_v2_keys,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
