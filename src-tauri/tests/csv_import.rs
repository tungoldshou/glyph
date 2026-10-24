//! CSV import dedupe rules.
//!
//! The duplicate key used to be `(title, username)`, which swallowed legitimate
//! rows: the same account name on two different sites, or a rotated password on
//! the same account, was indistinguishable from a real repeat import. These
//! tests pin down both halves of the fix — the *wider* key, and the block of
//! behaviour that must NOT change (re-importing the same file still imports
//! nothing) — plus the per-row rejection report that replaced the bare counters.

use std::fs;
use std::path::{Path, PathBuf};

use glyph_lib::commands::{import_csv_into, ImportResult};
use glyph_lib::database;
use glyph_lib::encryption;

const PASSWORD: &str = "csv import test passphrase";

fn tmp_dir(tag: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let id = SEQ.fetch_add(1, Ordering::SeqCst);
    let mut p = std::env::temp_dir();
    p.push(format!("glyph-csv-{}-{}-{}", tag, std::process::id(), id));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

struct Vault {
    pool: sqlx::SqlitePool,
    key: [u8; 32],
    #[allow(dead_code)]
    dir: PathBuf,
}

/// A vault containing exactly the entries described by `rows`
/// (`(title, username, url, password)`), encrypted the same way the real write
/// path encrypts them.
async fn seed_vault(tag: &str, rows: &[(&str, Option<&str>, Option<&str>, &str)]) -> Vault {
    let dir = tmp_dir(tag);
    let db_path: PathBuf = dir.join("glyph.db");
    let pool = database::open_encrypted_pool(&db_path, PASSWORD, true)
        .await
        .expect("create encrypted vault");

    let vault_id = uuid::Uuid::new_v4().to_string();
    let master_hash = encryption::hash_password(PASSWORD).unwrap();
    let key_salt = encryption::generate_salt_v3();
    sqlx::query("INSERT INTO vaults (id, name, master_hash, key_salt) VALUES (?, ?, ?, ?)")
        .bind(&vault_id)
        .bind("Default Vault")
        .bind(&master_hash)
        .bind(&key_salt)
        .execute(&pool)
        .await
        .unwrap();

    let key = encryption::derive_key(PASSWORD, &key_salt).unwrap();

    for (title, username, url, password) in rows {
        let id = uuid::Uuid::new_v4().to_string();
        let enc = |field: &str, value: &str| {
            encryption::encrypt_required(value, &key, &encryption::entry_aad(&id, field)).unwrap()
        };
        let enc_opt = |field: &str, value: &Option<&str>| {
            value.as_ref().map(|v| {
                encryption::encrypt_required(v, &key, &encryption::entry_aad(&id, field)).unwrap()
            })
        };
        sqlx::query(
            "INSERT INTO entries (id, vault_id, title, username, encrypted_password, encrypted_notes, encrypted_totp_secret, url, category, is_favorite) \
             VALUES (?, ?, ?, ?, ?, NULL, NULL, ?, ?, 0)",
        )
        .bind(&id)
        .bind(&vault_id)
        .bind(enc("title", title))
        .bind(enc_opt("username", username))
        .bind(enc("password", password))
        .bind(enc_opt("url", url))
        .bind("login")
        .execute(&pool)
        .await
        .unwrap();
    }

    Vault { pool, key, dir }
}

async fn import(vault: &Vault, csv: &str) -> ImportResult {
    import_csv_into(&vault.pool, &vault.key, csv)
        .await
        .expect("import should succeed")
}

async fn entry_count(pool: &sqlx::SqlitePool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM entries WHERE deleted_at IS NULL")
        .fetch_one(pool)
        .await
        .unwrap()
}

const HEADER: &str = "title,username,password,notes,totp,url,category\n";

/// The behaviour that must not regress: importing the same file twice does not
/// double the vault. This is the old dedupe guarantee, restated on the new key.
#[tokio::test]
async fn reimporting_the_same_csv_imports_nothing() {
    let vault = seed_vault("reimport", &[]).await;
    let csv = format!(
        "{HEADER}GitHub,octocat,hunter2,,,https://github.com,login\n\
         Gmail,me@gmail.com,pa55w0rd,,,https://mail.google.com,login\n"
    );

    let first = import(&vault, &csv).await;
    assert_eq!(first.imported, 2, "first pass must import both rows");
    assert_eq!(first.duplicates, 0);
    assert_eq!(entry_count(&vault.pool).await, 2);

    let second = import(&vault, &csv).await;
    assert_eq!(second.imported, 0, "second pass must import nothing");
    assert_eq!(second.duplicates, 2, "both rows are exact repeats");
    assert_eq!(entry_count(&vault.pool).await, 2, "no clones created");
    assert!(
        second.rejected.iter().all(|r| r.reason == "duplicate"),
        "every rejected row should say why: {:?}",
        second.rejected
    );
}

/// Regression for the narrow key: the same title and username on a *different
/// site* used to be treated as a duplicate and silently dropped.
#[tokio::test]
async fn same_title_and_username_on_a_different_site_is_not_a_duplicate() {
    let vault = seed_vault(
        "differentsite",
        &[(
            "GitHub",
            Some("octocat"),
            Some("https://github.com"),
            "hunter2",
        )],
    )
    .await;

    // Same title, same username, different url and password.
    let csv =
        format!("{HEADER}GitHub,octocat,github-enterprise-pw,,,https://github.example.com,login\n");
    let result = import(&vault, &csv).await;

    assert_eq!(
        result.imported, 1,
        "a second account on another site must import, not vanish as a duplicate"
    );
    assert_eq!(result.duplicates, 0);
    assert!(result.rejected.is_empty(), "nothing should be rejected");
    assert_eq!(entry_count(&vault.pool).await, 2);
}

/// Also part of the narrow key: the same account with a rotated password is a
/// real row, not a copy of the old one.
#[tokio::test]
async fn a_rotated_password_on_the_same_account_is_not_a_duplicate() {
    let vault = seed_vault(
        "rotated",
        &[(
            "GitHub",
            Some("octocat"),
            Some("https://github.com"),
            "old-password",
        )],
    )
    .await;

    let csv = format!("{HEADER}GitHub,octocat,new-password,,,https://github.com,login\n");
    let result = import(&vault, &csv).await;

    assert_eq!(result.imported, 1, "rotation must import");
    assert_eq!(result.duplicates, 0);
    assert_eq!(entry_count(&vault.pool).await, 2);
}

/// Rows are still rejected, but now the caller can say *which* ones.
#[tokio::test]
async fn every_rejected_row_is_reported_with_its_reason() {
    let vault = seed_vault(
        "reasons",
        &[(
            "GitHub",
            Some("octocat"),
            Some("https://github.com"),
            "hunter2",
        )],
    )
    .await;

    // Column counts matter: the csv reader is strict (`flexible(false)`), so a row
    // whose width differs from the header is a parse error rather than a
    // "too few columns" check. That is also how the preview behaves, so the two
    // paths agree on what a valid row is.
    let csv = format!(
        "{HEADER}\
         GitHub,octocat,hunter2,,,https://github.com,login\n\
         ,nobody,orphan-pw,,,https://nosite.example,login\n\
         NoPassword,somebody,,,,,login\n\
         Short,only-two\n\
         Fresh,freshuser,fresh-pw,,,https://fresh.example,login\n"
    );
    let result = import(&vault, &csv).await;

    assert_eq!(result.imported, 1, "only the fresh row imports");
    assert_eq!(result.duplicates, 1);
    // Three unusable rows: empty title, empty password, and `Short,only-two`
    // (two columns, which the strict reader rejects outright).
    assert_eq!(
        result.skipped, 3,
        "empty title + empty password + wrong width"
    );
    assert_eq!(entry_count(&vault.pool).await, 2);

    // Header is record 1, so the first data row is record 2.
    let by_line: Vec<(u32, &str)> = result
        .rejected
        .iter()
        .map(|r| (r.line, r.reason.as_str()))
        .collect();
    assert_eq!(
        by_line,
        vec![
            (2, "duplicate"),
            (3, "missing-title"),
            (4, "missing-password"),
            (5, "malformed"),
        ],
        "each rejected row should carry its own line and reason"
    );

    let dup = &result.rejected[0];
    assert_eq!(dup.title, "GitHub");
    assert_eq!(dup.username.as_deref(), Some("octocat"));
    assert_eq!(dup.url.as_deref(), Some("https://github.com"));
}

/// A 50 MB file of duplicates must not try to ship 100k rows across IPC, but the
/// counts still have to be exact — the UI tells the user how many were hidden.
#[tokio::test]
async fn rejected_detail_is_capped_while_the_counts_stay_exact() {
    let vault = seed_vault(
        "capped",
        &[(
            "GitHub",
            Some("octocat"),
            Some("https://github.com"),
            "hunter2",
        )],
    )
    .await;

    let mut csv = String::from(HEADER);
    for _ in 0..250 {
        csv.push_str("GitHub,octocat,hunter2,,,https://github.com,login\n");
    }

    let result = import(&vault, &csv).await;
    assert_eq!(result.imported, 0);
    assert_eq!(result.duplicates, 250, "counts must stay exact");
    assert_eq!(
        result.rejected.len(),
        200,
        "the detail list is capped so it cannot stall the UI"
    );
    assert_eq!(entry_count(&vault.pool).await, 1);
}

/// A row we cannot decrypt must not silently swallow unrelated imports: the
/// broken entry simply stops participating in dedupe.
#[tokio::test]
async fn an_undecryptable_existing_row_does_not_absorb_new_imports() {
    let vault = seed_vault("undecryptable", &[]).await;

    // Write a row whose password is valid ciphertext base64 but not decryptable
    // with this key — what a partially-migrated vault can contain.
    let id = uuid::Uuid::new_v4().to_string();
    let title =
        encryption::encrypt_required("GitHub", &vault.key, &encryption::entry_aad(&id, "title"))
            .unwrap();
    let vault_id: String = sqlx::query_scalar("SELECT id FROM vaults LIMIT 1")
        .fetch_one(&vault.pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO entries (id, vault_id, title, username, encrypted_password, encrypted_notes, encrypted_totp_secret, url, category, is_favorite) \
         VALUES (?, ?, ?, NULL, ?, NULL, NULL, NULL, 'login', 0)",
    )
    .bind(&id)
    .bind(&vault_id)
    .bind(&title)
    .bind("v1:bm90LXZhbGlkLWNpcGhlcnRleHQ=")
    .execute(&vault.pool)
    .await
    .unwrap();

    let csv = format!("{HEADER}GitHub,octocat,hunter2,,,https://github.com,login\n");
    let result = import(&vault, &csv).await;
    assert_eq!(
        result.imported, 1,
        "an unreadable existing row must not claim an incoming row as its duplicate"
    );
    assert_eq!(result.duplicates, 0);
}

#[allow(dead_code)]
fn unused(_: &Path) {}
