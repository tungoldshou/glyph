// Learn more about Tauri commands at https://tauri.app/develop/calling-rust/

// Modules are `pub` so the integration tests under `tests/` can drive the real
// SQLCipher pool, snapshot and rekey code instead of reimplementing it against
// mocks. Nothing outside this crate links against the library.
pub mod backup;
pub mod commands;
pub mod database;
pub mod encryption;
#[cfg(test)]
mod encryption_tests;
pub mod errors;
pub mod handover;
pub mod rekey;
pub mod state;
use database::DbState;
use state::AppState;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(AppState::new())
        .manage(DbState::new())
        .setup(|app| {
            let handle = app.handle().clone();
            // Ensure the data dir exists and the legacy migration ran. The DB
            // pool itself is opened lazily inside `login` so SQLCipher can set
            // its key before any read — see database::open_encrypted_pool.
            //
            // A failure here must not abort startup: the UI still needs to come
            // up so the user can see the error and (for a permissions problem on
            // the data dir) fix it. Panicking in `setup` closes the window with
            // no message at all.
            if let Err(e) = database::ensure_data_dir(&handle) {
                eprintln!("[glyph] failed to prepare data directory: {}", e);
            }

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
            commands::change_master_password,
            commands::get_trash_entries,
            commands::restore_entry,
            commands::permanent_delete_entry,
            commands::toggle_favorite,
            commands::get_projects,
            commands::create_project,
            commands::update_project,
            commands::delete_project,
            backup::create_backup,
            backup::list_backups,
            backup::restore_backup,
            backup::list_backups_for_recovery,
            backup::restore_backup_for_recovery,
            backup::delete_backup,
            backup::open_backup_dir,
            commands::preview_import_csv,
            commands::import_csv,
            commands::batch_update_entries,
            rekey::needs_rekey_migration,
            rekey::migrate_to_v2_keys,
            handover::export_handover,
            handover::preview_import_handover,
            handover::import_handover,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
