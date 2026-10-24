//! End-to-end test for the plaintext→SQLCipher migration.
//!
//! Reproduces the flow login() runs on first launch after the SQLCipher
//! upgrade: detect plaintext, run sqlcipher_export, swap files, then verify
//! we can read the same data back through the encrypted pool.
//!
//! Pointed at a snapshot of the real user vault (set via env var) when
//! available, otherwise creates a synthetic plaintext DB on the fly.

use sqlx::{sqlite::SqliteConnectOptions, Executor, Row, SqlitePool};
use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;

fn tmp_dir() -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let id = SEQ.fetch_add(1, Ordering::SeqCst);
    let mut p = std::env::temp_dir();
    p.push(format!("glyph-sqlcipher-mig-{}-{}", std::process::id(), id));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

fn sqlcipher_pragma_key(passphrase: &str) -> String {
    format!("'{}'", passphrase.replace('\'', "''"))
}

async fn open_plaintext(path: &Path) -> SqlitePool {
    // create_if_missing must be `true` here even though we expect the file
    // to exist: SQLite carries this flag through to ATTACH, and a downstream
    // `ATTACH DATABASE '...' AS encrypted KEY ...` for a freshly-created
    // encrypted side-file needs the writable+create flags.
    let opts = SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(true);
    SqlitePool::connect_with(opts).await.unwrap()
}

async fn open_encrypted(path: &Path, passphrase: &str) -> SqlitePool {
    let url = format!("sqlite:{}", path.display());
    let opts = SqliteConnectOptions::from_str(&url)
        .unwrap()
        .create_if_missing(false)
        .pragma("key", sqlcipher_pragma_key(passphrase));
    SqlitePool::connect_with(opts).await.unwrap()
}

async fn migrate(plaintext: &Path, passphrase: &str) {
    let tmp = plaintext.with_extension("db.sqlcipher.tmp");
    if tmp.exists() {
        let _ = fs::remove_file(&tmp);
    }
    let pool = open_plaintext(plaintext).await;
    let mut conn = pool.acquire().await.unwrap();

    let attach = format!(
        "ATTACH DATABASE '{}' AS encrypted KEY {};",
        tmp.display().to_string().replace('\'', "''"),
        sqlcipher_pragma_key(passphrase)
    );
    conn.execute(attach.as_str()).await.unwrap();
    conn.execute("SELECT sqlcipher_export('encrypted');")
        .await
        .unwrap();
    conn.execute("DETACH DATABASE encrypted;").await.unwrap();
    drop(conn);
    pool.close().await;

    fs::rename(&tmp, plaintext).unwrap();
}

#[tokio::test]
async fn synthetic_plaintext_round_trips_through_sqlcipher() {
    let dir = tmp_dir();
    let db = dir.join("glyph.db");

    // Build a plaintext source DB with a recognizable row.
    {
        let opts = SqliteConnectOptions::new()
            .filename(&db)
            .create_if_missing(true);
        let pool = SqlitePool::connect_with(opts).await.unwrap();
        pool.execute("CREATE TABLE smoke (k TEXT PRIMARY KEY, v TEXT);")
            .await
            .unwrap();
        pool.execute("INSERT INTO smoke VALUES ('hello', 'world'), ('foo', 'bar');")
            .await
            .unwrap();
        pool.close().await;
    }

    let passphrase = "correct horse battery staple";
    migrate(&db, passphrase).await;

    // File header should no longer say "SQLite format 3" — SQLCipher encrypts
    // the header alongside the page contents.
    let mut header = [0u8; 16];
    use std::io::Read;
    let mut f = fs::File::open(&db).unwrap();
    f.read_exact(&mut header).unwrap();
    assert_ne!(
        &header, b"SQLite format 3\x00",
        "file still looks like plaintext"
    );

    // Wrong key must fail authentication.
    let url = format!("sqlite:{}", db.display());
    let opts = SqliteConnectOptions::from_str(&url)
        .unwrap()
        .create_if_missing(false)
        .pragma("key", sqlcipher_pragma_key("wrong"));
    let bad = SqlitePool::connect_with(opts).await.unwrap();
    let probe: Result<i64, _> = sqlx::query_scalar("SELECT count(*) FROM sqlite_master")
        .fetch_one(&bad)
        .await;
    assert!(probe.is_err(), "wrong password must not decrypt");
    bad.close().await;

    // Right key returns the same rows we wrote.
    let good = open_encrypted(&db, passphrase).await;
    let rows: Vec<(String, String)> = sqlx::query_as("SELECT k, v FROM smoke ORDER BY k")
        .fetch_all(&good)
        .await
        .unwrap();
    assert_eq!(
        rows,
        vec![
            ("foo".to_string(), "bar".to_string()),
            ("hello".to_string(), "world".to_string()),
        ]
    );
    good.close().await;

    let _ = fs::remove_dir_all(&dir);
}

/// When `GLYPH_TEST_SNAPSHOT_DB` is set to a real plaintext vault snapshot,
/// run the migration against a copy and verify entry counts survive.
#[tokio::test]
async fn snapshot_plaintext_round_trips_when_snapshot_provided() {
    let Ok(snapshot) = std::env::var("GLYPH_TEST_SNAPSHOT_DB") else {
        eprintln!("skipped: set GLYPH_TEST_SNAPSHOT_DB=/path/to/snapshot/glyph.db to run");
        return;
    };
    let snapshot = PathBuf::from(snapshot);
    if !snapshot.exists() {
        panic!("snapshot path does not exist: {:?}", snapshot);
    }

    let dir = tmp_dir();
    let target = dir.join("glyph.db");
    fs::copy(&snapshot, &target).unwrap();

    // Count entries before migration via plain open.
    let plain = open_plaintext(&target).await;
    let before: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM entries")
        .fetch_one(&plain)
        .await
        .unwrap();
    let row = sqlx::query("SELECT id, master_hash, key_salt FROM vaults LIMIT 1")
        .fetch_one(&plain)
        .await
        .unwrap();
    let vault_id: String = row.get("id");
    plain.close().await;
    assert!(before > 0, "snapshot must have entries");

    let passphrase = "smoke-test-only-not-the-real-password";
    migrate(&target, passphrase).await;

    let encrypted = open_encrypted(&target, passphrase).await;
    let after: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM entries")
        .fetch_one(&encrypted)
        .await
        .unwrap();
    let vault_id_after: String = sqlx::query_scalar("SELECT id FROM vaults LIMIT 1")
        .fetch_one(&encrypted)
        .await
        .unwrap();
    encrypted.close().await;

    assert_eq!(before, after, "row count must survive migration");
    assert_eq!(vault_id, vault_id_after, "vault id must survive migration");

    let _ = fs::remove_dir_all(&dir);
}
