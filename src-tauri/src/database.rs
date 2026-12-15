use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};
use sqlx::{ConnectOptions, Executor, SqlitePool};
use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;
use tauri::{AppHandle, Manager};

/// Keep the pool small. This is a single-user desktop app: four connections is
/// plenty for the command surface, and the ceiling bounds both file handles and
/// the chance of write-lock contention.
const POOL_MAX_CONNECTIONS: u32 = 4;
/// A wedged connection must not hang a Tauri command forever.
const POOL_ACQUIRE_TIMEOUT: Duration = Duration::from_secs(10);
/// How long SQLite waits on a competing writer before surfacing SQLITE_BUSY.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// Lock a mutex without letting a poisoned mutex brick the vault. Every lock in
/// this module guards a plain `Option`, so recovering the guard is always sound;
/// panicking here would instead turn one transient bug into a permanently
/// unusable app.
fn lock_recover<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Pool is opened lazily, after the user authenticates and we know the master
/// password — SQLCipher needs a key before the first read, so we can't open at
/// startup. All commands grab the pool through `DbState::get()`, which fails
/// with "Unauthorized" before login.
pub struct DbState {
    pool: Mutex<Option<SqlitePool>>,
}

impl Default for DbState {
    fn default() -> Self {
        Self::new()
    }
}

impl DbState {
    pub fn new() -> Self {
        Self {
            pool: Mutex::new(None),
        }
    }

    pub fn get(&self) -> Result<SqlitePool, String> {
        lock_recover(&self.pool)
            .as_ref()
            .cloned()
            .ok_or_else(|| "Unauthorized".into())
    }

    pub fn set(&self, pool: SqlitePool) {
        *lock_recover(&self.pool) = Some(pool);
    }

    pub async fn close(&self) -> bool {
        let pool = lock_recover(&self.pool).take();
        match pool {
            Some(p) => close_pool(&p).await,
            None => true,
        }
    }

    #[allow(dead_code)]
    pub fn is_open(&self) -> bool {
        lock_recover(&self.pool).is_some()
    }
}

/// Shut down `pool` only after every connection has been returned to its idle
/// queue.
///
/// `SqlitePool::close()` polls the idle queue, then waits on the semaphore, and
/// stops after its last iteration. A connection that is returned to the queue
/// just as the loop is leaving can therefore survive the close: the future
/// resolves while that connection still holds `glyph.db`, `-wal` and `-shm`
/// open. macOS usually schedules the return first; Linux regularly hits the
/// window, and then a snapshot restore replaces the file under the stale
/// connection, which can unlink the freshly restored WAL and silently drop
/// committed rows.
///
/// Waiting for `num_idle() == size()` first removes that race: all returns have
/// already happened, so the close loop has nothing left to miss. The second
/// loop only covers a connection that was checked out while we waited; on
/// return it sees the closed pool and closes itself. Returns `false` if the
/// handles are still not gone, so a caller that is about to swap the database
/// file can abort instead of restoring under a live connection.
pub async fn close_pool(pool: &SqlitePool) -> bool {
    // Bounded yielding rather than a wall-clock sleep: a return-to-pool task is
    // spawned on the current runtime, so one yield lets it make progress, and a
    // hung query should not block shutdown forever.
    for _ in 0..1000 {
        if pool.num_idle() >= pool.size() as usize {
            break;
        }
        tokio::task::yield_now().await;
    }

    pool.close().await;

    for _ in 0..1000 {
        if pool.size() == 0 {
            return true;
        }
        tokio::task::yield_now().await;
    }

    eprintln!(
        "[glyph::db] pool still reports {} open connection(s) after close",
        pool.size()
    );
    false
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

    // Close the 0644 window on backups left by older builds *now*, rather than
    // waiting for the user to hit a backup command. A `glyph_pre_sqlcipher_*.db`
    // is a plaintext SQLite copy of the whole vault, so it must not stay
    // world-readable a minute longer than necessary. No-op when `backups/` does
    // not exist yet, and never fatal: a failed permission fix-up must not take
    // the startup path down with it.
    crate::backup::tighten_backups_dir(&app_dir.join("backups"));

    // Same reasoning for the vault itself: a vault written by an older build
    // sits at 0644, and waiting for the next login to fix it is waiting for no
    // reason. `login` narrows it again after opening the pool, which also
    // covers freshly created vaults.
    tighten_vault_file_perms(&db_path);
    tighten_vault_dir_perms(&db_path);

    Ok(db_path)
}

/// `true` when the file is a plaintext SQLite database (header bytes match the
/// `SQLite format 3\0` magic). SQLCipher-encrypted files have random bytes at
/// that offset because the header itself is encrypted, so the check is reliable
/// for distinguishing the two formats.
pub fn is_plaintext_sqlite(path: &Path) -> std::io::Result<bool> {
    use std::io::Read;
    if !path.exists() {
        return Ok(false);
    }
    let mut file = fs::File::open(path)?;
    let mut magic = [0u8; 16];
    let n = file.read(&mut magic)?;
    if n < 16 {
        return Ok(false);
    }
    Ok(&magic == b"SQLite format 3\x00")
}

/// Apply the connection-level pragmas every pool in the app should share.
///
/// * `journal_mode = WAL` lets readers proceed while a writer holds the lock,
///   which matters because backups and auto-lock checks can overlap a write.
/// * `synchronous = NORMAL` is the safe pairing with WAL: a crash can lose the
///   last transaction but cannot corrupt the database.
/// * `busy_timeout` turns a transient SQLITE_BUSY into a short wait instead of
///   an immediate user-visible error.
fn tuned_options(options: SqliteConnectOptions) -> SqliteConnectOptions {
    options
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Normal)
        .busy_timeout(BUSY_TIMEOUT)
}

fn pool_options() -> SqlitePoolOptions {
    SqlitePoolOptions::new()
        .max_connections(POOL_MAX_CONNECTIONS)
        .acquire_timeout(POOL_ACQUIRE_TIMEOUT)
}

/// Open a plaintext (legacy / pre-SQLCipher) pool. Used during the one-shot
/// migration and during login of vaults that haven't been upgraded yet.
///
/// The file must already exist. `create_if_missing` nonetheless stays `true`:
/// SQLite carries that capability through into `ATTACH DATABASE`, and the
/// SQLCipher migration ATTACHes a fresh encrypted side file that only gets
/// created because the parent connection was opened in writable+create mode.
/// The explicit existence check is what actually prevents us from silently
/// conjuring an empty vault.
pub async fn open_plaintext_pool(db_path: &Path) -> Result<SqlitePool, String> {
    if !db_path.exists() {
        return Err("Vault file missing".into());
    }
    let options = tuned_options(
        SqliteConnectOptions::new()
            .filename(db_path)
            .create_if_missing(true),
    );
    let pool = pool_options()
        .connect_with(options)
        .await
        .map_err(|e| format!("open plaintext db: {}", e))?;
    sqlx::migrate!("./migrations")
        .run(&pool)
        .await
        .map_err(|e| format!("migrate plaintext db: {}", e))?;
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
    options = tuned_options(options).disable_statement_logging();

    let pool = pool_options().connect_with(options).await?;

    // Force a real read so SQLCipher actually validates the key. Without this,
    // an open against a wrongly-keyed file can lie until the first query.
    sqlx::query_scalar::<_, i64>("SELECT count(*) FROM sqlite_master")
        .fetch_one(&pool)
        .await?;

    sqlx::migrate!("./migrations").run(&pool).await?;

    // A vault created by `register_user` only appears once the pool opens, so
    // this is the first moment it can be narrowed. The directory goes with it:
    // on a fresh install this is also the first moment it exists.
    tighten_vault_file_perms(db_path);
    tighten_vault_dir_perms(db_path);

    Ok(pool)
}

/// SQL-literal-safe rendering of a passphrase for `PRAGMA key` / `PRAGMA rekey`.
/// Wrapping in single quotes and doubling embedded quotes is the standard
/// SQLite escape. Shared with the rekey path so both sites escape identically.
pub(crate) fn sqlcipher_pragma_key_literal(passphrase: &str) -> String {
    format!("'{}'", passphrase.replace('\'', "''"))
}

/// Path of a SQLite sidecar file (`-wal`, `-shm`, `-journal`) for `db_path`.
pub fn sidecar_path(db_path: &Path, suffix: &str) -> PathBuf {
    let mut raw = db_path.as_os_str().to_os_string();
    raw.push(suffix);
    PathBuf::from(raw)
}

/// Restrict the live vault file (and its WAL sidecars) to owner-only access.
///
/// The vault is SQLCipher-encrypted, so `0644` does not hand anyone the
/// contents — but it does advertise where the vault lives and how big it is,
/// and every other file this app owns (backups, staged restores) is already
/// `0600`. Creating the pool leaves the file at whatever the process umask
/// says, so the narrowing has to be explicit.
///
/// Best-effort by design: a permission fix-up that fails (read-only filesystem,
/// exotic mount, Windows where this is a no-op) must never take login down.
pub fn tighten_vault_file_perms(db_path: &Path) {
    if !db_path.exists() {
        return;
    }
    if let Err(e) = crate::backup::restrict_file_perms(db_path) {
        eprintln!(
            "[glyph::fs] could not restrict vault permissions ({}): {}",
            db_path.display(),
            e
        );
    }
    // The WAL and shared-memory index belong to the same data and live in the
    // same directory; a readable `-wal` would be a leak in its own right.
    for suffix in ["-wal", "-shm"] {
        let sidecar = sidecar_path(db_path, suffix);
        if sidecar.exists() {
            let _ = crate::backup::restrict_file_perms(&sidecar);
        }
    }
}

/// Narrow the directory holding the vault to 0700.
///
/// With the vault at 0600 and `backups/` at 0700, the last thing still readable
/// by other local users was the directory around them: the app (and Tauri before
/// it) creates it with the process umask, which is 0755 on this machine. The
/// contents were never exposed through it, but "there is a vault directory here,
/// with these files, last touched at ..." was.
///
/// Infallible by signature, like the file sweep: a directory we cannot chmod is
/// not a reason to fail startup or login.
pub fn tighten_vault_dir_perms(db_path: &Path) {
    let Some(dir) = db_path.parent() else {
        return;
    };
    if !dir.is_dir() {
        return;
    }
    if let Err(e) = crate::backup::restrict_dir_perms(dir) {
        eprintln!(
            "[glyph::fs] could not restrict vault directory permissions ({}): {}",
            dir.display(),
            e
        );
    }
}

/// Copy the write-ahead log that belongs to `from_db` so it sits next to `to_db`.
///
/// A WAL holds commits that are *not yet* in the main database file, so copying
/// a database without its `-wal` silently drops them. That does not matter while
/// the vault is unlocked — we can ask SQLite to checkpoint and fold the WAL into
/// the main file first — but it matters exactly when we cannot: on the lock
/// screen there is no connection and therefore no passphrase, and a snapshot
/// taken there has to carry the WAL along with it.
///
/// `-shm` is deliberately not copied: it is a rebuildable shared-memory index,
/// and SQLite regenerates it from the WAL on the next open.
///
/// Returns whether a WAL was copied.
pub fn copy_wal_sidecar(from_db: &Path, to_db: &Path) -> Result<bool, String> {
    let from = sidecar_path(from_db, "-wal");
    if !from.exists() {
        return Ok(false);
    }
    let to = sidecar_path(to_db, "-wal");
    fs::copy(&from, &to)
        .map_err(|e| format!("copy `{}` to `{}`: {}", from.display(), to.display(), e))?;
    Ok(true)
}

/// Put a snapshot back over `db_path`, carrying its `-wal` if it has one.
///
/// Sidecars belonging to the *current* file are purged first: a stale WAL holds
/// pages for the old incarnation of the file, and SQLCipher will replay it into
/// the restored file, corrupting it (`file is not a database`). Then the main
/// file is copied, and finally the snapshot's own WAL — if the snapshot was taken
/// while locked, that WAL is where its most recent commits live.
pub fn restore_snapshot_set(from: &Path, to: &Path) -> Result<(), String> {
    purge_sidecars(to);
    fs::copy(from, to).map_err(|e| format!("copy snapshot: {}", e))?;
    crate::backup::restrict_file_perms(to)
        .map_err(|e| format!("restrict restored db permissions: {}", e))?;
    if copy_wal_sidecar(from, to)? {
        crate::backup::restrict_file_perms(&sidecar_path(to, "-wal"))
            .map_err(|e| format!("restrict restored wal permissions: {}", e))?;
    }
    Ok(())
}

/// Delete stale `-wal` / `-shm` sidecars next to `db_path`.
///
/// This is mandatory before restoring a snapshot over a live database: a WAL
/// left over from the previous incarnation of the file is paired with the *old*
/// page contents, and SQLCipher will happily replay it into the freshly copied
/// file, corrupting it (`file is not a database`). Returns how many sidecars
/// were removed.
pub fn purge_sidecars(db_path: &Path) -> usize {
    let mut removed = 0;
    for suffix in ["-wal", "-shm", "-journal"] {
        let path = sidecar_path(db_path, suffix);
        // No `path.exists()` pre-check: SQLite unlinks `-shm` when the last
        // connection closes, which can happen between the check and the
        // removal. Racing that is harmless — the file being gone is exactly
        // what we want — so treat NotFound as success instead of logging a
        // scary "failed to remove" that never indicated a real problem.
        match fs::remove_file(&path) {
            Ok(()) => removed += 1,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => eprintln!(
                "[glyph::fs] failed to remove sidecar {}: {}",
                path.display(),
                e
            ),
        }
    }
    removed
}

/// `PRAGMA wal_checkpoint(TRUNCATE)`, reporting whether it actually finished.
///
/// The pragma returns one row `(busy, log, checkpointed)`. A non-zero `busy`
/// means a reader held the WAL open, so the main file is **not** up to date —
/// which matters because the file-copy fallback in [`snapshot_to_file`] reads
/// that main file and would silently drop everything left in `-wal`.
async fn checkpoint_all(pool: &SqlitePool) -> bool {
    match sqlx::query("PRAGMA wal_checkpoint(TRUNCATE);")
        .fetch_one(pool)
        .await
    {
        Ok(row) => sqlx::Row::try_get::<i64, _>(&row, "busy")
            .map(|busy| busy == 0)
            .unwrap_or(false),
        Err(e) => {
            eprintln!("[glyph::db] wal checkpoint failed: {}", e);
            false
        }
    }
}

/// Write a consistent copy of the live database to `dest`.
///
/// `VACUUM INTO` is preferred: it produces a transactionally consistent,
/// already-encrypted-with-the-same-key snapshot without needing the pool to be
/// closed. It refuses to overwrite an existing file, so `dest` is removed first.
///
/// The plain-file fallback must never lose a commit. `SqlitePool::close()` does
/// *not* checkpoint, so a raw copy of a live database can come out missing every
/// commit still sitting in `-wal` — a backup that looks valid and has lost the
/// user's most recent writes. Two cases, two answers:
///
/// * unlocked — ask SQLite to checkpoint, then copy the (now complete) file. If
///   the checkpoint will not go through, fail loudly instead of writing a
///   snapshot with a hole in it.
/// * locked — we have no connection and no passphrase, so we cannot checkpoint;
///   the WAL is copied alongside the snapshot instead, and
///   [`restore_snapshot_set`] puts both halves back together.
pub async fn snapshot_to_file(
    pool: Option<&SqlitePool>,
    db_path: &Path,
    dest: &Path,
) -> Result<(), String> {
    if !db_path.exists() {
        return Err("Database file not found".into());
    }
    if dest.exists() {
        fs::remove_file(dest).map_err(|e| format!("remove stale snapshot: {}", e))?;
    }

    let vacuum_result = match pool {
        Some(pool) => {
            let escaped = dest.to_string_lossy().replace('\'', "''");
            let sql = format!("VACUUM INTO '{}';", escaped);
            match pool.execute(sql.as_str()).await {
                Ok(_) => Ok(()),
                Err(e) => {
                    eprintln!(
                        "[glyph::db] VACUUM INTO failed, falling back to file copy: {}",
                        e
                    );
                    Err(e)
                }
            }
        }
        None => Err(sqlx::Error::PoolClosed),
    };

    if vacuum_result.is_err() {
        match pool {
            Some(pool) => {
                // No passphrase needed: fold the WAL in ourselves, then the main
                // file is a complete copy.
                if !checkpoint_all(pool).await {
                    return Err(
                        "Could not create a consistent snapshot: VACUUM INTO failed and the \
                         WAL could not be checkpointed, so a file copy would be missing recent \
                         writes. No backup was written."
                            .into(),
                    );
                }
                fs::copy(db_path, dest).map_err(|e| format!("copy database snapshot: {}", e))?;
            }
            None => {
                // Locked vault: there is no connection to checkpoint through, so
                // carry the WAL alongside the main file instead of refusing.
                // Restoring the pair later recovers everything that was only in
                // the WAL — see `restore_snapshot_set`.
                fs::copy(db_path, dest).map_err(|e| format!("copy database snapshot: {}", e))?;
                copy_wal_sidecar(db_path, dest)?;
            }
        }
    }

    crate::backup::restrict_file_perms(dest)
        .map_err(|e| format!("restrict snapshot permissions: {}", e))?;
    Ok(())
}

/// Restore `snapshot_path` over `db_path` and verify the restored file opens
/// with `passphrase`.
///
/// Order matters: sidecars are purged *before* the copy so a stale WAL from the
/// rekeyed file can never be replayed into the restored one.
pub async fn restore_snapshot(
    db_path: &Path,
    snapshot_path: &Path,
    passphrase: &str,
) -> Result<SqlitePool, String> {
    if !snapshot_path.exists() {
        return Err(format!("snapshot not found: {}", snapshot_path.display()));
    }
    // The stale WAL is the dangerous part: it was written under the *failed*
    // passphrase, and SQLite will happily replay it into the freshly copied
    // file, which then cannot be opened at all. Purge before and after.
    purge_sidecars(db_path);
    fs::copy(snapshot_path, db_path).map_err(|e| format!("copy snapshot back: {}", e))?;
    purge_sidecars(db_path);
    crate::backup::restrict_file_perms(db_path)
        .map_err(|e| format!("restrict restored db permissions: {}", e))?;

    let pool = open_encrypted_pool(db_path, passphrase, false)
        .await
        .map_err(|e| format!("reopen restored database: {}", e))?;
    // Fail loudly here rather than handing back a pool that cannot read: this is
    // the last chance to tell the user the snapshot itself is bad.
    sqlx::query_scalar::<_, i64>("SELECT count(*) FROM sqlite_master")
        .fetch_one(&pool)
        .await
        .map_err(|e| format!("probe restored database: {}", e))?;
    Ok(pool)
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
    //    rotation so it never gets evicted. This file holds the vault in
    //    plaintext, so it must be owner-only from the instant it exists.
    let backups_dir = crate::backup::get_backups_dir(app)?;
    let stamp = chrono::Local::now().format("%Y-%m-%d_%H-%M-%S");
    let backup_path = backups_dir.join(format!("glyph_pre_sqlcipher_{}.db", stamp));
    fs::copy(db_path, &backup_path).map_err(|e| format!("safety snapshot failed: {}", e))?;
    crate::backup::restrict_file_perms(&backup_path)
        .map_err(|e| format!("restrict snapshot permissions: {}", e))?;

    // 2. Side file we'll write the encrypted version into. Remove any stale
    //    leftover from a previous aborted run.
    let tmp_encrypted = db_path.with_extension("db.sqlcipher.tmp");
    if tmp_encrypted.exists() {
        let _ = fs::remove_file(&tmp_encrypted);
    }

    // 3. Open the plaintext db with the legacy pool, ATTACH the encrypted side
    //    file with our key, run sqlcipher_export — all on the same connection
    //    so ATTACH stays in scope for the export.
    let plain_pool = open_plaintext_pool(db_path).await?;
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
    if !close_pool(&plain_pool).await {
        return Err("plaintext database still has open connections; refusing to swap files".into());
    }

    // The plaintext pool ran in WAL mode; make sure no sidecar from that era
    // survives the swap, or SQLite would try to replay it into the encrypted
    // file on the next open.
    purge_sidecars(db_path);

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
                let snap_db = snapshot_dir.join(legacy_db_name);
                let _ = fs::copy(&legacy_db, &snap_db);
                // Legacy vaults are plaintext (or carry a legacy key); either
                // way the snapshot must not be world-readable.
                let _ = crate::backup::restrict_file_perms(&snap_db);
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
        crate::backup::restrict_file_perms(new_db_path)?;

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
                    let _ = crate::backup::restrict_file_perms(&target);
                }
            }
        }
    }
    Ok(())
}
