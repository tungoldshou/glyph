//! Ops-asset migration coverage: legacy rows, full ops-field round trips,
//! AAD binding, batch tag/category updates, master-password rotation across the
//! new columns, and header-aware CSV import for both legacy and ops layouts.

use std::fs;
use std::path::{Path, PathBuf};

use sqlx::{Row, SqlitePool};

use glyph_lib::commands::{
    batch_update_entries_in_pool, decode_tags, encode_tags, import_csv_into, BatchUpdateInput,
};
use glyph_lib::database::{self, DbState};
use glyph_lib::encryption;
use glyph_lib::rekey::{self, AtomicRekey};
use glyph_lib::state::EncryptionKey;

const PASSWORD: &str = "ops migration test passphrase";
const NEW_PASSWORD: &str = "a brand new rotated passphrase";
const SSH_KEY: &str = "test-ssh-key-material";

fn tmp_dir(tag: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let id = SEQ.fetch_add(1, Ordering::SeqCst);
    let mut p = std::env::temp_dir();
    p.push(format!("glyph-ops-{}-{}-{}", tag, std::process::id(), id));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

struct Vault {
    pool: SqlitePool,
    key: [u8; 32],
    vault_id: String,
    key_salt: String,
    db_path: PathBuf,
    dir: PathBuf,
}

async fn seed_vault(tag: &str) -> Vault {
    let dir = tmp_dir(tag);
    let db_path = dir.join("glyph.db");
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
    Vault {
        pool,
        key,
        vault_id,
        key_salt,
        db_path,
        dir,
    }
}

fn enc_str(key: &[u8; 32], id: &str, field: &str, value: &str) -> String {
    encryption::encrypt_required(value, key, &encryption::entry_aad(id, field)).unwrap()
}

fn enc_opt(key: &[u8; 32], id: &str, field: &str, value: Option<&str>) -> Option<String> {
    let owned = value.map(|s| s.to_string());
    encryption::maybe_encrypt(&owned, key, &encryption::entry_aad(id, field)).unwrap()
}

struct OpsSeed<'a> {
    title: &'a str,
    username: Option<&'a str>,
    password: &'a str,
    notes: Option<&'a str>,
    totp: Option<&'a str>,
    url: Option<&'a str>,
    category: Option<&'a str>,
    tags: &'a [&'a str],
    host: Option<&'a str>,
    port: Option<&'a str>,
    db_engine: Option<&'a str>,
    db_name: Option<&'a str>,
    ssh_key: Option<&'a str>,
    deleted_at: Option<&'a str>,
}

async fn insert_ops_entry(
    pool: &SqlitePool,
    key: &[u8; 32],
    vault_id: &str,
    seed: &OpsSeed<'_>,
) -> String {
    let id = uuid::Uuid::new_v4().to_string();
    let tags: Vec<String> = seed.tags.iter().map(|s| s.to_string()).collect();
    let encoded_tags = encode_tags(&tags);
    let enc_tags = enc_opt(key, &id, "tags", encoded_tags.as_deref());
    let now = chrono::Utc::now().to_rfc3339();

    sqlx::query(
        "INSERT INTO entries (id, vault_id, title, username, encrypted_password, encrypted_notes, encrypted_totp_secret, url, category, is_favorite, tags, host, port, db_engine, db_name, encrypted_ssh_key, deleted_at, created_at, updated_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, 0, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(vault_id)
    .bind(enc_str(key, &id, "title", seed.title))
    .bind(enc_opt(key, &id, "username", seed.username))
    .bind(enc_str(key, &id, "password", seed.password))
    .bind(seed.notes.map(|n| enc_str(key, &id, "notes", n)))
    .bind(seed.totp.map(|t| enc_str(key, &id, "totp", t)))
    .bind(enc_opt(key, &id, "url", seed.url))
    .bind(enc_opt(key, &id, "category", seed.category))
    .bind(&enc_tags)
    .bind(enc_opt(key, &id, "host", seed.host))
    .bind(enc_opt(key, &id, "port", seed.port))
    .bind(enc_opt(key, &id, "db_engine", seed.db_engine))
    .bind(enc_opt(key, &id, "db_name", seed.db_name))
    .bind(seed.ssh_key.map(|k| enc_str(key, &id, "ssh_key", k)))
    .bind(seed.deleted_at)
    .bind(&now)
    .bind(&now)
    .execute(pool)
    .await
    .unwrap();
    id
}

#[derive(Debug)]
struct DecryptedRow {
    title: String,
    username: Option<String>,
    password: String,
    notes: Option<String>,
    totp: Option<String>,
    url: Option<String>,
    category: Option<String>,
    tags: Vec<String>,
    host: Option<String>,
    port: Option<String>,
    db_engine: Option<String>,
    db_name: Option<String>,
    ssh_private_key: Option<String>,
}

fn dec_opt(enc: Option<String>, key: &[u8; 32], id: &str, field: &str) -> Option<String> {
    enc.map(|v| encryption::decrypt_aad(&v, key, &encryption::entry_aad(id, field)).unwrap())
}

fn dec_meta(enc: Option<String>, key: &[u8; 32], id: &str, field: &str) -> Option<String> {
    encryption::maybe_decrypt(enc, key, &encryption::entry_aad(id, field)).unwrap()
}

async fn decrypt_row(pool: &SqlitePool, key: &[u8; 32], id: &str) -> DecryptedRow {
    let row = sqlx::query(
        "SELECT id, title, username, encrypted_password, encrypted_notes, encrypted_totp_secret, url, category, tags, host, port, db_engine, db_name, encrypted_ssh_key FROM entries WHERE id = ?",
    )
    .bind(id)
    .fetch_one(pool)
    .await
    .unwrap();

    let row_id: String = row.get("id");
    let title_raw: String = row.get("title");
    let encrypted_password: String = row.get("encrypted_password");
    let tags_raw: Option<String> = row.get("tags");
    let tags_plain = dec_meta(tags_raw, key, &row_id, "tags");

    DecryptedRow {
        title: encryption::decrypt_required(
            &title_raw,
            key,
            &encryption::entry_aad(&row_id, "title"),
        )
        .unwrap(),
        username: dec_meta(row.get("username"), key, &row_id, "username"),
        password: encryption::decrypt_aad(
            &encrypted_password,
            key,
            &encryption::entry_aad(&row_id, "password"),
        )
        .unwrap(),
        notes: dec_opt(row.get("encrypted_notes"), key, &row_id, "notes"),
        totp: dec_opt(row.get("encrypted_totp_secret"), key, &row_id, "totp"),
        url: dec_meta(row.get("url"), key, &row_id, "url"),
        category: dec_meta(row.get("category"), key, &row_id, "category"),
        tags: decode_tags(tags_plain),
        host: dec_meta(row.get("host"), key, &row_id, "host"),
        port: dec_meta(row.get("port"), key, &row_id, "port"),
        db_engine: dec_meta(row.get("db_engine"), key, &row_id, "db_engine"),
        db_name: dec_meta(row.get("db_name"), key, &row_id, "db_name"),
        ssh_private_key: dec_opt(row.get("encrypted_ssh_key"), key, &row_id, "ssh_key"),
    }
}

async fn all_rows(pool: &SqlitePool, key: &[u8; 32]) -> Vec<DecryptedRow> {
    let ids: Vec<String> = sqlx::query_scalar("SELECT id FROM entries")
        .fetch_all(pool)
        .await
        .unwrap();
    let mut out = Vec::new();
    for id in ids {
        out.push(decrypt_row(pool, key, &id).await);
    }
    out
}

async fn can_open(db_path: &Path, password: &str) -> bool {
    match database::open_encrypted_pool(db_path, password, false).await {
        Ok(pool) => {
            let ok = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM sqlite_master")
                .fetch_one(&pool)
                .await
                .is_ok();
            pool.close().await;
            ok
        }
        Err(_) => false,
    }
}

#[tokio::test]
async fn legacy_rows_with_null_ops_columns_survive_and_decrypt_cleanly() {
    let vault = seed_vault("legacy").await;

    // Exactly the shape a pre-ops row has after the additive migration: only
    // the historical columns are populated, the six new columns stay NULL.
    let id = uuid::Uuid::new_v4().to_string();
    sqlx::query(
        "INSERT INTO entries (id, vault_id, title, username, encrypted_password, encrypted_notes, url, category, is_favorite) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, 0)",
    )
    .bind(&id)
    .bind(&vault.vault_id)
    .bind(enc_str(&vault.key, &id, "title", "Legacy Login"))
    .bind(enc_opt(&vault.key, &id, "username", Some("legacy-user")))
    .bind(enc_str(&vault.key, &id, "password", "legacy-secret"))
    .bind(enc_opt(&vault.key, &id, "notes", Some("legacy note")))
    .bind(enc_opt(&vault.key, &id, "url", Some("https://legacy.example")))
    .bind("login")
    .execute(&vault.pool)
    .await
    .unwrap();

    let columns: Vec<String> = sqlx::query_scalar("SELECT name FROM pragma_table_info('entries')")
        .fetch_all(&vault.pool)
        .await
        .unwrap();
    for expected in [
        "tags",
        "host",
        "port",
        "db_engine",
        "db_name",
        "encrypted_ssh_key",
    ] {
        assert!(
            columns.iter().any(|c| c == expected),
            "migration must add column {expected}"
        );
    }

    let raw = sqlx::query(
        "SELECT tags, host, port, db_engine, db_name, encrypted_ssh_key FROM entries WHERE id = ?",
    )
    .bind(&id)
    .fetch_one(&vault.pool)
    .await
    .unwrap();
    for col in [
        "tags",
        "host",
        "port",
        "db_engine",
        "db_name",
        "encrypted_ssh_key",
    ] {
        let value: Option<String> = raw.try_get(col).unwrap();
        assert!(value.is_none(), "legacy row must leave {col} NULL");
    }

    let decrypted = decrypt_row(&vault.pool, &vault.key, &id).await;
    assert_eq!(decrypted.title, "Legacy Login");
    assert_eq!(decrypted.username.as_deref(), Some("legacy-user"));
    assert_eq!(decrypted.password, "legacy-secret");
    assert_eq!(decrypted.notes.as_deref(), Some("legacy note"));
    assert_eq!(decrypted.url.as_deref(), Some("https://legacy.example"));
    assert_eq!(decrypted.category.as_deref(), Some("login"));
    assert!(decrypted.tags.is_empty());
    assert!(decrypted.host.is_none());
    assert!(decrypted.port.is_none());
    assert!(decrypted.db_engine.is_none());
    assert!(decrypted.db_name.is_none());
    assert!(decrypted.ssh_private_key.is_none());

    let _ = fs::remove_dir_all(&vault.dir);
}

#[tokio::test]
async fn ops_fields_round_trip_aad_is_bound_and_batch_update_respects_trash() {
    let vault = seed_vault("ops").await;

    let server_id = insert_ops_entry(
        &vault.pool,
        &vault.key,
        &vault.vault_id,
        &OpsSeed {
            title: "prod-web-01",
            username: Some("deploy"),
            password: "server-secret",
            notes: Some("restart nginx"),
            totp: Some("JBSWY3DPEHPK3PXP"),
            url: Some("https://prod.example.com"),
            category: Some("server"),
            tags: &["prod", "web"],
            host: Some("10.0.0.5"),
            port: Some("2222"),
            db_engine: None,
            db_name: None,
            ssh_key: Some(SSH_KEY),
            deleted_at: None,
        },
    )
    .await;

    let db_id = insert_ops_entry(
        &vault.pool,
        &vault.key,
        &vault.vault_id,
        &OpsSeed {
            title: "orders-db",
            username: Some("orders_app"),
            password: "db-secret",
            notes: Some("primary replica"),
            totp: None,
            url: None,
            category: Some("database"),
            tags: &["prod", "db"],
            host: Some("db.internal"),
            port: Some("5432"),
            db_engine: Some("postgresql"),
            db_name: Some("orders"),
            ssh_key: None,
            deleted_at: None,
        },
    )
    .await;

    let _login_id = insert_ops_entry(
        &vault.pool,
        &vault.key,
        &vault.vault_id,
        &OpsSeed {
            title: "github",
            username: Some("octocat"),
            password: "gh-secret",
            notes: None,
            totp: None,
            url: Some("https://github.com"),
            category: Some("login"),
            tags: &[],
            host: None,
            port: None,
            db_engine: None,
            db_name: None,
            ssh_key: None,
            deleted_at: None,
        },
    )
    .await;

    let trashed_id = insert_ops_entry(
        &vault.pool,
        &vault.key,
        &vault.vault_id,
        &OpsSeed {
            title: "old-web",
            username: Some("deploy"),
            password: "old-secret",
            notes: None,
            totp: None,
            url: None,
            category: Some("server"),
            tags: &["keep"],
            host: Some("10.0.0.9"),
            port: Some("22"),
            db_engine: None,
            db_name: None,
            ssh_key: None,
            deleted_at: Some("2026-01-01T00:00:00+00:00"),
        },
    )
    .await;

    let server = decrypt_row(&vault.pool, &vault.key, &server_id).await;
    assert_eq!(server.title, "prod-web-01");
    assert_eq!(server.username.as_deref(), Some("deploy"));
    assert_eq!(server.password, "server-secret");
    assert_eq!(server.notes.as_deref(), Some("restart nginx"));
    assert_eq!(server.totp.as_deref(), Some("JBSWY3DPEHPK3PXP"));
    assert_eq!(server.url.as_deref(), Some("https://prod.example.com"));
    assert_eq!(server.category.as_deref(), Some("server"));
    assert_eq!(server.tags, vec!["prod", "web"]);
    assert_eq!(server.host.as_deref(), Some("10.0.0.5"));
    assert_eq!(server.port.as_deref(), Some("2222"));
    assert_eq!(server.ssh_private_key.as_deref(), Some(SSH_KEY));

    let database = decrypt_row(&vault.pool, &vault.key, &db_id).await;
    assert_eq!(database.db_engine.as_deref(), Some("postgresql"));
    assert_eq!(database.db_name.as_deref(), Some("orders"));
    assert_eq!(database.host.as_deref(), Some("db.internal"));
    assert_eq!(database.port.as_deref(), Some("5432"));
    assert_eq!(database.tags, vec!["prod", "db"]);

    // AAD binds each ciphertext to its entry id and field name: moving the host
    // ciphertext into another slot must fail authentication.
    let host_enc: String = sqlx::query_scalar("SELECT host FROM entries WHERE id = ?")
        .bind(&server_id)
        .fetch_one(&vault.pool)
        .await
        .unwrap();
    assert!(host_enc.starts_with("v1:"));
    assert!(encryption::decrypt_aad(
        &host_enc,
        &vault.key,
        &encryption::entry_aad(&server_id, "port")
    )
    .is_err());
    assert!(encryption::decrypt_aad(
        &host_enc,
        &vault.key,
        &encryption::entry_aad(&db_id, "host")
    )
    .is_err());
    assert!(encryption::maybe_decrypt(
        Some(host_enc),
        &vault.key,
        &encryption::entry_aad(&server_id, "port")
    )
    .is_err());

    let payload = BatchUpdateInput {
        ids: vec![server_id.clone(), db_id.clone(), trashed_id.clone()],
        add_tags: vec!["ops".to_string()],
        remove_tags: vec!["web".to_string()],
        category: Some("database".to_string()),
        project_id: None,
    };
    let updated = batch_update_entries_in_pool(&vault.pool, &vault.key, &payload)
        .await
        .unwrap();
    assert_eq!(updated, 2, "soft-deleted row must be skipped");

    let server_after = decrypt_row(&vault.pool, &vault.key, &server_id).await;
    assert_eq!(server_after.tags, vec!["prod", "ops"]);
    assert_eq!(server_after.category.as_deref(), Some("database"));

    let db_after = decrypt_row(&vault.pool, &vault.key, &db_id).await;
    assert_eq!(db_after.tags, vec!["prod", "db", "ops"]);
    assert_eq!(db_after.category.as_deref(), Some("database"));

    let trashed_after = decrypt_row(&vault.pool, &vault.key, &trashed_id).await;
    assert_eq!(trashed_after.tags, vec!["keep"]);
    assert_eq!(trashed_after.category.as_deref(), Some("server"));

    let _ = fs::remove_dir_all(&vault.dir);
}

#[tokio::test]
async fn rekey_reencrypts_all_ops_columns_under_the_new_key() {
    let vault = seed_vault("rekey-ops").await;
    let entry_id = insert_ops_entry(
        &vault.pool,
        &vault.key,
        &vault.vault_id,
        &OpsSeed {
            title: "billing-db",
            username: Some("billing"),
            password: "billing-secret",
            notes: Some("replica lag alert"),
            totp: Some("JBSWY3DPEHPK3PXP"),
            url: None,
            category: Some("database"),
            tags: &["prod", "db", "critical"],
            host: Some("db.prod.internal"),
            port: Some("5432"),
            db_engine: Some("postgresql"),
            db_name: Some("billing"),
            ssh_key: Some(SSH_KEY),
            deleted_at: None,
        },
    )
    .await;

    let snapshot_path = vault.dir.join("pre_rekey.db");
    database::snapshot_to_file(Some(&vault.pool), &vault.db_path, &snapshot_path)
        .await
        .unwrap();
    let vault_id = vault.vault_id.clone();
    let old_salt = vault.key_salt.clone();
    vault.pool.close().await;

    let db = DbState::new();
    db.set(
        database::open_encrypted_pool(&vault.db_path, PASSWORD, false)
            .await
            .unwrap(),
    );
    let old_key = EncryptionKey::new(encryption::derive_key(PASSWORD, &old_salt).unwrap());
    let new_salt = encryption::generate_salt_v3();
    let new_key = EncryptionKey::new(encryption::derive_key(NEW_PASSWORD, &new_salt).unwrap());
    let new_hash = encryption::hash_password(NEW_PASSWORD).unwrap();
    let rekey = AtomicRekey {
        db_path: &vault.db_path,
        snapshot_path: &snapshot_path,
        vault_id: &vault_id,
        old_password: PASSWORD,
        new_password: NEW_PASSWORD,
        old_key: &old_key,
        new_key: &new_key,
        new_hash: &new_hash,
        new_salt: &new_salt,
    };
    rekey::atomic_change_master_password(&db, &rekey)
        .await
        .expect("rekey should succeed");
    db.close().await;

    assert!(!can_open(&vault.db_path, PASSWORD).await);
    assert!(can_open(&vault.db_path, NEW_PASSWORD).await);

    let reopened = database::open_encrypted_pool(&vault.db_path, NEW_PASSWORD, false)
        .await
        .unwrap();
    let row = sqlx::query(
        "SELECT tags, host, port, db_engine, db_name, encrypted_ssh_key FROM entries WHERE id = ?",
    )
    .bind(&entry_id)
    .fetch_one(&reopened)
    .await
    .unwrap();

    let tags_enc: String = row.get("tags");
    let host_enc: String = row.get("host");
    let port_enc: String = row.get("port");
    let engine_enc: String = row.get("db_engine");
    let name_enc: String = row.get("db_name");
    let ssh_enc: String = row.get("encrypted_ssh_key");

    let fields = [
        (&tags_enc, "tags"),
        (&host_enc, "host"),
        (&port_enc, "port"),
        (&engine_enc, "db_engine"),
        (&name_enc, "db_name"),
        (&ssh_enc, "ssh_key"),
    ];
    for (enc, field) in fields {
        assert!(enc.starts_with("v1:"), "{field} must stay AAD ciphertext");
        assert!(
            encryption::decrypt_aad(
                enc,
                new_key.as_bytes(),
                &encryption::entry_aad(&entry_id, field)
            )
            .is_ok(),
            "{field} must decrypt with the new key"
        );
        assert!(
            encryption::decrypt_aad(
                enc,
                old_key.as_bytes(),
                &encryption::entry_aad(&entry_id, field)
            )
            .is_err(),
            "{field} must no longer decrypt with the old key"
        );
    }

    let tags_plain = encryption::decrypt_aad(
        &tags_enc,
        new_key.as_bytes(),
        &encryption::entry_aad(&entry_id, "tags"),
    )
    .unwrap();
    assert_eq!(
        decode_tags(Some(tags_plain)),
        vec!["prod", "db", "critical"]
    );
    assert_eq!(
        encryption::decrypt_aad(
            &host_enc,
            new_key.as_bytes(),
            &encryption::entry_aad(&entry_id, "host")
        )
        .unwrap(),
        "db.prod.internal"
    );
    assert_eq!(
        encryption::decrypt_aad(
            &port_enc,
            new_key.as_bytes(),
            &encryption::entry_aad(&entry_id, "port")
        )
        .unwrap(),
        "5432"
    );
    assert_eq!(
        encryption::decrypt_aad(
            &engine_enc,
            new_key.as_bytes(),
            &encryption::entry_aad(&entry_id, "db_engine")
        )
        .unwrap(),
        "postgresql"
    );
    assert_eq!(
        encryption::decrypt_aad(
            &name_enc,
            new_key.as_bytes(),
            &encryption::entry_aad(&entry_id, "db_name")
        )
        .unwrap(),
        "billing"
    );
    assert_eq!(
        encryption::decrypt_aad(
            &ssh_enc,
            new_key.as_bytes(),
            &encryption::entry_aad(&entry_id, "ssh_key")
        )
        .unwrap(),
        SSH_KEY
    );
    reopened.close().await;

    let _ = fs::remove_dir_all(&vault.dir);
}

#[tokio::test]
async fn rekey_rollback_preserves_all_ops_columns() {
    let vault = seed_vault("rekey-rollback").await;
    let entry_id = insert_ops_entry(
        &vault.pool,
        &vault.key,
        &vault.vault_id,
        &OpsSeed {
            title: "prod-api",
            username: Some("api"),
            password: "api-secret",
            notes: Some("behind lb"),
            totp: Some("JBSWY3DPEHPK3PXP"),
            url: Some("https://api.example.com"),
            category: Some("server"),
            tags: &["prod", "api"],
            host: Some("10.0.0.9"),
            port: Some("2200"),
            db_engine: None,
            db_name: None,
            ssh_key: Some(SSH_KEY),
            deleted_at: None,
        },
    )
    .await;

    let snapshot_path = vault.dir.join("pre_rekey.db");
    database::snapshot_to_file(Some(&vault.pool), &vault.db_path, &snapshot_path)
        .await
        .unwrap();

    // Corrupt one ops column *after* the snapshot so the column re-encrypt fails
    // mid-way and triggers rollback. The snapshot still holds every ops field.
    sqlx::query("UPDATE entries SET encrypted_ssh_key = ? WHERE id = ?")
        .bind("v1:bm90LXZhbGlkLWNpcGhlcnRleHQ=")
        .bind(&entry_id)
        .execute(&vault.pool)
        .await
        .unwrap();
    let vault_id = vault.vault_id.clone();
    let old_salt = vault.key_salt.clone();
    vault.pool.close().await;

    let db = DbState::new();
    db.set(
        database::open_encrypted_pool(&vault.db_path, PASSWORD, false)
            .await
            .unwrap(),
    );
    let old_key = EncryptionKey::new(encryption::derive_key(PASSWORD, &old_salt).unwrap());
    let new_salt = encryption::generate_salt_v3();
    let new_key = EncryptionKey::new(encryption::derive_key(NEW_PASSWORD, &new_salt).unwrap());
    let new_hash = encryption::hash_password(NEW_PASSWORD).unwrap();
    let rekey = AtomicRekey {
        db_path: &vault.db_path,
        snapshot_path: &snapshot_path,
        vault_id: &vault_id,
        old_password: PASSWORD,
        new_password: NEW_PASSWORD,
        old_key: &old_key,
        new_key: &new_key,
        new_hash: &new_hash,
        new_salt: &new_salt,
    };
    let err = rekey::atomic_change_master_password(&db, &rekey)
        .await
        .expect_err("rekey must fail on a corrupt ops column");
    assert!(
        err.contains("已自动回滚到修改前状态"),
        "error must report rollback, got: {err}"
    );
    db.close().await;

    assert!(can_open(&vault.db_path, PASSWORD).await);
    assert!(!can_open(&vault.db_path, NEW_PASSWORD).await);

    let reopened = database::open_encrypted_pool(&vault.db_path, PASSWORD, false)
        .await
        .unwrap();
    let restored = decrypt_row(&reopened, old_key.as_bytes(), &entry_id).await;
    assert_eq!(restored.tags, vec!["prod", "api"]);
    assert_eq!(restored.host.as_deref(), Some("10.0.0.9"));
    assert_eq!(restored.port.as_deref(), Some("2200"));
    assert!(restored.db_engine.is_none());
    assert!(restored.db_name.is_none());
    assert_eq!(restored.ssh_private_key.as_deref(), Some(SSH_KEY));

    // The restored ciphertext belongs to the old key, not the aborted new one.
    let host_enc: String = sqlx::query_scalar("SELECT host FROM entries WHERE id = ?")
        .bind(&entry_id)
        .fetch_one(&reopened)
        .await
        .unwrap();
    assert!(encryption::decrypt_aad(
        &host_enc,
        new_key.as_bytes(),
        &encryption::entry_aad(&entry_id, "host")
    )
    .is_err());
    reopened.close().await;

    let _ = fs::remove_dir_all(&vault.dir);
}

#[tokio::test]
async fn header_aware_csv_import_handles_legacy_and_ops_layouts() {
    let vault = seed_vault("csv-ops").await;

    // 1. Legacy 7-column CSV still imports and leaves ops columns NULL.
    let legacy_csv = "title,username,password,notes,totp,url,category\n\
         LegacySite,olduser,old-pass,,,https://legacy.example,login\n";
    let legacy_result = import_csv_into(&vault.pool, &vault.key, legacy_csv)
        .await
        .unwrap();
    assert_eq!(legacy_result.imported, 1);
    assert_eq!(legacy_result.skipped, 0);
    assert_eq!(legacy_result.duplicates, 0);

    let rows = all_rows(&vault.pool, &vault.key).await;
    let legacy = rows
        .iter()
        .find(|row| row.title == "LegacySite")
        .expect("legacy CSV row must be imported");
    assert_eq!(legacy.username.as_deref(), Some("olduser"));
    assert_eq!(legacy.password, "old-pass");
    assert_eq!(legacy.url.as_deref(), Some("https://legacy.example"));
    assert_eq!(legacy.category.as_deref(), Some("login"));
    assert!(legacy.tags.is_empty());
    assert!(legacy.host.is_none());
    assert!(legacy.port.is_none());
    assert!(legacy.db_engine.is_none());
    assert!(legacy.db_name.is_none());
    assert!(legacy.ssh_private_key.is_none());

    // 2. New 13-column ops CSV. The two servers share title, username and
    // password but live on different hosts, so the host-aware dedupe key must
    // keep both of them.
    let ops_csv = "title,username,password,notes,totp,url,category,tags,host,port,db_engine,db_name,ssh_private_key\n\
         web-01,deploy,same-secret,primary node,,,server,prod; web,10.0.0.1,22,,,\n\
         web-01,deploy,same-secret,backup node,,,server,prod,10.0.0.2,2222,,,\n\
         orders-db,app,db-secret,db note,,,database,prod; db,db.internal,5432,postgresql,orders,ssh-key-data\n";
    let ops_result = import_csv_into(&vault.pool, &vault.key, ops_csv)
        .await
        .unwrap();
    assert_eq!(
        ops_result.imported, 3,
        "two same-credential servers on different hosts must both import"
    );
    assert_eq!(ops_result.duplicates, 0);
    assert_eq!(ops_result.skipped, 0);
    assert!(ops_result.rejected.is_empty());

    let rows = all_rows(&vault.pool, &vault.key).await;
    assert_eq!(rows.len(), 4);
    let servers: Vec<&DecryptedRow> = rows.iter().filter(|row| row.title == "web-01").collect();
    assert_eq!(servers.len(), 2, "neither server may be deduped away");
    let first = servers
        .iter()
        .find(|row| row.host.as_deref() == Some("10.0.0.1"))
        .expect("first server host");
    assert_eq!(first.username.as_deref(), Some("deploy"));
    assert_eq!(first.password, "same-secret");
    assert_eq!(first.notes.as_deref(), Some("primary node"));
    assert_eq!(first.port.as_deref(), Some("22"));
    assert_eq!(first.tags, vec!["prod", "web"]);
    let second = servers
        .iter()
        .find(|row| row.host.as_deref() == Some("10.0.0.2"))
        .expect("second server host");
    assert_eq!(second.port.as_deref(), Some("2222"));
    assert_eq!(second.notes.as_deref(), Some("backup node"));
    assert_eq!(second.tags, vec!["prod"]);

    let database = rows
        .iter()
        .find(|row| row.title == "orders-db")
        .expect("database row");
    assert_eq!(database.category.as_deref(), Some("database"));
    assert_eq!(database.tags, vec!["prod", "db"]);
    assert_eq!(database.host.as_deref(), Some("db.internal"));
    assert_eq!(database.port.as_deref(), Some("5432"));
    assert_eq!(database.db_engine.as_deref(), Some("postgresql"));
    assert_eq!(database.db_name.as_deref(), Some("orders"));
    assert_eq!(database.ssh_private_key.as_deref(), Some("ssh-key-data"));

    // Re-importing the ops CSV must be a no-op.
    let repeat = import_csv_into(&vault.pool, &vault.key, ops_csv)
        .await
        .unwrap();
    assert_eq!(repeat.imported, 0);
    assert_eq!(repeat.duplicates, 3);
    assert_eq!(all_rows(&vault.pool, &vault.key).await.len(), 4);

    let _ = fs::remove_dir_all(&vault.dir);
}
