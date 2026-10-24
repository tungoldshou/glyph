//! Build a synthetic SQLCipher vault with a known password, so the drill in
//! `vault_drill.rs` can be exercised end-to-end on a machine that does not have
//! (and must not be given) the user's real master password.
//!
//! This exists purely to prove the drill harness itself runs: without it, the
//! only way to know `vault_drill` works is to run it against the real vault, and
//! a harness bug there would look exactly like a product bug.
//!
//! Ignored by default so it never runs during a normal `cargo test`:
//!
//! ```text
//! GLYPH_FIXTURE_OUT=/tmp/glyph-fixture/glyph.db \
//! GLYPH_FIXTURE_PASSWORD='fixture-password-123' \
//! cargo test --test make_fixture -- --ignored --nocapture
//! ```

use std::path::Path;

use sqlx::Row;

use glyph_lib::database;
use glyph_lib::encryption;
use glyph_lib::state::EncryptionKey;

#[tokio::test]
#[ignore = "writes a fixture vault; run explicitly with --ignored"]
async fn write_a_fixture_vault() {
    let out = std::env::var("GLYPH_FIXTURE_OUT")
        .expect("GLYPH_FIXTURE_OUT must point at the .db file to create");
    let password =
        std::env::var("GLYPH_FIXTURE_PASSWORD").expect("GLYPH_FIXTURE_PASSWORD must be set");

    let path = Path::new(&out);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("create fixture dir");
    }
    let _ = std::fs::remove_file(path);

    // Create the schema. `open_encrypted_pool` runs the migrations, so the file
    // ends up with the same tables and defaults as a real vault.
    let pool = database::open_encrypted_pool(path, &password, true)
        .await
        .expect("create encrypted fixture");

    let salt = encryption::generate_salt_v3();
    let key = EncryptionKey::new(encryption::derive_key(&password, &salt).expect("derive key"));
    let hash = encryption::hash_password(&password).expect("hash password");

    sqlx::query(
        "INSERT INTO vaults (id, name, master_hash, key_salt, created_at) VALUES (?, ?, ?, ?, ?)",
    )
    .bind("fixture-vault")
    .bind("Fixture Vault")
    .bind(&hash)
    .bind(&salt)
    .bind(chrono::Utc::now().to_rfc3339())
    .execute(&pool)
    .await
    .expect("insert vault row");

    // A handful of entries with real encrypted fields, plus one soft-deleted row
    // and one with a TOTP secret, so the drill sees a realistic shape.
    for i in 0..5 {
        let id = format!("fixture-entry-{}", i);
        let title = encryption::encrypt_required(
            &format!("Fixture Entry {}", i),
            key.as_bytes(),
            &encryption::entry_aad(&id, "title"),
        )
        .unwrap();
        let username = encryption::maybe_encrypt(
            &Some("user@example.com".to_string()),
            key.as_bytes(),
            &encryption::entry_aad(&id, "username"),
        )
        .unwrap();
        let pwd = encryption::encrypt_required(
            &format!("secret-password-{}", i),
            key.as_bytes(),
            &encryption::entry_aad(&id, "password"),
        )
        .unwrap();
        let notes = encryption::maybe_encrypt(
            &Some("fixture notes".to_string()),
            key.as_bytes(),
            &encryption::entry_aad(&id, "notes"),
        )
        .unwrap();
        let totp = if i == 0 {
            encryption::maybe_encrypt(
                &Some("JBSWY3DPEHPK3PXP".to_string()),
                key.as_bytes(),
                &encryption::entry_aad(&id, "totp"),
            )
            .unwrap()
        } else {
            None
        };
        let url = encryption::maybe_encrypt(
            &Some("https://example.com".to_string()),
            key.as_bytes(),
            &encryption::entry_aad(&id, "url"),
        )
        .unwrap();
        let category = encryption::maybe_encrypt(
            &Some("login".to_string()),
            key.as_bytes(),
            &encryption::entry_aad(&id, "category"),
        )
        .unwrap();

        let deleted_at = if i == 4 {
            Some(chrono::Utc::now().to_rfc3339())
        } else {
            None
        };
        let now = chrono::Utc::now().to_rfc3339();

        sqlx::query(
            r#"
            INSERT INTO entries (
                id, vault_id, title, username, encrypted_password, encrypted_notes,
                encrypted_totp_secret, url, category, is_favorite, deleted_at,
                created_at, updated_at
            ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
            "#,
        )
        .bind(&id)
        .bind("fixture-vault")
        .bind(&title)
        .bind(&username)
        .bind(&pwd)
        .bind(&notes)
        .bind(&totp)
        .bind(&url)
        .bind(&category)
        .bind(i == 1)
        .bind(&deleted_at)
        .bind(&now)
        .bind(&now)
        .execute(&pool)
        .await
        .expect("insert fixture entry");
    }

    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM entries")
        .fetch_one(&pool)
        .await
        .unwrap();
    let row = sqlx::query("SELECT key_salt FROM vaults LIMIT 1")
        .fetch_one(&pool)
        .await
        .unwrap();
    let written_salt: String = row.get("key_salt");

    pool.close().await;

    eprintln!(
        "fixture written to {}: {} entries, salt {}",
        path.display(),
        n,
        written_salt
    );
    assert_eq!(n, 5, "fixture should contain 5 entries");
    assert!(
        written_salt.starts_with("v3:"),
        "fixture salt must be modern so the drill does not trip a legacy migration"
    );
}
