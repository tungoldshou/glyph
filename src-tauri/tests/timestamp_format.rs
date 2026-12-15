//! Regression tests for timestamp format consistency.
//!
//! The `entries` and `vaults` tables declare `DEFAULT CURRENT_TIMESTAMP` on
//! their timestamp columns, which stores `YYYY-MM-DD HH:MM:SS`. The app writes
//! RFC3339 (`2026-10-25T01:30:00+00:00`) everywhere else. Because these columns
//! are TEXT, the two formats do not sort together — space is 0x20 and `T` is
//! 0x54 — so a row that falls back to the column default sorts *after* every
//! normalized row of the same date, no matter how new it is.
//!
//! A migration that only rewrote historical rows fixed the past but let the bug
//! regenerate on the next insert. These tests pin down the insert paths
//! themselves, which is where the format is actually decided.

use sqlx::{Executor, Row, SqlitePool};
use std::fs;
use std::path::{Path, PathBuf};

use glyph_lib::commands::{insert_entry_row, NewEntryRow};
use glyph_lib::database;

fn tmp_dir(tag: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let id = SEQ.fetch_add(1, Ordering::SeqCst);
    let mut p = std::env::temp_dir();
    p.push(format!("glyph-ts-{}-{}-{}", tag, std::process::id(), id));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

/// Open a real encrypted vault with all migrations applied, plus one vault row.
async fn open_vault(db_path: &Path) -> (SqlitePool, String) {
    let pool = database::open_encrypted_pool(db_path, "test passphrase", true)
        .await
        .expect("create encrypted vault");

    let vault_id = uuid::Uuid::new_v4().to_string();
    sqlx::query(
        "INSERT INTO vaults (id, name, master_hash, key_salt, created_at) VALUES (?, ?, ?, ?, ?)",
    )
    .bind(&vault_id)
    .bind("Default Vault")
    .bind("hash")
    .bind("salt")
    .bind(chrono::Utc::now().to_rfc3339())
    .execute(&pool)
    .await
    .unwrap();

    (pool, vault_id)
}

/// Run a real migration file against `pool`.
///
/// This reads the migration from disk at test time — `env!("CARGO_MANIFEST_DIR")`
/// is baked in at compile time, but the file itself is not — so the test always
/// exercises the SQL that actually ships, and editing a migration is picked up
/// without rebuilding. A hand-copied `UPDATE` here could silently drift from the
/// migration it claims to simulate.
async fn apply_migration(pool: &SqlitePool, filename: &str) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("migrations")
        .join(filename);
    let sql = fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));

    // Strip `--` comments, then run each statement separately: sqlx executes
    // one statement per call.
    let body: String = sql
        .lines()
        .filter(|line| !line.trim_start().starts_with("--"))
        .collect::<Vec<_>>()
        .join("\n");
    for statement in body.split(';') {
        if statement.trim().is_empty() {
            continue;
        }
        pool.execute(statement).await.unwrap_or_else(|e| {
            panic!("migration {filename} failed on `{}`: {e}", statement.trim())
        });
    }
}

/// Insert a row the way the *old* code did: no timestamp bind, so the column
/// default supplies `YYYY-MM-DD HH:MM:SS`.
async fn insert_legacy_row(pool: &SqlitePool, vault_id: &str, id: &str, stamp: &str) {
    sqlx::query(
        "INSERT INTO entries (id, vault_id, title, username, encrypted_password, \
         encrypted_notes, encrypted_totp_secret, url, category, is_favorite, created_at, updated_at) \
         VALUES (?, ?, ?, NULL, ?, NULL, NULL, NULL, NULL, 0, ?, ?)",
    )
    .bind(id)
    .bind(vault_id)
    .bind(format!("title-{id}"))
    .bind("ciphertext")
    .bind(stamp)
    .bind(stamp)
    .execute(pool)
    .await
    .unwrap();
}

fn sample_row(vault_id: &str, id: &str) -> NewEntryRow {
    NewEntryRow {
        id: id.to_string(),
        vault_id: vault_id.to_string(),
        title: format!("title-{id}"),
        username: None,
        // The timestamp logic under test does not touch these columns, so plain
        // placeholders keep the test fast (no Argon2 / ChaCha work).
        encrypted_password: "ciphertext".to_string(),
        encrypted_notes: None,
        encrypted_totp_secret: None,
        url: None,
        category: None,
        is_favorite: false,
        tags: None,
        host: None,
        port: None,
        db_engine: None,
        db_name: None,
        encrypted_ssh_key: None,
        project_id: None,
    }
}

/// A freshly created entry must store RFC3339, not the column default.
#[tokio::test]
async fn newly_created_entries_store_rfc3339_timestamps() {
    let dir = tmp_dir("rfc3339");
    let (pool, vault_id) = open_vault(&dir.join("glyph.db")).await;

    insert_entry_row(&pool, &sample_row(&vault_id, "new-entry"))
        .await
        .unwrap();

    let row = sqlx::query("SELECT created_at, updated_at FROM entries WHERE id = ?")
        .bind("new-entry")
        .fetch_one(&pool)
        .await
        .unwrap();
    let created_at: String = row.get("created_at");
    let updated_at: String = row.get("updated_at");

    // This is the assertion the bug would have failed: `DEFAULT CURRENT_TIMESTAMP`
    // writes "2026-10-25 01:30:00", which is not parseable as RFC3339.
    chrono::DateTime::parse_from_rfc3339(&created_at)
        .unwrap_or_else(|e| panic!("created_at is not RFC3339: {created_at:?} ({e})"));
    chrono::DateTime::parse_from_rfc3339(&updated_at)
        .unwrap_or_else(|e| panic!("updated_at is not RFC3339: {updated_at:?} ({e})"));

    // Both columns should describe the same instant for a brand new row.
    assert_eq!(created_at, updated_at);

    pool.close().await;
}

/// The user-visible symptom: a new entry sorts to the bottom of the list.
///
/// The legacy rows deliberately carry *today's* date. That is what makes this
/// test sensitive: with an older year the date prefix would dominate the
/// comparison and the separator would never be reached, so the bug would slip
/// through. Same date means only the `' '` vs `'T'` byte decides the order.
#[tokio::test]
async fn newly_created_entries_sort_ahead_of_normalized_legacy_rows() {
    let dir = tmp_dir("ordering");
    let (pool, vault_id) = open_vault(&dir.join("glyph.db")).await;

    let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
    let early = format!("{today} 00:00:00");
    let slightly_later = format!("{today} 00:00:01");

    // Two rows written the old way, then normalized by the real migration —
    // exactly the state of a vault upgraded today.
    insert_legacy_row(&pool, &vault_id, "legacy-a", &early).await;
    insert_legacy_row(&pool, &vault_id, "legacy-b", &slightly_later).await;
    apply_migration(&pool, "20260517000001_normalize_timestamps.sql").await;

    // Now the user creates an entry through the production path.
    insert_entry_row(&pool, &sample_row(&vault_id, "brand-new"))
        .await
        .unwrap();

    let ordered: Vec<String> = sqlx::query_scalar(
        "SELECT id FROM entries WHERE deleted_at IS NULL ORDER BY updated_at DESC",
    )
    .fetch_all(&pool)
    .await
    .unwrap();

    assert_eq!(
        ordered,
        vec!["brand-new", "legacy-b", "legacy-a"],
        "newest entry must lead the list; got {ordered:?}"
    );

    // Pin the mechanism too, so a future change that keeps the ordering right
    // by luck still fails loudly if the stored format regresses.
    let new_stamp: String = sqlx::query_scalar("SELECT updated_at FROM entries WHERE id = ?")
        .bind("brand-new")
        .fetch_one(&pool)
        .await
        .unwrap();
    let legacy_stamp: String = sqlx::query_scalar("SELECT updated_at FROM entries WHERE id = ?")
        .bind("legacy-b")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(
        new_stamp > legacy_stamp,
        "new row {new_stamp:?} must sort after {legacy_stamp:?} by text"
    );

    pool.close().await;
}

/// No row anywhere may still carry the space-separated format.
///
/// This is the table-wide guard: if any future writer forgets to bind a
/// timestamp, one of these counts goes non-zero.
#[tokio::test]
async fn no_entry_or_vault_row_retains_space_separated_timestamps() {
    let dir = tmp_dir("sweep");
    let (pool, vault_id) = open_vault(&dir.join("glyph.db")).await;

    // Legacy rows in the old format, then the real migrations.
    insert_legacy_row(&pool, &vault_id, "legacy", "2019-03-04 05:06:07").await;
    sqlx::query(
        "INSERT INTO vaults (id, name, master_hash, key_salt, created_at) VALUES (?, ?, ?, ?, ?)",
    )
    .bind("legacy-vault")
    .bind("Legacy Vault")
    .bind("hash")
    .bind("salt")
    .bind("2019-03-04 05:06:07")
    .execute(&pool)
    .await
    .unwrap();

    apply_migration(&pool, "20260517000001_normalize_timestamps.sql").await;
    apply_migration(&pool, "20260517000002_normalize_vault_timestamps.sql").await;

    // And a fresh entry through the production path.
    insert_entry_row(&pool, &sample_row(&vault_id, "fresh"))
        .await
        .unwrap();

    let entry_offenders: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM entries WHERE \
         instr(created_at, 'T') = 0 OR instr(updated_at, 'T') = 0",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        entry_offenders, 0,
        "entries rows still use the space format"
    );

    let vault_offenders: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM vaults WHERE instr(created_at, 'T') = 0")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(vault_offenders, 0, "vaults rows still use the space format");

    pool.close().await;
}

/// Both migrations must be idempotent — sqlx will not re-run them, but a vault
/// restored from an old backup is migrated again, and double-appending `+00:00`
/// would corrupt the value.
#[tokio::test]
async fn timestamp_migrations_are_idempotent() {
    let dir = tmp_dir("idempotent");
    let (pool, vault_id) = open_vault(&dir.join("glyph.db")).await;

    insert_legacy_row(&pool, &vault_id, "legacy", "2022-02-02 02:02:02").await;

    apply_migration(&pool, "20260517000001_normalize_timestamps.sql").await;
    let once: String = sqlx::query_scalar("SELECT updated_at FROM entries WHERE id = ?")
        .bind("legacy")
        .fetch_one(&pool)
        .await
        .unwrap();

    apply_migration(&pool, "20260517000001_normalize_timestamps.sql").await;
    let twice: String = sqlx::query_scalar("SELECT updated_at FROM entries WHERE id = ?")
        .bind("legacy")
        .fetch_one(&pool)
        .await
        .unwrap();

    assert_eq!(
        once, twice,
        "migration must not rewrite an already-RFC3339 value"
    );
    assert_eq!(once, "2022-02-02T02:02:02+00:00");

    pool.close().await;
}

/// Imported rows go through the same helper, so they must be RFC3339 too.
#[tokio::test]
async fn imported_entries_store_rfc3339_timestamps() {
    let dir = tmp_dir("import");
    let (pool, vault_id) = open_vault(&dir.join("glyph.db")).await;

    let mut tx = pool.begin().await.unwrap();
    for i in 0..3 {
        insert_entry_row(&mut *tx, &sample_row(&vault_id, &format!("imported-{i}")))
            .await
            .unwrap();
    }
    tx.commit().await.unwrap();

    let stamps: Vec<String> = sqlx::query_scalar("SELECT updated_at FROM entries")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(stamps.len(), 3);
    for stamp in &stamps {
        chrono::DateTime::parse_from_rfc3339(stamp)
            .unwrap_or_else(|e| panic!("imported row is not RFC3339: {stamp:?} ({e})"));
    }

    pool.close().await;
}
