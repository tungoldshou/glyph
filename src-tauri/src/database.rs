use sqlx::{sqlite::SqliteConnectOptions, SqlitePool, Executor, ConnectOptions};
use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Mutex;
use tauri::{AppHandle, Manager};

/// Pool is opened lazily, after the user authenticates and we know the master
/// password — SQLCipher needs a key before the first read, so we can't open at
/// startup. All commands grab the pool through `DbState::get()`, which fails
/// with "Unauthorized" before login.
pub struct DbState {
    pool: Mutex<Option<SqlitePool>>,
}

impl Default for DbState {
    fn default() -> Self { Self::new() }
}

impl DbState {
    pub fn new() -> Self { Self { pool: Mutex::new(None) } }

    pub fn get(&self) -> Result<SqlitePool, String> {
        self.pool.lock().unwrap().as_ref().cloned().ok_or_else(|| "Unauthorized".into())
    }

    pub fn set(&self, pool: SqlitePool) {
        *self.pool.lock().unwrap() = Some(pool);
    }

    pub async fn close(&self) {
        let pool = self.pool.lock().unwrap().take();
        if let Some(p) = pool { p.close().await; }
    }

    #[allow(dead_code)]
    pub fn is_open(&self) -> bool {
        self.pool.lock().unwrap().is_some()
    }
}

pub const DB_FILENAME: &str = "glyph.db";

pub fn get_db_path(app: &AppHandle) -> Result<PathBuf, String> {
    let app_dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    Ok(app_dir.join(DB_FILENAME))
}

/// Ensure the data directory exists and the file is present (running legacy
/// import from rustvault-era app data if needed). Returns the canonical path
/// to glyph.db. Does NOT open a pool — that happens in `login` once the user
/// supplies a password.
pub fn ensure_data_dir(app: &AppHandle) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let app_dir = app.path().app_data_dir()?;
    if !app_dir.exists() {
        fs::create_dir_all(&app_dir)?;
    }
    let db_path = app_dir.join(DB_FILENAME);

    if !db_path.exists() {
        let _ = try_migrate_from_legacy(app, &app_dir, &db_path);
    }

    Ok(db_path)
}

/// `true` when the file is a plaintext SQLite database (header bytes match the
/// `SQLite format 3\0` magic). SQLCipher-encrypted files have random bytes at
/// that offset because the header itself is encrypted, so the check is reliable
/// for distinguishing the two formats.
pub fn is_plaintext_sqlite(path: &Path) -> std::io::Result<bool> {
    use std::io::Read;
    if !path.exists() { return Ok(false); }
    let mut file = fs::File::open(path)?;
    let mut magic = [0u8; 16];
    let n = file.read(&mut magic)?;
    if n < 16 { return Ok(false); }
    Ok(&magic == b"SQLite format 3\x00")
}

/// Open a plaintext (legacy / pre-SQLCipher) pool. Used during the one-shot
/// migration and during login of vaults that haven't been upgraded yet.
///
/// `create_if_missing` is `true` (despite the file always pre-existing here)
/// because SQLite carries that capability through into `ATTACH DATABASE`. The
/// SQLCipher migration ATTACHes a fresh encrypted side-file, and ATTACH cannot
/// create that file unless the parent connection was opened in writable+create
/// mode.
pub async fn open_plaintext_pool(db_path: &Path) -> Result<SqlitePool, sqlx::Error> {
    let options = SqliteConnectOptions::new()
        .filename(db_path)
        .create_if_missing(true);
    let pool = SqlitePool::connect_with(options).await?;
    sqlx::migrate!("./migrations").run(&pool).await?;
    Ok(pool)
}

/// Open a SQLCipher-encrypted pool. Uses the master password directly as the
/// passphrase — SQLCipher runs PBKDF2 (256k iters by default) internally and
/// embeds the salt in the file header.
pub async fn open_encrypted_pool(
    db_path: &Path,
    passphrase: &str,
    create_if_missing: bool,
) -> Result<SqlitePool, sqlx::Error> {
    let url = format!("sqlite:{}", db_path.display());
    let mut options = SqliteConnectOptions::from_str(&url)?
        .create_if_missing(create_if_missing)
        .pragma("key", sqlcipher_pragma_key_literal(passphrase));
    // Quiet the per-statement log noise from `PRAGMA key`.
    options = options.disable_statement_logging();

    let pool = SqlitePool::connect_with(options).await?;

    // Force a real read so SQLCipher actually validates the key. Without this,
    // an open against a wrongly-keyed file can lie until the first query.
    sqlx::query_scalar::<_, i64>("SELECT count(*) FROM sqlite_master")
        .fetch_one(&pool)
        .await?;

    sqlx::migrate!("./migrations").run(&pool).await?;
    Ok(pool)
}

/// SQL-literal-safe rendering of a passphrase for `PRAGMA key`. Wrapping in
/// single quotes and doubling embedded quotes is the standard SQLite escape.
fn sqlcipher_pragma_key_literal(passphrase: &str) -> String {
    format!("'{}'", passphrase.replace('\'', "''"))
}

/// One-shot migration of a plaintext glyph.db to SQLCipher. Steps:
/// 1. Copy the plaintext file into `backups/glyph_pre_sqlcipher_<ts>.db` first
///    so the user has an explicit recovery point that survives all subsequent
///    operations.
/// 2. Open a plaintext connection to the current db, ATTACH a new file with
///    `KEY '<password>'`, call `sqlcipher_export` to stream every page over.
/// 3. DETACH, close the plaintext connection.
/// 4. Atomically replace `glyph.db` with the new encrypted file.
///
/// If anything fails before step 4, the plaintext db is untouched. If step 4
/// itself fails, the encrypted tmp file is still around for manual recovery.
pub async fn migrate_plaintext_to_sqlcipher(
    app: &AppHandle,
    db_path: &Path,
    passphrase: &str,
) -> Result<(), String> {
    // 1. Pre-migration safety snapshot — separate from the normal `backups/`
    //    rotation so it never gets evicted.
    let backups_dir = crate::backup::get_backups_dir(app)?;
    let stamp = chrono::Local::now().format("%Y-%m-%d_%H-%M-%S");
    let backup_path = backups_dir.join(format!("glyph_pre_sqlcipher_{}.db", stamp));
    fs::copy(db_path, &backup_path).map_err(|e| format!("safety snapshot failed: {}", e))?;

    // 2. Side file we'll write the encrypted version into. Remove any stale
    //    leftover from a previous aborted run.
    let tmp_encrypted = db_path.with_extension("db.sqlcipher.tmp");
    if tmp_encrypted.exists() {
        let _ = fs::remove_file(&tmp_encrypted);
    }

    // 3. Open the plaintext db with the legacy pool, ATTACH the encrypted side
    //    file with our key, run sqlcipher_export — all on the same connection
    //    so ATTACH stays in scope for the export.
    let plain_pool = open_plaintext_pool(db_path)
        .await
        .map_err(|e| format!("open plaintext db: {}", e))?;
    let mut conn = plain_pool
        .acquire()
        .await
        .map_err(|e| format!("acquire plaintext connection: {}", e))?;

    let key_literal = sqlcipher_pragma_key_literal(passphrase);
    let path_literal = tmp_encrypted.to_string_lossy().replace('\'', "''");
    let attach_sql = format!(
        "ATTACH DATABASE '{}' AS encrypted KEY {};",
        path_literal, key_literal
    );

    conn.execute(attach_sql.as_str())
        .await
        .map_err(|e| format!("attach encrypted target: {}", e))?;
    conn.execute("SELECT sqlcipher_export('encrypted');")
        .await
        .map_err(|e| format!("sqlcipher_export: {}", e))?;
    conn.execute("DETACH DATABASE encrypted;")
        .await
        .map_err(|e| format!("detach: {}", e))?;

    drop(conn);
    plain_pool.close().await;

    // 4. Atomic swap. On macOS/Linux `rename` is atomic when source and dest
    //    sit on the same filesystem — they do, both are in app_data_dir.
    fs::rename(&tmp_encrypted, db_path)
        .map_err(|e| format!("swap encrypted file into place: {}", e))?;

    Ok(())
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
