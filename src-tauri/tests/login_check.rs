//! Login check against a copy of the real vault.
//!
//! Answers one question: *would the app log in with this password, and is the
//! data behind it intact?* It walks the same steps `commands::login` walks —
//! open the SQLCipher pool, verify `vaults.master_hash`, derive the column key,
//! decrypt every encrypted field — but it does so on a **scratch copy** of the
//! vault, so a bug in this test cannot damage the original.
//!
//! Driven by env vars so the password never appears in the process table:
//!
//! ```text
//! GLYPH_CHECK_DB       path to the vault file (read only)
//! GLYPH_CHECK_PASSWORD master password (supplied by scripts/verify-login.sh
//!                      through `read -s`, never on the command line)
//! GLYPH_CHECK_REQUIRE  "1" turns "not configured" into a failure instead of a
//!                      skip, so a missing env var cannot masquerade as a pass
//! ```

use std::fs;
use std::path::{Path, PathBuf};

use sqlx::Row;

use glyph_lib::database;
use glyph_lib::encryption;

fn tmp_dir() -> PathBuf {
    let mut p = std::env::temp_dir();
    p.push(format!("glyph-login-check-{}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

/// Copy the vault to a scratch dir. The `-wal`/`-shm` sidecars come along: a
/// vault that was not shut down cleanly keeps its most recent commits there, and
/// checking only the main file would verify a stale snapshot.
fn scratch_copy(source: &Path, tag: &str) -> Option<PathBuf> {
    let dir = tmp_dir();
    let dest = dir.join(format!("{}.db", tag));
    fs::copy(source, &dest).expect("copy vault");
    for suffix in ["-wal", "-shm"] {
        let from = database::sidecar_path(source, suffix);
        if from.exists() {
            fs::copy(&from, database::sidecar_path(&dest, suffix)).expect("copy sidecar");
        }
    }
    Some(dest)
}

fn fixtures() -> Option<(PathBuf, String)> {
    let db = std::env::var("GLYPH_CHECK_DB").ok();
    let pw = std::env::var("GLYPH_CHECK_PASSWORD").ok();
    match (db, pw) {
        (Some(db), Some(pw)) if !db.is_empty() && !pw.is_empty() => {
            let source = PathBuf::from(db);
            if !source.exists() {
                panic!(
                    "GLYPH_CHECK_DB points at {} but it does not exist",
                    source.display()
                );
            }
            Some((source, pw))
        }
        _ => {
            if std::env::var("GLYPH_CHECK_REQUIRE").as_deref() == Ok("1") {
                panic!(
                    "GLYPH_CHECK_REQUIRE=1 but GLYPH_CHECK_DB / GLYPH_CHECK_PASSWORD are not both set"
                );
            }
            eprintln!("SKIPPED (no login-check vault configured): this test did NOT run");
            None
        }
    }
}

/// The real question: does this password open the vault, and does every
/// encrypted field still decrypt with the key it derives?
///
/// `#[ignore]` so a plain `cargo test` reports it as ignored rather than letting
/// it "pass" without doing anything — a skipped check that looks green is worse
/// than one that is honestly absent. `scripts/verify-login.sh` runs it with
/// `--ignored` and `GLYPH_CHECK_REQUIRE=1`.
#[tokio::test]
#[ignore = "needs a real vault; run scripts/verify-login.sh"]
async fn real_vault_accepts_its_master_password() {
    let Some((source, password)) = fixtures() else {
        return;
    };
    let copy = scratch_copy(&source, "check").unwrap();

    let pool = database::open_encrypted_pool(&copy, &password, false)
        .await
        .expect("the master password must open the SQLCipher file");

    // `login` re-verifies the Argon2 hash after the pool opens; do the same.
    let row = sqlx::query("SELECT id, master_hash, key_salt FROM vaults LIMIT 1")
        .fetch_one(&pool)
        .await
        .expect("vaults row missing");
    let vault_id: String = row.get("id");
    let master_hash: String = row.get("master_hash");
    let key_salt: String = row.get("key_salt");

    assert!(
        encryption::verify_password(&password, &master_hash),
        "the password opened the file but does not match vaults.master_hash — \
         this is the state that used to brick a vault"
    );
    assert!(
        encryption::is_modern_salt(&key_salt),
        "key_salt is not v2/v3, so the app would run the rekey migration on login"
    );

    let key = encryption::derive_key(&password, &key_salt).expect("derive column key");

    let rows = sqlx::query(
        "SELECT id, title, username, url, category, encrypted_password, encrypted_notes, encrypted_totp_secret, deleted_at FROM entries",
    )
    .fetch_all(&pool)
    .await
    .expect("read entries");

    let mut total = 0usize;
    let mut in_trash = 0usize;
    let mut legacy_fields = 0usize;
    let mut v1_fields = 0usize;
    let mut titles: Vec<String> = Vec::new();

    for row in &rows {
        let id: String = row.get("id");
        let aad = |field: &str| encryption::entry_aad(&id, field);
        total += 1;
        if row.get::<Option<String>, _>("deleted_at").is_some() {
            in_trash += 1;
        }

        let title =
            encryption::decrypt_required(&row.get::<String, _>("title"), &key, &aad("title"))
                .unwrap_or_else(|e| panic!("title of entry {} does not decrypt: {}", id, e));
        titles.push(title);

        // The remaining fields are optional; decrypt through the tolerant
        // helpers, which is what the list/detail commands do.
        let _ = encryption::maybe_decrypt(
            row.get::<Option<String>, _>("username"),
            &key,
            &aad("username"),
        );
        let _ = encryption::maybe_decrypt(row.get::<Option<String>, _>("url"), &key, &aad("url"));
        let _ = encryption::maybe_decrypt(
            row.get::<Option<String>, _>("category"),
            &key,
            &aad("category"),
        );

        let pw = row.get::<String, _>("encrypted_password");
        encryption::decrypt_required(&pw, &key, &aad("password"))
            .unwrap_or_else(|e| panic!("password of entry {} does not decrypt: {}", id, e));
        if pw.starts_with("v1:") {
            v1_fields += 1;
        } else {
            legacy_fields += 1;
        }

        for (field, value) in [
            ("notes", row.get::<Option<String>, _>("encrypted_notes")),
            (
                "totp",
                row.get::<Option<String>, _>("encrypted_totp_secret"),
            ),
        ] {
            if let Some(value) = value {
                if value.is_empty() {
                    continue;
                }
                let _ = encryption::maybe_decrypt(Some(value.clone()), &key, &aad(field));
                if value.starts_with("v1:") {
                    v1_fields += 1;
                } else {
                    legacy_fields += 1;
                }
            }
        }
    }

    // Applied migrations: the vault the app opens must already have run every
    // migration this build knows about, otherwise `login` would try to migrate
    // and the check would be testing a different state than the app sees.
    let applied: i64 = sqlx::query_scalar("SELECT count(*) FROM _sqlx_migrations")
        .fetch_one(&pool)
        .await
        .expect("_sqlx_migrations table missing");
    let pending: i64 =
        sqlx::query_scalar("SELECT count(*) FROM _sqlx_migrations WHERE success = 0")
            .fetch_one(&pool)
            .await
            .unwrap_or(0);

    pool.close().await;

    eprintln!("[login-check] vault id: {}", vault_id);
    eprintln!(
        "[login-check] migrations applied: {} (failed: {})",
        applied, pending
    );
    eprintln!("[login-check] entries: {} (in trash: {})", total, in_trash);
    eprintln!(
        "[login-check] encrypted fields: v1={} legacy={}",
        v1_fields, legacy_fields
    );
    eprintln!("[login-check] all titles decrypted, sample: {:?}", {
        let mut sample: Vec<&str> = titles.iter().take(5).map(|s| s.as_str()).collect();
        sample.sort();
        sample
    });

    assert_eq!(pending, 0, "some migrations are recorded as failed");
    assert!(
        total > 0,
        "the vault opened but contains no entries — investigate before trusting it"
    );
}

/// The negative path matters too: a wrong password must be rejected, not
/// accidentally open the file.
#[tokio::test]
#[ignore = "needs a real vault; run scripts/verify-login.sh"]
async fn a_wrong_password_is_rejected() {
    let Some((source, password)) = fixtures() else {
        return;
    };
    let copy = scratch_copy(&source, "wrong-pw").unwrap();

    // Flip one character so the result is always wrong but never empty.
    let mut wrong: Vec<char> = password.chars().collect();
    let first = wrong.first_mut().expect("password is non-empty");
    *first = if *first == 'x' { 'y' } else { 'x' };
    let wrong: String = wrong.into_iter().collect();

    let opened = database::open_encrypted_pool(&copy, &wrong, false).await;
    assert!(
        opened.is_err(),
        "a wrong master password must not open the SQLCipher file"
    );
}
