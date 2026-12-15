//! Ops handover export/import coverage: plaintext auth gating and permissions,
//! include-flag filtering across every format, and the encrypted HTML package
//! end-to-end (leakage, envelope compatibility, wrong passphrase, import into a
//! fresh vault, duplicate detection).

use std::fs;
use std::path::PathBuf;

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::Aes256Gcm;
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use sqlx::{Row, SqlitePool};

use glyph_lib::database;
use glyph_lib::encryption;
use glyph_lib::handover::{
    decrypt_handover_html, export_handover_from_pool, import_handover_html_into,
    preview_handover_html, ExportHandoverPayload,
};

const MASTER_PASSWORD: &str = "test-vault-master-pass";
const HANDOVER_PASSPHRASE: &str = "one-time-handover-pass";

const SERVER_TITLE: &str = "prod-web-01";
const SERVER_USER: &str = "deploy";
const SERVER_PASSWORD: &str = "server-secret-9281";
const SERVER_URL: &str = "https://prod.example.com";
const SERVER_HOST: &str = "10.20.30.40";
const SERVER_PORT: &str = "2222";
const SERVER_NOTES: &str = "NOTE-SENTINEL-restart-nginx";
const SERVER_TOTP: &str = "TOTP-SENTINEL-JBSWY3DP";
const SERVER_SSH: &str = "SSH-SENTINEL-OPENSSH-KEY";

const DB_TITLE: &str = "orders-db";
const DB_USER: &str = "orders_app";
const DB_PASSWORD: &str = "db-secret-4471";
const DB_HOST: &str = "db.orders.internal";
const DB_PORT: &str = "15432";
const DB_ENGINE: &str = "postgresql";
const DB_NAME: &str = "orders";
const DB_NOTES: &str = "DB-NOTE-SENTINEL-failover";

const PERSONAL_TITLE: &str = "Personal-Bank";
const PERSONAL_PASSWORD: &str = "PERSONAL-PASSWORD-SENTINEL";

fn tmp_dir(tag: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let id = SEQ.fetch_add(1, Ordering::SeqCst);
    let mut p = std::env::temp_dir();
    p.push(format!(
        "glyph-handover-{}-{}-{}",
        tag,
        std::process::id(),
        id
    ));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

struct Vault {
    pool: SqlitePool,
    key: [u8; 32],
    dir: PathBuf,
}

struct Fixture {
    vault: Vault,
    server_id: String,
    db_id: String,
    #[allow(dead_code)]
    personal_id: String,
}

struct SeedEntry<'a> {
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
}

fn enc_str(key: &[u8; 32], id: &str, field: &str, value: &str) -> String {
    encryption::encrypt_required(value, key, &encryption::entry_aad(id, field)).unwrap()
}

fn enc_opt(key: &[u8; 32], id: &str, field: &str, value: Option<&str>) -> Option<String> {
    let owned = value.map(|s| s.to_string());
    encryption::maybe_encrypt(&owned, key, &encryption::entry_aad(id, field)).unwrap()
}

async fn insert_entry(
    pool: &SqlitePool,
    key: &[u8; 32],
    vault_id: &str,
    seed: &SeedEntry<'_>,
) -> String {
    let id = uuid::Uuid::new_v4().to_string();
    let tags: Vec<String> = seed.tags.iter().map(|s| s.to_string()).collect();
    let encoded_tags = glyph_lib::commands::encode_tags(&tags);
    let enc_tags = enc_opt(key, &id, "tags", encoded_tags.as_deref());
    let now = chrono::Utc::now().to_rfc3339();

    sqlx::query(
        "INSERT INTO entries (id, vault_id, title, username, encrypted_password, encrypted_notes, encrypted_totp_secret, url, category, is_favorite, tags, host, port, db_engine, db_name, encrypted_ssh_key, created_at, updated_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, 0, ?, ?, ?, ?, ?, ?, ?, ?)",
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
    .bind(&now)
    .bind(&now)
    .execute(pool)
    .await
    .unwrap();
    id
}

async fn seed_fixture(tag: &str) -> Fixture {
    let dir = tmp_dir(tag);
    let db_path = dir.join("glyph.db");
    let pool = database::open_encrypted_pool(&db_path, MASTER_PASSWORD, true)
        .await
        .expect("create encrypted vault");

    let vault_id = uuid::Uuid::new_v4().to_string();
    let master_hash = encryption::hash_password(MASTER_PASSWORD).unwrap();
    let key_salt = encryption::generate_salt_v3();
    sqlx::query("INSERT INTO vaults (id, name, master_hash, key_salt) VALUES (?, ?, ?, ?)")
        .bind(&vault_id)
        .bind("Default Vault")
        .bind(&master_hash)
        .bind(&key_salt)
        .execute(&pool)
        .await
        .unwrap();
    let key = encryption::derive_key(MASTER_PASSWORD, &key_salt).unwrap();

    let server_id = insert_entry(
        &pool,
        &key,
        &vault_id,
        &SeedEntry {
            title: SERVER_TITLE,
            username: Some(SERVER_USER),
            password: SERVER_PASSWORD,
            notes: Some(SERVER_NOTES),
            totp: Some(SERVER_TOTP),
            url: Some(SERVER_URL),
            category: Some("server"),
            tags: &["prod", "web"],
            host: Some(SERVER_HOST),
            port: Some(SERVER_PORT),
            db_engine: None,
            db_name: None,
            ssh_key: Some(SERVER_SSH),
        },
    )
    .await;

    let db_id = insert_entry(
        &pool,
        &key,
        &vault_id,
        &SeedEntry {
            title: DB_TITLE,
            username: Some(DB_USER),
            password: DB_PASSWORD,
            notes: Some(DB_NOTES),
            totp: None,
            url: None,
            category: Some("database"),
            tags: &["prod", "database"],
            host: Some(DB_HOST),
            port: Some(DB_PORT),
            db_engine: Some(DB_ENGINE),
            db_name: Some(DB_NAME),
            ssh_key: None,
        },
    )
    .await;

    let personal_id = insert_entry(
        &pool,
        &key,
        &vault_id,
        &SeedEntry {
            title: PERSONAL_TITLE,
            username: Some("me@example.com"),
            password: PERSONAL_PASSWORD,
            notes: None,
            totp: None,
            url: Some("https://bank.example.com"),
            category: Some("login"),
            tags: &["personal"],
            host: None,
            port: None,
            db_engine: None,
            db_name: None,
            ssh_key: None,
        },
    )
    .await;

    Fixture {
        vault: Vault { pool, key, dir },
        server_id,
        db_id,
        personal_id,
    }
}

fn base_payload(ids: &[String], path: &std::path::Path, format: &str) -> ExportHandoverPayload {
    ExportHandoverPayload {
        entry_ids: ids.to_vec(),
        path: path.to_string_lossy().into_owned(),
        format: format.to_string(),
        include_ssh_key: false,
        include_totp: false,
        include_notes: false,
        master_password: None,
        handover_passphrase: None,
    }
}

#[cfg(unix)]
fn assert_owner_only(path: &std::path::Path) {
    use std::os::unix::fs::PermissionsExt;
    let mode = fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600, "handover file must be 0600, got {:o}", mode);
}

#[cfg(not(unix))]
fn assert_owner_only(_path: &std::path::Path) {}

#[tokio::test]
async fn plaintext_exports_require_master_password_and_write_owner_only_files() {
    let fx = seed_fixture("plain").await;
    let ids = vec![fx.server_id.clone(), fx.db_id.clone()];

    // CSV: missing master password must fail before touching the filesystem.
    let csv_path = fx.vault.dir.join("handover.csv");
    let mut payload = base_payload(&ids, &csv_path, "csv");
    let err = export_handover_from_pool(&fx.vault.pool, &fx.vault.key, &payload)
        .await
        .unwrap_err();
    assert_eq!(err, "InvalidMasterPassword");
    assert!(!csv_path.exists(), "failed auth must not create a file");

    // CSV: wrong master password.
    payload.master_password = Some("definitely-wrong".to_string());
    let err = export_handover_from_pool(&fx.vault.pool, &fx.vault.key, &payload)
        .await
        .unwrap_err();
    assert_eq!(err, "InvalidMasterPassword");
    assert!(!csv_path.exists());

    // CSV: correct master password.
    payload.master_password = Some(MASTER_PASSWORD.to_string());
    let result = export_handover_from_pool(&fx.vault.pool, &fx.vault.key, &payload)
        .await
        .unwrap();
    assert_eq!(result.exported_count, 2);
    assert_eq!(result.format, "csv");
    assert_eq!(result.path, csv_path.to_string_lossy());
    let csv = fs::read_to_string(&csv_path).unwrap();
    assert!(csv.starts_with(
        "title,username,password,notes,totp,url,category,tags,host,port,db_engine,db_name,ssh_private_key"
    ));
    assert!(csv.contains(SERVER_TITLE));
    assert!(csv.contains(SERVER_PASSWORD));
    assert!(csv.contains(DB_TITLE));
    assert!(csv.contains(DB_PASSWORD));
    assert_owner_only(&csv_path);

    // Markdown: wrong password -> no file; right password -> 0600.
    let md_path = fx.vault.dir.join("handover.md");
    let mut md_payload = base_payload(&ids, &md_path, "markdown");
    md_payload.master_password = Some("wrong-master".to_string());
    assert_eq!(
        export_handover_from_pool(&fx.vault.pool, &fx.vault.key, &md_payload)
            .await
            .unwrap_err(),
        "InvalidMasterPassword"
    );
    assert!(!md_path.exists());

    md_payload.master_password = Some(MASTER_PASSWORD.to_string());
    let md_result = export_handover_from_pool(&fx.vault.pool, &fx.vault.key, &md_payload)
        .await
        .unwrap();
    assert_eq!(md_result.exported_count, 2);
    let md = fs::read_to_string(&md_path).unwrap();
    assert!(md.contains("# Ops Handover"));
    assert!(md.contains("## Servers"));
    assert!(md.contains("## Databases"));
    assert!(md.contains(SERVER_TITLE));
    assert!(md.contains(DB_TITLE));
    assert!(md.contains("ssh deploy@10.20.30.40 -p 2222"));
    assert!(md.contains("psql -h db.orders.internal -p 15432 -U orders_app -d orders"));
    assert_owner_only(&md_path);

    // Nothing selected / bad format are rejected up front.
    let mut empty_payload = base_payload(&[], &csv_path, "csv");
    empty_payload.master_password = Some(MASTER_PASSWORD.to_string());
    assert_eq!(
        export_handover_from_pool(&fx.vault.pool, &fx.vault.key, &empty_payload)
            .await
            .unwrap_err(),
        "No entries selected"
    );
    let bad_format_path = fx.vault.dir.join("handover.pdf");
    let bad_format = base_payload(&ids, &bad_format_path, "pdf");
    assert_eq!(
        export_handover_from_pool(&fx.vault.pool, &fx.vault.key, &bad_format)
            .await
            .unwrap_err(),
        "Unsupported export format"
    );
    assert!(!bad_format_path.exists());

    let _ = fs::remove_dir_all(&fx.vault.dir);
}

#[tokio::test]
async fn include_flags_strictly_omit_excluded_fields_in_every_format() {
    let fx = seed_fixture("flags").await;
    let ids = vec![fx.server_id.clone()];

    // --- CSV: excluded vs included -----------------------------------------
    let csv_off = fx.vault.dir.join("flags-off.csv");
    let mut csv_payload = base_payload(&ids, &csv_off, "csv");
    csv_payload.master_password = Some(MASTER_PASSWORD.to_string());
    export_handover_from_pool(&fx.vault.pool, &fx.vault.key, &csv_payload)
        .await
        .unwrap();
    let csv_off_text = fs::read_to_string(&csv_off).unwrap();
    assert!(csv_off_text.contains(SERVER_PASSWORD));
    assert!(!csv_off_text.contains(SERVER_SSH));
    assert!(!csv_off_text.contains(SERVER_TOTP));
    assert!(!csv_off_text.contains(SERVER_NOTES));

    let csv_on = fx.vault.dir.join("flags-on.csv");
    let mut csv_payload_on = base_payload(&ids, &csv_on, "csv");
    csv_payload_on.master_password = Some(MASTER_PASSWORD.to_string());
    csv_payload_on.include_ssh_key = true;
    csv_payload_on.include_totp = true;
    csv_payload_on.include_notes = true;
    export_handover_from_pool(&fx.vault.pool, &fx.vault.key, &csv_payload_on)
        .await
        .unwrap();
    let csv_on_text = fs::read_to_string(&csv_on).unwrap();
    assert!(csv_on_text.contains(SERVER_SSH));
    assert!(csv_on_text.contains(SERVER_TOTP));
    assert!(csv_on_text.contains(SERVER_NOTES));

    // --- Markdown: excluded vs included ------------------------------------
    let md_off = fx.vault.dir.join("flags-off.md");
    let mut md_payload = base_payload(&ids, &md_off, "markdown");
    md_payload.master_password = Some(MASTER_PASSWORD.to_string());
    export_handover_from_pool(&fx.vault.pool, &fx.vault.key, &md_payload)
        .await
        .unwrap();
    let md_off_text = fs::read_to_string(&md_off).unwrap();
    assert!(md_off_text.contains(SERVER_PASSWORD));
    assert!(!md_off_text.contains(SERVER_SSH));
    assert!(!md_off_text.contains(SERVER_TOTP));
    assert!(!md_off_text.contains(SERVER_NOTES));

    let md_on = fx.vault.dir.join("flags-on.md");
    let mut md_payload_on = base_payload(&ids, &md_on, "markdown");
    md_payload_on.master_password = Some(MASTER_PASSWORD.to_string());
    md_payload_on.include_ssh_key = true;
    md_payload_on.include_totp = true;
    md_payload_on.include_notes = true;
    export_handover_from_pool(&fx.vault.pool, &fx.vault.key, &md_payload_on)
        .await
        .unwrap();
    let md_on_text = fs::read_to_string(&md_on).unwrap();
    assert!(md_on_text.contains(SERVER_SSH));
    assert!(md_on_text.contains(SERVER_TOTP));
    assert!(md_on_text.contains(SERVER_NOTES));

    // --- Encrypted HTML: excluded vs included ------------------------------
    let html_off = fx.vault.dir.join("flags-off.html");
    let mut html_payload = base_payload(&ids, &html_off, "encrypted_html");
    html_payload.handover_passphrase = Some(HANDOVER_PASSPHRASE.to_string());
    export_handover_from_pool(&fx.vault.pool, &fx.vault.key, &html_payload)
        .await
        .unwrap();
    let html_off_text = fs::read_to_string(&html_off).unwrap();
    assert!(!html_off_text.contains(SERVER_SSH));
    assert!(!html_off_text.contains(SERVER_TOTP));
    assert!(!html_off_text.contains(SERVER_NOTES));
    let doc_off = decrypt_handover_html(&html_off_text, HANDOVER_PASSPHRASE).unwrap();
    let entry_off = doc_off
        .entries
        .iter()
        .find(|entry| entry.title == SERVER_TITLE)
        .expect("server entry");
    assert!(entry_off.ssh_private_key.is_none());
    assert!(entry_off.totp.is_none());
    assert!(entry_off.notes.is_none());
    assert_eq!(entry_off.password, SERVER_PASSWORD);
    assert_eq!(entry_off.host.as_deref(), Some(SERVER_HOST));

    let html_on = fx.vault.dir.join("flags-on.html");
    let mut html_payload_on = base_payload(&ids, &html_on, "encrypted_html");
    html_payload_on.handover_passphrase = Some(HANDOVER_PASSPHRASE.to_string());
    html_payload_on.include_ssh_key = true;
    html_payload_on.include_totp = true;
    html_payload_on.include_notes = true;
    export_handover_from_pool(&fx.vault.pool, &fx.vault.key, &html_payload_on)
        .await
        .unwrap();
    let html_on_text = fs::read_to_string(&html_on).unwrap();
    // Still encrypted at rest even when included.
    assert!(!html_on_text.contains(SERVER_SSH));
    assert!(!html_on_text.contains(SERVER_TOTP));
    assert!(!html_on_text.contains(SERVER_NOTES));
    let doc_on = decrypt_handover_html(&html_on_text, HANDOVER_PASSPHRASE).unwrap();
    let entry_on = doc_on
        .entries
        .iter()
        .find(|entry| entry.title == SERVER_TITLE)
        .expect("server entry");
    assert_eq!(entry_on.ssh_private_key.as_deref(), Some(SERVER_SSH));
    assert_eq!(entry_on.totp.as_deref(), Some(SERVER_TOTP));
    assert_eq!(entry_on.notes.as_deref(), Some(SERVER_NOTES));

    let _ = fs::remove_dir_all(&fx.vault.dir);
}

fn extract_payload_json(html: &str) -> String {
    let marker = "id=\"glyph-handover-payload\"";
    let marker_pos = html.find(marker).expect("payload script tag");
    let open_end = html[marker_pos..].find('>').unwrap() + marker_pos;
    let content_start = open_end + 1;
    let close = html[content_start..].find("</script>").unwrap() + content_start;
    html[content_start..close].trim().to_string()
}

struct FreshRow {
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

async fn decrypt_all(pool: &SqlitePool, key: &[u8; 32]) -> Vec<FreshRow> {
    let rows = sqlx::query(
        "SELECT id, title, username, encrypted_password, encrypted_notes, encrypted_totp_secret, url, category, tags, host, port, db_engine, db_name, encrypted_ssh_key FROM entries",
    )
    .fetch_all(pool)
    .await
    .unwrap();
    let mut out = Vec::new();
    for row in rows {
        let id: String = row.get("id");
        let title_raw: String = row.get("title");
        let encrypted_password: String = row.get("encrypted_password");
        let dec_meta = |field: &str, col: &str| -> Option<String> {
            let raw: Option<String> = row.get(col);
            encryption::maybe_decrypt(raw, key, &encryption::entry_aad(&id, field)).unwrap()
        };
        let dec_req = |field: &str, col: &str| -> Option<String> {
            let raw: Option<String> = row.get(col);
            raw.map(|v| {
                encryption::decrypt_aad(&v, key, &encryption::entry_aad(&id, field)).unwrap()
            })
        };
        let tags_plain = dec_meta("tags", "tags");
        out.push(FreshRow {
            title: encryption::decrypt_required(
                &title_raw,
                key,
                &encryption::entry_aad(&id, "title"),
            )
            .unwrap(),
            username: dec_meta("username", "username"),
            password: encryption::decrypt_aad(
                &encrypted_password,
                key,
                &encryption::entry_aad(&id, "password"),
            )
            .unwrap(),
            notes: dec_req("notes", "encrypted_notes"),
            totp: dec_req("totp", "encrypted_totp_secret"),
            url: dec_meta("url", "url"),
            category: dec_meta("category", "category"),
            tags: glyph_lib::commands::decode_tags(tags_plain),
            host: dec_meta("host", "host"),
            port: dec_meta("port", "port"),
            db_engine: dec_meta("db_engine", "db_engine"),
            db_name: dec_meta("db_name", "db_name"),
            ssh_private_key: dec_req("ssh_key", "encrypted_ssh_key"),
        });
    }
    out
}

#[tokio::test]
async fn encrypted_html_export_is_private_self_contained_and_round_trips() {
    let fx = seed_fixture("html").await;
    let ids = vec![fx.server_id.clone(), fx.db_id.clone()];
    let html_path = fx.vault.dir.join("handover.html");

    // Passphrase policy: missing or too-short rejected before any file write.
    let mut short_payload = base_payload(&ids, &html_path, "encrypted_html");
    short_payload.handover_passphrase = Some("short".to_string());
    assert_eq!(
        export_handover_from_pool(&fx.vault.pool, &fx.vault.key, &short_payload)
            .await
            .unwrap_err(),
        "Handover passphrase must be at least 8 characters"
    );
    assert!(!html_path.exists());
    short_payload.handover_passphrase = None;
    assert_eq!(
        export_handover_from_pool(&fx.vault.pool, &fx.vault.key, &short_payload)
            .await
            .unwrap_err(),
        "Handover passphrase must be at least 8 characters"
    );
    assert!(!html_path.exists());

    // Export only the selected subset; the personal login stays behind.
    let mut payload = base_payload(&ids, &html_path, "encrypted_html");
    payload.handover_passphrase = Some(HANDOVER_PASSPHRASE.to_string());
    payload.include_ssh_key = true;
    payload.include_totp = true;
    payload.include_notes = true;
    let result = export_handover_from_pool(&fx.vault.pool, &fx.vault.key, &payload)
        .await
        .unwrap();
    assert_eq!(result.exported_count, 2);
    assert_eq!(result.format, "encrypted_html");
    assert_eq!(result.path, html_path.to_string_lossy());
    assert!(html_path.exists());
    assert_owner_only(&html_path);

    let raw = fs::read(&html_path).unwrap();
    let html = String::from_utf8(raw.clone()).unwrap();

    // Self-contained offline page: inline CSS/JS, no external resources.
    assert!(html.contains("id=\"glyph-handover-payload\""));
    assert!(html.contains("window.crypto.subtle"));
    assert!(html.contains("AES-GCM"));
    assert!(html.contains("PBKDF2"));
    assert!(!html.contains("http://"));
    assert!(!html.contains("https://"));

    // Raw bytes leak no plaintext secret or title.
    let secrets = [
        SERVER_TITLE,
        SERVER_USER,
        SERVER_PASSWORD,
        SERVER_URL,
        SERVER_HOST,
        SERVER_PORT,
        SERVER_NOTES,
        SERVER_TOTP,
        SERVER_SSH,
        DB_TITLE,
        DB_USER,
        DB_PASSWORD,
        DB_HOST,
        DB_PORT,
        DB_NAME,
        DB_NOTES,
        PERSONAL_TITLE,
        PERSONAL_PASSWORD,
    ];
    for secret in secrets {
        assert!(
            !html.contains(secret),
            "raw HTML leaked plaintext: {secret}"
        );
        assert!(
            !raw.windows(secret.len())
                .any(|window| window == secret.as_bytes()),
            "raw HTML bytes leaked plaintext: {secret}"
        );
    }

    // Envelope shape + browser-compatible AES-GCM/PBKDF2 decryption.
    let payload_json = extract_payload_json(&html);
    let envelope: serde_json::Value = serde_json::from_str(&payload_json).unwrap();
    assert_eq!(envelope["version"], 1);
    assert_eq!(envelope["kdf"], "pbkdf2-sha256");
    assert_eq!(envelope["iterations"], 600_000);
    let salt = BASE64.decode(envelope["salt"].as_str().unwrap()).unwrap();
    let iv = BASE64.decode(envelope["iv"].as_str().unwrap()).unwrap();
    let ciphertext = BASE64
        .decode(envelope["ciphertext"].as_str().unwrap())
        .unwrap();
    assert_eq!(salt.len(), 16);
    assert_eq!(iv.len(), 12);
    assert!(ciphertext.len() > 16);

    let mut derived = [0u8; 32];
    pbkdf2::pbkdf2_hmac::<sha2::Sha256>(
        HANDOVER_PASSPHRASE.as_bytes(),
        &salt,
        600_000,
        &mut derived,
    );
    let cipher = Aes256Gcm::new_from_slice(&derived).unwrap();
    let nonce = aes_gcm::Nonce::from_slice(&iv);
    let plaintext = cipher
        .decrypt(nonce, ciphertext.as_slice())
        .expect("ciphertext must decrypt with the WebCrypto-compatible envelope");
    let doc_json: serde_json::Value = serde_json::from_slice(&plaintext).unwrap();
    assert_eq!(doc_json["version"], 1);
    assert!(doc_json["exported_at"].as_str().unwrap().contains('T'));
    assert_eq!(doc_json["entries"].as_array().unwrap().len(), 2);
    assert!(doc_json["entries"][0]["password"].is_string());

    // Wrong passphrase is rejected everywhere with the stable error token.
    assert_eq!(
        decrypt_handover_html(&html, "wrong-passphrase").unwrap_err(),
        "InvalidHandoverPassphrase"
    );
    assert_eq!(
        preview_handover_html(&html, "wrong-passphrase")
            .map(|_| ())
            .unwrap_err(),
        "InvalidHandoverPassphrase"
    );

    // Right passphrase decrypts the full ops payload.
    let doc = decrypt_handover_html(&html, HANDOVER_PASSPHRASE).unwrap();
    assert_eq!(doc.version, 1);
    assert_eq!(doc.entries.len(), 2);
    assert!(doc
        .entries
        .iter()
        .all(|entry| entry.title != PERSONAL_TITLE));

    let server = doc
        .entries
        .iter()
        .find(|entry| entry.title == SERVER_TITLE)
        .expect("server entry");
    assert_eq!(server.category.as_deref(), Some("server"));
    assert_eq!(server.tags, vec!["prod".to_string(), "web".to_string()]);
    assert_eq!(server.username.as_deref(), Some(SERVER_USER));
    assert_eq!(server.password, SERVER_PASSWORD);
    assert_eq!(server.url.as_deref(), Some(SERVER_URL));
    assert_eq!(server.host.as_deref(), Some(SERVER_HOST));
    assert_eq!(server.port.as_deref(), Some(SERVER_PORT));
    assert_eq!(server.notes.as_deref(), Some(SERVER_NOTES));
    assert_eq!(server.totp.as_deref(), Some(SERVER_TOTP));
    assert_eq!(server.ssh_private_key.as_deref(), Some(SERVER_SSH));

    let database = doc
        .entries
        .iter()
        .find(|entry| entry.title == DB_TITLE)
        .expect("database entry");
    assert_eq!(database.category.as_deref(), Some("database"));
    assert_eq!(
        database.tags,
        vec!["prod".to_string(), "database".to_string()]
    );
    assert_eq!(database.username.as_deref(), Some(DB_USER));
    assert_eq!(database.password, DB_PASSWORD);
    assert_eq!(database.host.as_deref(), Some(DB_HOST));
    assert_eq!(database.port.as_deref(), Some(DB_PORT));
    assert_eq!(database.db_engine.as_deref(), Some(DB_ENGINE));
    assert_eq!(database.db_name.as_deref(), Some(DB_NAME));
    assert_eq!(database.notes.as_deref(), Some(DB_NOTES));
    assert!(database.ssh_private_key.is_none());
    assert!(database.totp.is_none());

    let preview = preview_handover_html(&html, HANDOVER_PASSPHRASE).unwrap();
    assert_eq!(preview.valid.len(), 2);
    assert!(preview.errors.is_empty());
    assert!(preview
        .valid
        .iter()
        .any(|item| item.title == SERVER_TITLE && item.has_totp));
    assert!(preview
        .valid
        .iter()
        .any(|item| item.title == DB_TITLE && !item.has_totp));

    // Import into a brand-new vault.
    let fresh_dir = tmp_dir("fresh");
    let fresh_db = fresh_dir.join("glyph.db");
    let fresh_password = "fresh vault passphrase";
    let fresh_pool = database::open_encrypted_pool(&fresh_db, fresh_password, true)
        .await
        .unwrap();
    let fresh_vault_id = uuid::Uuid::new_v4().to_string();
    let fresh_salt = encryption::generate_salt_v3();
    let fresh_hash = encryption::hash_password(fresh_password).unwrap();
    sqlx::query("INSERT INTO vaults (id, name, master_hash, key_salt) VALUES (?, ?, ?, ?)")
        .bind(&fresh_vault_id)
        .bind("Fresh Vault")
        .bind(&fresh_hash)
        .bind(&fresh_salt)
        .execute(&fresh_pool)
        .await
        .unwrap();
    let fresh_key = encryption::derive_key(fresh_password, &fresh_salt).unwrap();

    assert_eq!(
        import_handover_html_into(&fresh_pool, &fresh_key, &html, "wrong-passphrase")
            .await
            .map(|_| ())
            .unwrap_err(),
        "InvalidHandoverPassphrase"
    );
    assert_eq!(
        decrypt_all(&fresh_pool, &fresh_key).await.len(),
        0,
        "failed import must not write rows"
    );

    let imported = import_handover_html_into(&fresh_pool, &fresh_key, &html, HANDOVER_PASSPHRASE)
        .await
        .unwrap();
    assert_eq!(imported.imported, 2);
    assert_eq!(imported.skipped, 0);
    assert_eq!(imported.duplicates, 0);
    assert!(imported.rejected.is_empty());

    let rows = decrypt_all(&fresh_pool, &fresh_key).await;
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|row| row.title != PERSONAL_TITLE));

    let fresh_server = rows
        .iter()
        .find(|row| row.title == SERVER_TITLE)
        .expect("fresh server");
    assert_eq!(fresh_server.category.as_deref(), Some("server"));
    assert_eq!(fresh_server.tags, vec!["prod", "web"]);
    assert_eq!(fresh_server.username.as_deref(), Some(SERVER_USER));
    assert_eq!(fresh_server.password, SERVER_PASSWORD);
    assert_eq!(fresh_server.url.as_deref(), Some(SERVER_URL));
    assert_eq!(fresh_server.host.as_deref(), Some(SERVER_HOST));
    assert_eq!(fresh_server.port.as_deref(), Some(SERVER_PORT));
    assert_eq!(fresh_server.notes.as_deref(), Some(SERVER_NOTES));
    assert_eq!(fresh_server.totp.as_deref(), Some(SERVER_TOTP));
    assert_eq!(fresh_server.ssh_private_key.as_deref(), Some(SERVER_SSH));

    let fresh_database = rows
        .iter()
        .find(|row| row.title == DB_TITLE)
        .expect("fresh database");
    assert_eq!(fresh_database.category.as_deref(), Some("database"));
    assert_eq!(fresh_database.tags, vec!["prod", "database"]);
    assert_eq!(fresh_database.username.as_deref(), Some(DB_USER));
    assert_eq!(fresh_database.password, DB_PASSWORD);
    assert_eq!(fresh_database.host.as_deref(), Some(DB_HOST));
    assert_eq!(fresh_database.port.as_deref(), Some(DB_PORT));
    assert_eq!(fresh_database.db_engine.as_deref(), Some(DB_ENGINE));
    assert_eq!(fresh_database.db_name.as_deref(), Some(DB_NAME));
    assert_eq!(fresh_database.notes.as_deref(), Some(DB_NOTES));
    assert!(fresh_database.ssh_private_key.is_none());
    assert!(fresh_database.totp.is_none());

    // Re-importing the same package detects every entry as a duplicate.
    let repeat = import_handover_html_into(&fresh_pool, &fresh_key, &html, HANDOVER_PASSPHRASE)
        .await
        .unwrap();
    assert_eq!(repeat.imported, 0);
    assert_eq!(repeat.duplicates, 2);
    assert_eq!(repeat.skipped, 0);
    assert_eq!(repeat.rejected.len(), 2);
    assert!(repeat.rejected.iter().all(|row| row.reason == "duplicate"));
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM entries")
        .fetch_one(&fresh_pool)
        .await
        .unwrap();
    assert_eq!(count, 2, "duplicate import must not create clones");

    fresh_pool.close().await;
    let _ = fs::remove_dir_all(&fresh_dir);
    let _ = fs::remove_dir_all(&fx.vault.dir);
}
