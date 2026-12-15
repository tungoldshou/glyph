//! Ops handover export (CSV / Markdown / encrypted HTML) and encrypted HTML
//! import.
//!
//! Plaintext formats are gated behind the vault master password so an unattended
//! session cannot dump every credential to disk. The encrypted HTML format is a
//! single offline page: the payload is AES-256-GCM encrypted with a key derived
//! from a one-time passphrase via PBKDF2-HMAC-SHA256, and the inline page script
//! decrypts it with the browser's WebCrypto API (same envelope shape as
//! `window.crypto.subtle.decrypt({ name: 'AES-GCM', iv }, key, bytes)`).

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::Aes256Gcm;
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use rand::RngCore;
use sha2::Sha256;
use sqlx::Row;
use std::collections::HashSet;
use std::path::Path;
use tauri::State;
use zeroize::Zeroizing;

use crate::commands::{
    decode_tags, encode_tags, insert_entry_row, normalize_tags, ImportPreview, ImportPreviewError,
    ImportPreviewItem, ImportResult, NewEntryRow, RejectedRow,
};
use crate::database::DbState;
use crate::encryption;
use crate::state::AppState;

const KDF_PBKDF2_SHA256: &str = "pbkdf2-sha256";
const PBKDF2_ITERATIONS: u32 = 600_000;
const MIN_PBKDF2_ITERATIONS: u32 = 10_000;
const MAX_PBKDF2_ITERATIONS: u32 = 5_000_000;
const MAX_HANDOVER_FILE_BYTES: u64 = 50 * 1024 * 1024;
const MAX_REJECTED_DETAIL: usize = 200;

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportHandoverPayload {
    pub entry_ids: Vec<String>,
    pub path: String,
    pub format: String,
    #[serde(default)]
    pub include_ssh_key: bool,
    #[serde(default)]
    pub include_totp: bool,
    #[serde(default)]
    pub include_notes: bool,
    #[serde(default)]
    pub master_password: Option<String>,
    #[serde(default)]
    pub handover_passphrase: Option<String>,
}

#[derive(Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportHandoverResult {
    pub exported_count: u32,
    pub path: String,
    pub format: String,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct HandoverEntry {
    pub title: String,
    #[serde(default)]
    pub project: Option<String>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub username: Option<String>,
    pub password: String,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub host: Option<String>,
    #[serde(default)]
    pub port: Option<String>,
    #[serde(default)]
    pub db_engine: Option<String>,
    #[serde(default)]
    pub db_name: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub totp: Option<String>,
    #[serde(default)]
    pub ssh_private_key: Option<String>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct HandoverDocument {
    pub version: u32,
    pub exported_at: String,
    #[serde(default)]
    pub entries: Vec<HandoverEntry>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct HandoverEnvelope {
    version: u32,
    kdf: String,
    iterations: u32,
    salt: String,
    iv: String,
    ciphertext: String,
}

fn non_empty(value: Option<String>) -> Option<String> {
    value.filter(|v| !v.is_empty())
}

/// Pull the JSON envelope out of the `<script id="glyph-handover-payload">` tag.
fn extract_handover_payload(html: &str) -> Result<String, String> {
    let patterns = [
        "id=\"glyph-handover-payload\"",
        "id='glyph-handover-payload'",
        "id=glyph-handover-payload",
    ];
    let marker = patterns
        .iter()
        .filter_map(|pattern| html.find(pattern).map(|pos| (pos, pattern.len())))
        .min_by_key(|(pos, _)| *pos)
        .ok_or_else(|| "Invalid handover file".to_string())?;
    let marker_start = marker.0;

    let open_start = html[..marker_start]
        .rfind("<script")
        .ok_or_else(|| "Invalid handover file".to_string())?;
    let open_end_rel = html[marker_start..]
        .find('>')
        .ok_or_else(|| "Invalid handover file".to_string())?;
    let open_end = marker_start + open_end_rel;
    // The marker must be inside the opening tag, not script body text.
    if html[open_start..marker_start].contains('>') {
        return Err("Invalid handover file".into());
    }
    let content_start = open_end + 1;
    let close_rel = html[content_start..]
        .find("</script>")
        .ok_or_else(|| "Invalid handover file".to_string())?;
    let content_end = content_start + close_rel;
    let payload = html[content_start..content_end].trim();
    if payload.is_empty() {
        return Err("Invalid handover file".into());
    }
    Ok(payload.to_string())
}

fn envelope_key(passphrase: &str, salt: &[u8], iterations: u32) -> Zeroizing<[u8; 32]> {
    let mut key = Zeroizing::new([0u8; 32]);
    pbkdf2::pbkdf2_hmac::<Sha256>(passphrase.as_bytes(), salt, iterations, &mut key[..]);
    key
}

/// Decrypt and parse an encrypted HTML handover file. Wrong passphrases and
/// tampered ciphertext both surface as `InvalidHandoverPassphrase`.
pub fn decrypt_handover_html(html: &str, passphrase: &str) -> Result<HandoverDocument, String> {
    let payload_json = extract_handover_payload(html)?;
    let envelope: HandoverEnvelope =
        serde_json::from_str(&payload_json).map_err(|_| "Invalid handover file".to_string())?;
    if envelope.version != 1
        || envelope.kdf != KDF_PBKDF2_SHA256
        || !(MIN_PBKDF2_ITERATIONS..=MAX_PBKDF2_ITERATIONS).contains(&envelope.iterations)
    {
        return Err("Invalid handover file".into());
    }

    let salt = BASE64
        .decode(&envelope.salt)
        .map_err(|_| "Invalid handover file".to_string())?;
    let iv = BASE64
        .decode(&envelope.iv)
        .map_err(|_| "Invalid handover file".to_string())?;
    let ciphertext = BASE64
        .decode(&envelope.ciphertext)
        .map_err(|_| "Invalid handover file".to_string())?;
    if salt.is_empty() || iv.len() != 12 || ciphertext.is_empty() {
        return Err("Invalid handover file".into());
    }

    let passphrase = Zeroizing::new(passphrase.to_string());
    let key = envelope_key(&passphrase, &salt, envelope.iterations);
    let cipher =
        Aes256Gcm::new_from_slice(&key[..]).map_err(|_| "Invalid handover file".to_string())?;
    let nonce = aes_gcm::Nonce::from_slice(&iv);
    let plaintext = cipher
        .decrypt(nonce, ciphertext.as_ref())
        .map_err(|_| "InvalidHandoverPassphrase".to_string())?;
    let plaintext = Zeroizing::new(plaintext);
    let doc: HandoverDocument =
        serde_json::from_slice(&plaintext[..]).map_err(|_| "Invalid handover file".to_string())?;
    if doc.version != 1 {
        return Err("Invalid handover file".into());
    }
    Ok(doc)
}

/// Read a handover file off disk after the same regular-file / 50 MB checks the
/// CSV importer uses.
fn read_handover_file(path: &Path) -> Result<String, String> {
    let meta = std::fs::metadata(path).map_err(crate::errors::redact_io)?;
    if !meta.is_file() {
        return Err("Not a regular file".into());
    }
    if meta.len() > MAX_HANDOVER_FILE_BYTES {
        return Err("File too large (50 MB max)".into());
    }
    std::fs::read_to_string(path).map_err(crate::errors::redact_io)
}

fn decrypt_row_to_handover(
    row: &sqlx::sqlite::SqliteRow,
    key: &[u8; 32],
    include_ssh_key: bool,
    include_totp: bool,
    include_notes: bool,
) -> Result<HandoverEntry, String> {
    let id: String = row.get("id");
    let title_raw: String = row.get("title");
    let title =
        encryption::decrypt_required(&title_raw, key, &encryption::entry_aad(&id, "title"))?;
    let username = encryption::maybe_decrypt(
        row.get("username"),
        key,
        &encryption::entry_aad(&id, "username"),
    )?;
    let encrypted_password: String = row.get("encrypted_password");
    let password = encryption::decrypt_aad(
        &encrypted_password,
        key,
        &encryption::entry_aad(&id, "password"),
    )?;
    let url = encryption::maybe_decrypt(row.get("url"), key, &encryption::entry_aad(&id, "url"))?;
    let project_id: Option<String> = row.get("project_id");
    let project_name_raw: Option<String> = row.get("project_name");
    let project = match project_id {
        Some(pid) => non_empty(encryption::maybe_decrypt(
            project_name_raw,
            key,
            &encryption::entry_aad(&pid, "name"),
        )?),
        None => None,
    };
    let category = encryption::maybe_decrypt(
        row.get("category"),
        key,
        &encryption::entry_aad(&id, "category"),
    )?;
    let tags_plain =
        encryption::maybe_decrypt(row.get("tags"), key, &encryption::entry_aad(&id, "tags"))?;
    let host =
        encryption::maybe_decrypt(row.get("host"), key, &encryption::entry_aad(&id, "host"))?;
    let port =
        encryption::maybe_decrypt(row.get("port"), key, &encryption::entry_aad(&id, "port"))?;
    let db_engine = encryption::maybe_decrypt(
        row.get("db_engine"),
        key,
        &encryption::entry_aad(&id, "db_engine"),
    )?;
    let db_name = encryption::maybe_decrypt(
        row.get("db_name"),
        key,
        &encryption::entry_aad(&id, "db_name"),
    )?;

    let notes = if include_notes {
        let encrypted: Option<String> = row.get("encrypted_notes");
        match encrypted {
            Some(enc) => Some(encryption::decrypt_aad(
                &enc,
                key,
                &encryption::entry_aad(&id, "notes"),
            )?),
            None => None,
        }
    } else {
        None
    };
    let totp = if include_totp {
        let encrypted: Option<String> = row.get("encrypted_totp_secret");
        match encrypted {
            Some(enc) => Some(encryption::decrypt_aad(
                &enc,
                key,
                &encryption::entry_aad(&id, "totp"),
            )?),
            None => None,
        }
    } else {
        None
    };
    let ssh_private_key = if include_ssh_key {
        let encrypted: Option<String> = row.get("encrypted_ssh_key");
        match encrypted {
            Some(enc) => Some(encryption::decrypt_aad(
                &enc,
                key,
                &encryption::entry_aad(&id, "ssh_key"),
            )?),
            None => None,
        }
    } else {
        None
    };

    Ok(HandoverEntry {
        title,
        project,
        category: non_empty(category),
        tags: decode_tags(tags_plain),
        username: non_empty(username),
        password,
        url: non_empty(url),
        host: non_empty(host),
        port: non_empty(port),
        db_engine: non_empty(db_engine),
        db_name: non_empty(db_name),
        notes: non_empty(notes),
        totp: non_empty(totp),
        ssh_private_key: non_empty(ssh_private_key),
    })
}

/// Core export path, with Tauri state stripped out so integration tests can
/// exercise it against a real encrypted pool.
pub async fn export_handover_from_pool(
    pool: &sqlx::SqlitePool,
    key: &[u8; 32],
    payload: &ExportHandoverPayload,
) -> Result<ExportHandoverResult, String> {
    if payload.entry_ids.is_empty() {
        return Err("No entries selected".into());
    }
    let format_kind = payload.format.as_str();
    if !matches!(format_kind, "encrypted_html" | "markdown" | "csv") {
        return Err("Unsupported export format".into());
    }

    let master_password = Zeroizing::new(payload.master_password.clone().unwrap_or_default());
    let handover_passphrase =
        Zeroizing::new(payload.handover_passphrase.clone().unwrap_or_default());

    match format_kind {
        "markdown" | "csv" => {
            let hash: Option<String> = sqlx::query_scalar("SELECT master_hash FROM vaults LIMIT 1")
                .fetch_optional(pool)
                .await
                .map_err(crate::errors::redact_db)?;
            let Some(hash) = hash else {
                return Err("Vault not initialized".into());
            };
            if master_password.is_empty() || !encryption::verify_password(&master_password, &hash) {
                return Err("InvalidMasterPassword".into());
            }
        }
        "encrypted_html" => {
            if handover_passphrase.trim().is_empty()
                || handover_passphrase.trim().chars().count() < 8
            {
                return Err("Handover passphrase must be at least 8 characters".into());
            }
        }
        _ => unreachable!(),
    }

    let wanted: HashSet<&str> = payload.entry_ids.iter().map(String::as_str).collect();
    let rows = sqlx::query(
        "SELECT e.id, e.title, e.username, e.encrypted_password, e.encrypted_notes, e.encrypted_totp_secret, e.url, e.category, e.tags, e.host, e.port, e.db_engine, e.db_name, e.encrypted_ssh_key, e.project_id, p.name AS project_name FROM entries e LEFT JOIN projects p ON p.id = e.project_id WHERE e.deleted_at IS NULL",
    )
    .fetch_all(pool)
    .await
    .map_err(crate::errors::redact_db)?;

    let mut entries: Vec<HandoverEntry> = Vec::new();
    for row in &rows {
        let id: String = row.get("id");
        if !wanted.contains(id.as_str()) {
            continue;
        }
        entries.push(decrypt_row_to_handover(
            row,
            key,
            payload.include_ssh_key,
            payload.include_totp,
            payload.include_notes,
        )?);
    }
    if entries.is_empty() {
        return Err("No matching entries found".into());
    }

    entries.sort_by(|a, b| {
        let ca = a.category.as_deref().unwrap_or("").to_lowercase();
        let cb = b.category.as_deref().unwrap_or("").to_lowercase();
        ca.cmp(&cb)
            .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
            .then_with(|| a.title.cmp(&b.title))
    });

    let exported_at = chrono::Utc::now().to_rfc3339();
    let output = match format_kind {
        "csv" => render_csv(&entries)?,
        "markdown" => render_markdown(&entries, &exported_at),
        "encrypted_html" => render_encrypted_html(&entries, &exported_at, &handover_passphrase)?,
        _ => unreachable!(),
    };

    let dest = Path::new(&payload.path);
    std::fs::write(dest, output.as_bytes()).map_err(crate::errors::redact_io)?;
    crate::backup::restrict_file_perms(dest).map_err(crate::errors::redact_io)?;

    Ok(ExportHandoverResult {
        exported_count: entries.len() as u32,
        path: payload.path.clone(),
        format: payload.format.clone(),
    })
}

fn render_csv(entries: &[HandoverEntry]) -> Result<String, String> {
    let mut wtr = csv::Writer::from_writer(vec![]);
    wtr.write_record([
        "title",
        "username",
        "password",
        "notes",
        "totp",
        "url",
        "category",
        "tags",
        "host",
        "port",
        "db_engine",
        "db_name",
        "ssh_private_key",
        "project",
    ])
    .map_err(crate::errors::redact_db)?;

    for entry in entries {
        wtr.write_record([
            entry.title.as_str(),
            entry.username.as_deref().unwrap_or(""),
            entry.password.as_str(),
            entry.notes.as_deref().unwrap_or(""),
            entry.totp.as_deref().unwrap_or(""),
            entry.url.as_deref().unwrap_or(""),
            entry.category.as_deref().unwrap_or(""),
            &entry.tags.join("; "),
            entry.host.as_deref().unwrap_or(""),
            entry.port.as_deref().unwrap_or(""),
            entry.db_engine.as_deref().unwrap_or(""),
            entry.db_name.as_deref().unwrap_or(""),
            entry.ssh_private_key.as_deref().unwrap_or(""),
            entry.project.as_deref().unwrap_or(""),
        ])
        .map_err(crate::errors::redact_db)?;
    }

    let bytes = wtr.into_inner().map_err(crate::errors::redact_db)?;
    String::from_utf8(bytes).map_err(crate::errors::redact_db)
}

fn category_group(category: Option<&str>) -> &'static str {
    match category.unwrap_or("").trim().to_ascii_lowercase().as_str() {
        "server" | "servers" => "Servers",
        "database" | "databases" => "Databases",
        "login" | "logins" | "password" => "Logins",
        "note" | "notes" | "secure_note" | "secure-note" | "secure_notes" => "Secure Notes",
        _ => "Other",
    }
}

fn is_shell_safe(value: &str) -> bool {
    !value.is_empty()
        && value.chars().all(|c| {
            c.is_ascii_alphanumeric()
                || matches!(c, '_' | '@' | '%' | '+' | '=' | ':' | ',' | '.' | '/' | '-')
        })
}

fn shell_quote_single(value: &str) -> String {
    if value.is_empty() {
        return "''".to_string();
    }
    if is_shell_safe(value) {
        return value.to_string();
    }
    format!("'{}'", value.replace('\'', "'\\''"))
}

/// Build a copy-pasteable, passwordless shell command for server/database
/// entries. Mirrors `src/lib/ops.ts` so the handover doc and the app agree.
fn build_safe_cli_command(entry: &HandoverEntry) -> Option<String> {
    let host = entry.host.as_deref().unwrap_or("").trim();
    if host.is_empty() {
        return None;
    }
    let category = entry
        .category
        .as_deref()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let port = entry.port.as_deref().unwrap_or("").trim();
    let username = entry.username.as_deref().unwrap_or("").trim();
    let db_name = entry.db_name.as_deref().unwrap_or("").trim();
    let engine = entry
        .db_engine
        .as_deref()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let quoted_host = shell_quote_single(host);

    if category == "server" {
        let target = if username.is_empty() {
            host.to_string()
        } else {
            format!("{username}@{host}")
        };
        let mut parts = vec!["ssh".to_string(), shell_quote_single(&target)];
        if !port.is_empty() && port != "22" {
            parts.push("-p".to_string());
            parts.push(shell_quote_single(port));
        }
        return Some(parts.join(" "));
    }
    if category != "database" {
        return None;
    }

    let parts: Vec<String> = match engine.as_str() {
        "mysql" => {
            let effective_port = if port.is_empty() { "3306" } else { port };
            let mut parts = vec![
                "mysql".to_string(),
                "-h".to_string(),
                quoted_host.clone(),
                "-P".to_string(),
                shell_quote_single(effective_port),
            ];
            if !username.is_empty() {
                parts.push("-u".to_string());
                parts.push(shell_quote_single(username));
            }
            parts.push("-p".to_string());
            if !db_name.is_empty() {
                parts.push(shell_quote_single(db_name));
            }
            parts
        }
        "postgresql" => {
            let effective_port = if port.is_empty() { "5432" } else { port };
            let mut parts = vec![
                "psql".to_string(),
                "-h".to_string(),
                quoted_host.clone(),
                "-p".to_string(),
                shell_quote_single(effective_port),
            ];
            if !username.is_empty() {
                parts.push("-U".to_string());
                parts.push(shell_quote_single(username));
            }
            if !db_name.is_empty() {
                parts.push("-d".to_string());
                parts.push(shell_quote_single(db_name));
            }
            parts
        }
        "redis" => {
            let effective_port = if port.is_empty() { "6379" } else { port };
            let mut parts = vec![
                "redis-cli".to_string(),
                "-h".to_string(),
                quoted_host.clone(),
                "-p".to_string(),
                shell_quote_single(effective_port),
            ];
            if !username.is_empty() {
                parts.push("--user".to_string());
                parts.push(shell_quote_single(username));
            }
            parts.push("--askpass".to_string());
            parts
        }
        "mongodb" => {
            let effective_port = if port.is_empty() { "27017" } else { port };
            let suffix = if db_name.is_empty() {
                String::new()
            } else {
                format!("/{db_name}")
            };
            let uri = format!("mongodb://{host}:{effective_port}{suffix}");
            let mut parts = vec!["mongosh".to_string(), shell_quote_single(&uri)];
            if !username.is_empty() {
                parts.push("--username".to_string());
                parts.push(shell_quote_single(username));
            }
            parts
        }
        "sqlserver" => {
            let effective_port = if port.is_empty() { "1433" } else { port };
            let server = format!("{host},{effective_port}");
            let mut parts = vec![
                "sqlcmd".to_string(),
                "-S".to_string(),
                shell_quote_single(&server),
            ];
            if !username.is_empty() {
                parts.push("-U".to_string());
                parts.push(shell_quote_single(username));
            }
            if !db_name.is_empty() {
                parts.push("-d".to_string());
                parts.push(shell_quote_single(db_name));
            }
            parts
        }
        "oracle" => {
            let effective_port = if port.is_empty() { "1521" } else { port };
            let suffix = if db_name.is_empty() {
                String::new()
            } else {
                format!("/{db_name}")
            };
            let connect = format!("@//{host}:{effective_port}{suffix}");
            let target = if username.is_empty() {
                connect
            } else {
                format!("{username}{connect}")
            };
            vec!["sqlplus".to_string(), shell_quote_single(&target)]
        }
        "clickhouse" => {
            let effective_port = if port.is_empty() { "9000" } else { port };
            let mut parts = vec![
                "clickhouse-client".to_string(),
                "--host".to_string(),
                quoted_host.clone(),
                "--port".to_string(),
                shell_quote_single(effective_port),
            ];
            if !username.is_empty() {
                parts.push("--user".to_string());
                parts.push(shell_quote_single(username));
            }
            parts.push("--ask-password".to_string());
            if !db_name.is_empty() {
                parts.push("--database".to_string());
                parts.push(shell_quote_single(db_name));
            }
            parts
        }
        _ => {
            let target = if port.is_empty() {
                host.to_string()
            } else {
                format!("{host}:{port}")
            };
            return Some(shell_quote_single(&target));
        }
    };
    Some(parts.join(" "))
}

/// Wrap `content` in a backtick fence longer than any backtick run inside it so
/// embedded triple backticks cannot break out of the block.
fn fenced_block(lang: &str, content: &str) -> String {
    let mut max_run = 0usize;
    let mut run = 0usize;
    for ch in content.chars() {
        if ch == '`' {
            run += 1;
            max_run = max_run.max(run);
        } else {
            run = 0;
        }
    }
    let fence = "`".repeat(max_run.max(2) + 1);
    format!("{fence}{lang}\n{content}\n{fence}")
}

fn render_markdown(entries: &[HandoverEntry], exported_at: &str) -> String {
    let mut out = String::new();
    out.push_str("# Ops Handover\n\n");
    out.push_str(&format!("- **Exported at:** {exported_at}\n"));
    out.push_str(&format!("- **Entries:** {}\n\n", entries.len()));
    out.push_str(
        "> Contains credentials. Store securely and delete temporary copies after handover.\n\n",
    );

    for group in ["Servers", "Databases", "Logins", "Secure Notes", "Other"] {
        let mut group_entries: Vec<&HandoverEntry> = entries
            .iter()
            .filter(|entry| category_group(entry.category.as_deref()) == group)
            .collect();
        if group_entries.is_empty() {
            continue;
        }
        group_entries.sort_by(|a, b| {
            a.title
                .to_lowercase()
                .cmp(&b.title.to_lowercase())
                .then_with(|| a.title.cmp(&b.title))
        });
        out.push_str(&format!("## {group}\n\n"));
        for entry in group_entries {
            render_markdown_entry(&mut out, entry);
        }
    }
    out
}

fn render_markdown_entry(out: &mut String, entry: &HandoverEntry) {
    let title = entry.title.replace(['\r', '\n'], " ");
    out.push_str(&format!("### {title}\n\n"));

    let mut meta_lines: Vec<String> = Vec::new();
    if let Some(project) = entry.project.as_deref().filter(|s| !s.trim().is_empty()) {
        meta_lines.push(format!("- **Project:** {project}"));
    }
    if let Some(cat) = entry.category.as_deref().filter(|s| !s.trim().is_empty()) {
        meta_lines.push(format!("- **Category:** {cat}"));
    }
    if !entry.tags.is_empty() {
        meta_lines.push(format!("- **Tags:** {}", entry.tags.join(", ")));
    }
    if let Some(username) = entry.username.as_deref().filter(|s| !s.is_empty()) {
        meta_lines.push(format!("- **Username:** {username}"));
    }
    if let Some(url) = entry.url.as_deref().filter(|s| !s.is_empty()) {
        meta_lines.push(format!("- **URL:** {url}"));
    }
    if let Some(host) = entry.host.as_deref().filter(|s| !s.is_empty()) {
        meta_lines.push(format!("- **Host:** {host}"));
    }
    if let Some(port) = entry.port.as_deref().filter(|s| !s.is_empty()) {
        meta_lines.push(format!("- **Port:** {port}"));
    }
    if let Some(engine) = entry.db_engine.as_deref().filter(|s| !s.is_empty()) {
        meta_lines.push(format!("- **Database Engine:** {engine}"));
    }
    if let Some(name) = entry.db_name.as_deref().filter(|s| !s.is_empty()) {
        meta_lines.push(format!("- **Database Name:** {name}"));
    }
    if !meta_lines.is_empty() {
        out.push_str(&meta_lines.join("\n"));
        out.push_str("\n\n");
    }

    if let Some(command) = build_safe_cli_command(entry) {
        out.push_str("**Connection command (password not included):**\n\n");
        out.push_str(&fenced_block("bash", &command));
        out.push_str("\n\n");
    }

    out.push_str("**Credentials:**\n\n");
    let mut credentials = String::new();
    if let Some(username) = entry.username.as_deref().filter(|s| !s.is_empty()) {
        credentials.push_str(&format!("Username: {username}\n"));
    }
    credentials.push_str(&format!("Password: {}\n", entry.password));
    out.push_str(&fenced_block("text", credentials.trim_end_matches('\n')));
    out.push_str("\n\n");

    if let Some(notes) = entry.notes.as_deref().filter(|s| !s.is_empty()) {
        out.push_str("**Notes:**\n\n");
        out.push_str(&fenced_block("text", notes));
        out.push_str("\n\n");
    }
    if let Some(totp) = entry.totp.as_deref().filter(|s| !s.is_empty()) {
        out.push_str("**TOTP Secret:**\n\n");
        out.push_str(&fenced_block("text", totp));
        out.push_str("\n\n");
    }
    if let Some(key) = entry.ssh_private_key.as_deref().filter(|s| !s.is_empty()) {
        out.push_str("**SSH Private Key:**\n\n");
        out.push_str(&fenced_block("text", key));
        out.push_str("\n\n");
    }
}

fn escape_html(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

fn render_encrypted_html(
    entries: &[HandoverEntry],
    exported_at: &str,
    passphrase: &str,
) -> Result<String, String> {
    let document = HandoverDocument {
        version: 1,
        exported_at: exported_at.to_string(),
        entries: entries.to_vec(),
    };
    let plaintext =
        Zeroizing::new(serde_json::to_string(&document).map_err(|_| "CryptoError".to_string())?);

    let mut salt = [0u8; 16];
    let mut iv = [0u8; 12];
    rand::rngs::OsRng.fill_bytes(&mut salt);
    rand::rngs::OsRng.fill_bytes(&mut iv);

    let key = envelope_key(passphrase, &salt, PBKDF2_ITERATIONS);
    let cipher = Aes256Gcm::new_from_slice(&key[..]).map_err(|_| "CryptoError".to_string())?;
    let nonce = aes_gcm::Nonce::from_slice(&iv);
    let ciphertext = cipher
        .encrypt(nonce, plaintext.as_bytes())
        .map_err(|_| "CryptoError".to_string())?;

    let envelope = HandoverEnvelope {
        version: 1,
        kdf: KDF_PBKDF2_SHA256.to_string(),
        iterations: PBKDF2_ITERATIONS,
        salt: BASE64.encode(salt),
        iv: BASE64.encode(iv),
        ciphertext: BASE64.encode(ciphertext),
    };
    let envelope_json = serde_json::to_string(&envelope)
        .map_err(|_| "CryptoError".to_string())?
        .replace("</", "<\\/");

    let html = HANDOVER_HTML_TEMPLATE
        .replace("__GLYPH_EXPORTED_AT__", &escape_html(exported_at))
        .replace("__GLYPH_HANDOVER_PAYLOAD__", &envelope_json);
    Ok(html)
}

/// Preview entries inside an encrypted HTML handover file without writing
/// anything to the vault.
pub fn preview_handover_html(html: &str, passphrase: &str) -> Result<ImportPreview, String> {
    let doc = decrypt_handover_html(html, passphrase)?;
    let mut valid = Vec::new();
    let mut errors = Vec::new();
    for (idx, entry) in doc.entries.iter().enumerate() {
        let row = idx + 1;
        let title = entry.title.trim().to_string();
        if title.is_empty() {
            errors.push(ImportPreviewError {
                row,
                message: "Title is empty".into(),
            });
            continue;
        }
        let has_ssh_key = entry
            .ssh_private_key
            .as_deref()
            .map(|k| !k.trim().is_empty())
            .unwrap_or(false);
        let is_note_with_body = entry
            .category
            .as_deref()
            .map(|c| c.eq_ignore_ascii_case("secure_note"))
            .unwrap_or(false)
            && entry
                .notes
                .as_deref()
                .map(|n| !n.trim().is_empty())
                .unwrap_or(false);
        if entry.password.is_empty() && !has_ssh_key && !is_note_with_body {
            errors.push(ImportPreviewError {
                row,
                message: "Password is empty".into(),
            });
            continue;
        }
        valid.push(ImportPreviewItem {
            title,
            username: non_empty(entry.username.clone()),
            url: non_empty(entry.url.clone()),
            category: non_empty(entry.category.clone()),
            has_totp: entry
                .totp
                .as_deref()
                .map(|t| !t.is_empty())
                .unwrap_or(false),
        });
    }
    Ok(ImportPreview { valid, errors })
}

type EntryIdentity = (
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
);

fn identity(
    title: &str,
    username: &Option<String>,
    url: &Option<String>,
    host: &Option<String>,
    password: &Option<String>,
) -> EntryIdentity {
    (
        title.to_string(),
        username.clone(),
        url.clone(),
        host.clone(),
        password.clone(),
    )
}

fn push_rejected(
    rejected: &mut Vec<RejectedRow>,
    line: u32,
    reason: &str,
    title: &str,
    username: &Option<String>,
    url: &Option<String>,
) {
    if rejected.len() >= MAX_REJECTED_DETAIL {
        return;
    }
    rejected.push(RejectedRow {
        line,
        reason: reason.to_string(),
        title: title.to_string(),
        username: username.clone(),
        url: url.clone(),
    });
}

/// Import the decrypted entries of an encrypted HTML handover file into `pool`
/// using the same 5-tuple dedupe key as the CSV importer.
pub async fn import_handover_html_into(
    pool: &sqlx::SqlitePool,
    key: &[u8; 32],
    html: &str,
    passphrase: &str,
) -> Result<ImportResult, String> {
    let doc = decrypt_handover_html(html, passphrase)?;
    let vault_id: String = sqlx::query_scalar("SELECT id FROM vaults LIMIT 1")
        .fetch_one(pool)
        .await
        .map_err(crate::errors::redact_db)?;

    let existing =
        sqlx::query("SELECT id, title, username, url, host, encrypted_password FROM entries")
            .fetch_all(pool)
            .await
            .map_err(crate::errors::redact_db)?;
    let mut seen: HashSet<EntryIdentity> = HashSet::with_capacity(existing.len());
    for row in existing {
        let id: String = row.get("id");
        let title_raw: String = row.get("title");
        let username_raw: Option<String> = row.get("username");
        let url_raw: Option<String> = row.get("url");
        let host_raw: Option<String> = row.get("host");
        let encrypted_password: String = row.get("encrypted_password");

        let title =
            encryption::decrypt_required(&title_raw, key, &encryption::entry_aad(&id, "title"))
                .unwrap_or_else(|_| title_raw.clone());
        let username =
            encryption::maybe_decrypt(username_raw, key, &encryption::entry_aad(&id, "username"))
                .unwrap_or(None);
        let url = encryption::maybe_decrypt(url_raw, key, &encryption::entry_aad(&id, "url"))
            .unwrap_or(None);
        let host = encryption::maybe_decrypt(host_raw, key, &encryption::entry_aad(&id, "host"))
            .unwrap_or(None);
        let password = encryption::decrypt_aad(
            &encrypted_password,
            key,
            &encryption::entry_aad(&id, "password"),
        )
        .ok();
        seen.insert(identity(&title, &username, &url, &host, &password));
    }

    let mut imported: u32 = 0;
    let mut skipped: u32 = 0;
    let mut duplicates: u32 = 0;
    let mut rejected: Vec<RejectedRow> = Vec::new();
    let mut project_ids: std::collections::HashMap<String, String> =
        crate::commands::list_projects_in_pool(pool, key)
            .await?
            .into_iter()
            .filter(|p| !p.name.trim().is_empty())
            .map(|p| (p.name, p.id))
            .collect();
    let mut default_project: Option<String> = None;
    let mut tx = pool.begin().await.map_err(crate::errors::redact_db)?;

    for (idx, entry) in doc.entries.iter().enumerate() {
        let line = idx as u32 + 1;
        let title = entry.title.trim().to_string();
        let username = non_empty(entry.username.clone());
        let url = non_empty(entry.url.clone());
        let host = non_empty(entry.host.clone());

        if title.is_empty() {
            skipped += 1;
            push_rejected(
                &mut rejected,
                line,
                "missing-title",
                &title,
                &username,
                &url,
            );
            continue;
        }
        let password_clear = Zeroizing::new(entry.password.clone());
        let has_ssh_key = entry
            .ssh_private_key
            .as_deref()
            .map(|k| !k.trim().is_empty())
            .unwrap_or(false);
        let is_note_with_body = entry
            .category
            .as_deref()
            .map(|c| c.eq_ignore_ascii_case("secure_note"))
            .unwrap_or(false)
            && entry
                .notes
                .as_deref()
                .map(|n| !n.trim().is_empty())
                .unwrap_or(false);
        if password_clear.is_empty() && !has_ssh_key && !is_note_with_body {
            skipped += 1;
            push_rejected(
                &mut rejected,
                line,
                "missing-password",
                &title,
                &username,
                &url,
            );
            continue;
        }

        let incoming = identity(
            &title,
            &username,
            &url,
            &host,
            &Some(password_clear.to_string()),
        );
        if !seen.insert(incoming) {
            duplicates += 1;
            push_rejected(&mut rejected, line, "duplicate", &title, &username, &url);
            continue;
        }

        let notes_clear = non_empty(entry.notes.clone()).map(Zeroizing::new);
        let totp_secret_clear = non_empty(entry.totp.clone()).map(Zeroizing::new);
        let category = non_empty(entry.category.clone());
        let tags = normalize_tags(&entry.tags);
        let port = non_empty(entry.port.clone());
        let db_engine = non_empty(entry.db_engine.clone());
        let db_name = non_empty(entry.db_name.clone());
        let ssh_private_key_clear = non_empty(entry.ssh_private_key.clone())
            .filter(|s| !s.trim().is_empty())
            .map(Zeroizing::new);
        let requested_project = non_empty(entry.project.clone())
            .map(|p| p.trim().to_string())
            .filter(|p| !p.is_empty());
        let project_id = match requested_project {
            Some(name) => {
                if let Some(pid) = project_ids.get(&name) {
                    pid.clone()
                } else {
                    let pid = uuid::Uuid::new_v4().to_string();
                    let enc_name = encryption::maybe_encrypt(
                        &Some(name.clone()),
                        key,
                        &encryption::entry_aad(&pid, "name"),
                    )?;
                    let now = chrono::Utc::now().to_rfc3339();
                    sqlx::query(
                        "INSERT INTO projects (id, vault_id, name, created_at, updated_at) VALUES (?, ?, ?, ?, ?)",
                    )
                    .bind(&pid)
                    .bind(&vault_id)
                    .bind(&enc_name)
                    .bind(&now)
                    .bind(&now)
                    .execute(&mut *tx)
                    .await
                    .map_err(crate::errors::redact_db)?;
                    project_ids.insert(name, pid.clone());
                    pid
                }
            }
            None => match &default_project {
                Some(pid) => pid.clone(),
                None => {
                    let pid = crate::commands::default_project_id(&mut *tx, &vault_id).await?;
                    default_project = Some(pid.clone());
                    pid
                }
            },
        };

        let id = uuid::Uuid::new_v4().to_string();
        let encrypted_password = encryption::encrypt_aad(
            &password_clear,
            key,
            &encryption::entry_aad(&id, "password"),
        )?;
        let encrypted_notes = match notes_clear {
            Some(n) => Some(encryption::encrypt_aad(
                &n,
                key,
                &encryption::entry_aad(&id, "notes"),
            )?),
            None => None,
        };
        let encrypted_totp_secret = match totp_secret_clear {
            Some(t) => Some(encryption::encrypt_aad(
                &t,
                key,
                &encryption::entry_aad(&id, "totp"),
            )?),
            None => None,
        };
        let enc_title =
            encryption::encrypt_required(&title, key, &encryption::entry_aad(&id, "title"))?;
        let enc_username =
            encryption::maybe_encrypt(&username, key, &encryption::entry_aad(&id, "username"))?;
        let enc_url = encryption::maybe_encrypt(&url, key, &encryption::entry_aad(&id, "url"))?;
        let enc_category =
            encryption::maybe_encrypt(&category, key, &encryption::entry_aad(&id, "category"))?;
        let enc_tags = encryption::maybe_encrypt(
            &encode_tags(&tags),
            key,
            &encryption::entry_aad(&id, "tags"),
        )?;
        let enc_host = encryption::maybe_encrypt(&host, key, &encryption::entry_aad(&id, "host"))?;
        let enc_port = encryption::maybe_encrypt(&port, key, &encryption::entry_aad(&id, "port"))?;
        let enc_db_engine =
            encryption::maybe_encrypt(&db_engine, key, &encryption::entry_aad(&id, "db_engine"))?;
        let enc_db_name =
            encryption::maybe_encrypt(&db_name, key, &encryption::entry_aad(&id, "db_name"))?;
        let encrypted_ssh_key = match &ssh_private_key_clear {
            Some(k) => Some(encryption::encrypt_aad(
                k.as_str(),
                key,
                &encryption::entry_aad(&id, "ssh_key"),
            )?),
            None => None,
        };

        insert_entry_row(
            &mut *tx,
            &NewEntryRow {
                id,
                vault_id: vault_id.clone(),
                title: enc_title,
                username: enc_username,
                encrypted_password,
                encrypted_notes,
                encrypted_totp_secret,
                url: enc_url,
                category: enc_category,
                is_favorite: false,
                tags: enc_tags,
                host: enc_host,
                port: enc_port,
                db_engine: enc_db_engine,
                db_name: enc_db_name,
                encrypted_ssh_key,
                project_id: Some(project_id),
            },
        )
        .await?;
        imported += 1;
    }

    tx.commit().await.map_err(crate::errors::redact_db)?;
    Ok(ImportResult {
        imported,
        skipped,
        duplicates,
        rejected,
    })
}

#[tauri::command]
pub async fn export_handover(
    payload: ExportHandoverPayload,
    db: State<'_, DbState>,
    state: State<'_, AppState>,
) -> Result<ExportHandoverResult, String> {
    let key = state.require_key()?;
    let pool = db.get()?;
    export_handover_from_pool(&pool, key.as_bytes(), &payload).await
}

#[tauri::command]
pub async fn preview_import_handover(
    path: String,
    passphrase: String,
    state: State<'_, AppState>,
) -> Result<ImportPreview, String> {
    state.require_authenticated()?;
    let html = Zeroizing::new(read_handover_file(Path::new(&path))?);
    let passphrase = Zeroizing::new(passphrase);
    preview_handover_html(&html, &passphrase)
}

#[tauri::command]
pub async fn import_handover(
    path: String,
    passphrase: String,
    db: State<'_, DbState>,
    state: State<'_, AppState>,
) -> Result<ImportResult, String> {
    let key = state.require_key()?;
    let pool = db.get()?;
    let html = Zeroizing::new(read_handover_file(Path::new(&path))?);
    let passphrase = Zeroizing::new(passphrase);
    import_handover_html_into(&pool, key.as_bytes(), &html, &passphrase).await
}

const HANDOVER_HTML_TEMPLATE: &str = r##"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Glyph Handover</title>
<style>
  :root {
    color-scheme: light dark;
    --bg: #f5f6f8;
    --surface: #ffffff;
    --surface-2: #f0f2f5;
    --text: #1c1f24;
    --muted: #5c6470;
    --border: #dde1e7;
    --accent: #2563eb;
    --accent-text: #ffffff;
    --danger: #b42318;
    --code-bg: #eef1f5;
    --shadow: 0 1px 2px rgba(16, 24, 40, 0.06), 0 4px 16px rgba(16, 24, 40, 0.06);
  }
  @media (prefers-color-scheme: dark) {
    :root {
      --bg: #101216;
      --surface: #181b21;
      --surface-2: #1f232b;
      --text: #e8ebf0;
      --muted: #9aa3b2;
      --border: #2c323d;
      --accent: #60a5fa;
      --accent-text: #0b1220;
      --danger: #f87171;
      --code-bg: #14171c;
      --shadow: 0 1px 2px rgba(0, 0, 0, 0.4), 0 6px 20px rgba(0, 0, 0, 0.3);
    }
  }
  * { box-sizing: border-box; }
  [hidden] { display: none !important; }
  body {
    margin: 0;
    background: var(--bg);
    color: var(--text);
    font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, "Helvetica Neue", Arial, sans-serif;
    line-height: 1.5;
  }
  .wrap { max-width: 980px; margin: 0 auto; padding: 24px 16px 64px; }
  .top { display: flex; justify-content: space-between; align-items: baseline; gap: 12px; margin-bottom: 20px; flex-wrap: wrap; }
  .brand { font-weight: 700; font-size: 18px; letter-spacing: -0.01em; }
  .meta { color: var(--muted); font-size: 13px; }
  .card {
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 14px;
    padding: 28px;
    box-shadow: var(--shadow);
    max-width: 520px;
    margin: 48px auto 0;
  }
  .card h1 { margin: 0 0 8px; font-size: 20px; }
  .hint { color: var(--muted); font-size: 14px; margin: 0 0 18px; }
  .error { color: var(--danger); font-size: 14px; min-height: 20px; margin: 12px 0 0; }
  form { display: flex; gap: 8px; flex-wrap: wrap; }
  input[type="password"], input[type="search"] {
    flex: 1 1 220px;
    min-width: 0;
    background: var(--surface-2);
    color: var(--text);
    border: 1px solid var(--border);
    border-radius: 9px;
    padding: 10px 12px;
    font: inherit;
    font-size: 14px;
    outline: none;
  }
  input:focus { border-color: var(--accent); }
  .btn, button {
    background: var(--surface-2);
    color: var(--text);
    border: 1px solid var(--border);
    border-radius: 8px;
    padding: 8px 12px;
    font: inherit;
    font-size: 13px;
    cursor: pointer;
  }
  .btn:hover, button:hover { border-color: var(--accent); }
  button[type="submit"] { background: var(--accent); color: var(--accent-text); border-color: transparent; font-weight: 600; padding: 10px 18px; }
  button:disabled { opacity: 0.6; cursor: default; }
  .toolbar { display: flex; gap: 8px; flex-wrap: wrap; margin-bottom: 14px; }
  .tabs, .tags { display: flex; gap: 6px; flex-wrap: wrap; margin-bottom: 10px; }
  .pill {
    border-radius: 999px;
    padding: 5px 12px;
    font-size: 12px;
    background: var(--surface);
  }
  .pill.active { background: var(--accent); color: var(--accent-text); border-color: transparent; font-weight: 600; }
  .summary { color: var(--muted); font-size: 13px; margin: 4px 0 12px; }
  .entries { display: grid; gap: 14px; }
  .entry {
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 14px;
    padding: 18px;
    box-shadow: var(--shadow);
  }
  .entry-head { display: flex; justify-content: space-between; align-items: flex-start; gap: 12px; }
  .entry-title { margin: 0; font-size: 17px; letter-spacing: -0.01em; word-break: break-word; }
  .entry-sub { color: var(--muted); font-size: 13px; margin-top: 2px; word-break: break-word; }
  .badge { background: var(--surface-2); color: var(--muted); border: 1px solid var(--border); border-radius: 999px; padding: 3px 9px; font-size: 11px; white-space: nowrap; }
  .chips { display: flex; gap: 6px; flex-wrap: wrap; margin-top: 10px; }
  .chip { background: var(--surface-2); border: 1px solid var(--border); border-radius: 999px; padding: 2px 9px; font-size: 12px; color: var(--muted); }
  .meta { margin: 12px 0 0; display: grid; gap: 4px; }
  .meta-row { display: flex; gap: 8px; font-size: 13px; }
  .meta dt { color: var(--muted); min-width: 84px; margin: 0; }
  .meta dd { margin: 0; word-break: break-all; }
  .secret-row { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; margin-top: 14px; }
  .secret {
    flex: 1 1 220px;
    background: var(--code-bg);
    border: 1px solid var(--border);
    border-radius: 8px;
    padding: 8px 10px;
    font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
    font-size: 13px;
    word-break: break-all;
    user-select: all;
  }
  .actions { display: flex; gap: 6px; flex-wrap: wrap; margin-top: 10px; }
  .cli { margin-top: 12px; }
  .label { color: var(--muted); font-size: 12px; margin-bottom: 4px; }
  .cli-code {
    display: block;
    background: var(--code-bg);
    border: 1px solid var(--border);
    border-radius: 8px;
    padding: 8px 10px;
    font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
    font-size: 12.5px;
    white-space: pre-wrap;
    word-break: break-all;
  }
  .details { margin-top: 10px; border-top: 1px solid var(--border); padding-top: 8px; }
  .details summary { cursor: pointer; color: var(--muted); font-size: 13px; }
  .pre {
    margin: 8px 0 0;
    background: var(--code-bg);
    border: 1px solid var(--border);
    border-radius: 8px;
    padding: 10px;
    font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
    font-size: 12.5px;
    white-space: pre-wrap;
    word-break: break-word;
    overflow-x: auto;
  }
  .empty { color: var(--muted); text-align: center; padding: 32px 0; }
</style>
</head>
<body>
<main class="wrap">
  <header class="top">
    <div class="brand">Glyph Handover</div>
    <div class="meta">Exported __GLYPH_EXPORTED_AT__</div>
  </header>

  <section id="unlock-view" class="card">
    <h1>Unlock handover package</h1>
    <p class="hint">Enter the one-time handover passphrase to decrypt this offline package.</p>
    <form id="unlock-form" autocomplete="off">
      <input id="passphrase" type="password" placeholder="Handover passphrase" autocomplete="off" spellcheck="false" required>
      <button id="unlock-btn" type="submit">Decrypt</button>
    </form>
    <p id="unlock-error" class="error" role="alert"></p>
  </section>

  <section id="app-view" hidden>
    <div class="toolbar">
      <input id="search" type="search" placeholder="Search title, host, user, tag...">
      <button id="download-csv" type="button">Download CSV</button>
      <button id="lock-btn" type="button">Lock</button>
    </div>
    <div id="category-tabs" class="tabs"></div>
    <div id="tag-filters" class="tags"></div>
    <div id="summary" class="summary"></div>
    <div id="entries" class="entries"></div>
  </section>
</main>

<script id="glyph-handover-payload" type="application/json">__GLYPH_HANDOVER_PAYLOAD__</script>
<script>
(function () {
  'use strict';

  var payloadEl = document.getElementById('glyph-handover-payload');
  var envelope = JSON.parse(payloadEl.textContent);
  var unlockView = document.getElementById('unlock-view');
  var appView = document.getElementById('app-view');
  var form = document.getElementById('unlock-form');
  var passInput = document.getElementById('passphrase');
  var unlockBtn = document.getElementById('unlock-btn');
  var errorEl = document.getElementById('unlock-error');
  var searchInput = document.getElementById('search');
  var tabsEl = document.getElementById('category-tabs');
  var tagsEl = document.getElementById('tag-filters');
  var summaryEl = document.getElementById('summary');
  var entriesEl = document.getElementById('entries');
  var downloadBtn = document.getElementById('download-csv');
  var lockBtn = document.getElementById('lock-btn');

  var state = { doc: null, search: '', category: 'All', tag: '' };

  function b64ToBytes(b64) {
    var bin = atob(b64);
    var bytes = new Uint8Array(bin.length);
    for (var i = 0; i < bin.length; i++) {
      bytes[i] = bin.charCodeAt(i);
    }
    return bytes;
  }

  function decryptEnvelope(passphrase) {
    if (!window.crypto || !window.crypto.subtle) {
      return Promise.reject(new Error('WebCrypto unavailable'));
    }
    var enc = new TextEncoder();
    return window.crypto.subtle.importKey(
      'raw',
      enc.encode(passphrase),
      'PBKDF2',
      false,
      ['deriveKey']
    ).then(function (keyMaterial) {
      return window.crypto.subtle.deriveKey(
        {
          name: 'PBKDF2',
          salt: b64ToBytes(envelope.salt),
          iterations: envelope.iterations,
          hash: 'SHA-256'
        },
        keyMaterial,
        { name: 'AES-GCM', length: 256 },
        false,
        ['decrypt']
      );
    }).then(function (key) {
      return window.crypto.subtle.decrypt(
        { name: 'AES-GCM', iv: b64ToBytes(envelope.iv) },
        key,
        b64ToBytes(envelope.ciphertext)
      );
    }).then(function (plain) {
      var text = new TextDecoder().decode(plain);
      return JSON.parse(text);
    });
  }

  function el(tag, className, text) {
    var node = document.createElement(tag);
    if (className) {
      node.className = className;
    }
    if (text !== undefined && text !== null) {
      node.textContent = String(text);
    }
    return node;
  }

  function categoryGroup(category) {
    var c = (category || '').trim().toLowerCase();
    if (c === 'server' || c === 'servers') return 'Servers';
    if (c === 'database' || c === 'databases') return 'Databases';
    if (c === 'login' || c === 'logins' || c === 'password') return 'Logins';
    if (c === 'note' || c === 'notes' || c === 'secure_note' || c === 'secure-note' || c === 'secure_notes') return 'Secure Notes';
    return 'Other';
  }

  function shellQuoteSingle(value) {
    if (!value) return "''";
    if (/^[A-Za-z0-9_@%+=:,./-]+$/.test(value)) return value;
    return "'" + value.replace(/'/g, "'\\''") + "'";
  }

  function buildSafeCliCommand(entry) {
    var host = (entry.host || '').trim();
    if (!host) return null;
    var category = (entry.category || '').trim().toLowerCase();
    var port = (entry.port || '').trim();
    var username = (entry.username || '').trim();
    var dbName = (entry.db_name || '').trim();
    var engine = (entry.db_engine || '').trim().toLowerCase();
    var quotedHost = shellQuoteSingle(host);

    if (category === 'server') {
      var target = shellQuoteSingle(username ? username + '@' + host : host);
      var parts = ['ssh', target];
      if (port && port !== '22') {
        parts.push('-p', shellQuoteSingle(port));
      }
      return parts.join(' ');
    }
    if (category !== 'database') return null;

    var p;
    switch (engine) {
      case 'mysql': {
        var mp = port || '3306';
        p = ['mysql', '-h', quotedHost, '-P', shellQuoteSingle(mp)];
        if (username) p.push('-u', shellQuoteSingle(username));
        p.push('-p');
        if (dbName) p.push(shellQuoteSingle(dbName));
        return p.join(' ');
      }
      case 'postgresql': {
        var pp = port || '5432';
        p = ['psql', '-h', quotedHost, '-p', shellQuoteSingle(pp)];
        if (username) p.push('-U', shellQuoteSingle(username));
        if (dbName) p.push('-d', shellQuoteSingle(dbName));
        return p.join(' ');
      }
      case 'redis': {
        var rp = port || '6379';
        p = ['redis-cli', '-h', quotedHost, '-p', shellQuoteSingle(rp)];
        if (username) p.push('--user', shellQuoteSingle(username));
        p.push('--askpass');
        return p.join(' ');
      }
      case 'mongodb': {
        var mop = port || '27017';
        var uri = 'mongodb://' + host + ':' + mop + (dbName ? '/' + dbName : '');
        p = ['mongosh', shellQuoteSingle(uri)];
        if (username) p.push('--username', shellQuoteSingle(username));
        return p.join(' ');
      }
      case 'sqlserver': {
        var sp = port || '1433';
        p = ['sqlcmd', '-S', shellQuoteSingle(host + ',' + sp)];
        if (username) p.push('-U', shellQuoteSingle(username));
        if (dbName) p.push('-d', shellQuoteSingle(dbName));
        return p.join(' ');
      }
      case 'oracle': {
        var op = port || '1521';
        var connect = '@//' + host + ':' + op + (dbName ? '/' + dbName : '');
        var otarget = username ? username + connect : connect;
        return ['sqlplus', shellQuoteSingle(otarget)].join(' ');
      }
      case 'clickhouse': {
        var cp = port || '9000';
        p = ['clickhouse-client', '--host', quotedHost, '--port', shellQuoteSingle(cp)];
        if (username) p.push('--user', shellQuoteSingle(username));
        p.push('--ask-password');
        if (dbName) p.push('--database', shellQuoteSingle(dbName));
        return p.join(' ');
      }
      default: {
        var dtarget = port ? host + ':' + port : host;
        return shellQuoteSingle(dtarget);
      }
    }
  }

  function buildDatabaseDsn(entry) {
    var host = (entry.host || '').trim();
    if (!host) return null;
    var schemes = {
      mysql: 'mysql',
      postgresql: 'postgresql',
      redis: 'redis',
      mongodb: 'mongodb',
      sqlserver: 'sqlserver',
      oracle: 'oracle',
      clickhouse: 'clickhouse'
    };
    var engine = (entry.db_engine || '').trim().toLowerCase();
    var scheme = schemes[engine] || 'db';
    var port = (entry.port || '').trim();
    var dbName = (entry.db_name || '').trim();
    var username = (entry.username || '').trim();
    var password = entry.password || '';
    var auth = '';
    if (username || password) {
      if (username) auth = encodeURIComponent(username);
      if (password) auth += ':' + encodeURIComponent(password);
      auth += '@';
    }
    var portPart = port ? ':' + port : '';
    var dbPart = dbName ? '/' + encodeURIComponent(dbName) : '';
    return scheme + '://' + auth + host + portPart + dbPart;
  }

  function copyWithFeedback(btn, text) {
    function done(ok) {
      btn.textContent = ok ? 'Copied' : 'Copy failed';
      clearTimeout(btn._timer);
      btn._timer = setTimeout(function () {
        btn.textContent = btn._label;
      }, 1200);
    }
    function fallback() {
      try {
        var ta = document.createElement('textarea');
        ta.value = text;
        ta.setAttribute('readonly', '');
        ta.style.position = 'fixed';
        ta.style.opacity = '0';
        document.body.appendChild(ta);
        ta.select();
        var ok = document.execCommand('copy');
        ta.remove();
        done(ok);
      } catch (e) {
        done(false);
      }
    }
    if (navigator.clipboard && navigator.clipboard.writeText) {
      navigator.clipboard.writeText(text).then(function () { done(true); }, fallback);
    } else {
      fallback();
    }
  }

  function copyButton(label, text) {
    var btn = el('button', 'btn', label);
    btn.type = 'button';
    btn._label = label;
    btn.addEventListener('click', function () {
      copyWithFeedback(btn, text);
    });
    return btn;
  }

  function matches(entry) {
    if (state.category !== 'All' && categoryGroup(entry.category) !== state.category) return false;
    if (state.tag && (entry.tags || []).indexOf(state.tag) === -1) return false;
    var q = state.search.trim().toLowerCase();
    if (!q) return true;
    var hay = [
      entry.title,
      entry.username,
      entry.host,
      entry.url,
      entry.category,
      entry.db_engine,
      entry.db_name,
      (entry.tags || []).join(' ')
    ].join(' ').toLowerCase();
    return hay.indexOf(q) !== -1;
  }

  function renderTabs() {
    tabsEl.textContent = '';
    var groups = ['All', 'Servers', 'Databases', 'Logins', 'Secure Notes', 'Other'];
    groups.forEach(function (group) {
      var count = state.doc.entries.filter(function (entry) {
        return group === 'All' || categoryGroup(entry.category) === group;
      }).length;
      if (group !== 'All' && count === 0) return;
      var btn = el('button', 'pill' + (state.category === group ? ' active' : ''), group + ' (' + count + ')');
      btn.type = 'button';
      btn.addEventListener('click', function () {
        state.category = group;
        renderTabs();
        renderEntries();
      });
      tabsEl.appendChild(btn);
    });
  }

  function renderTagPills() {
    tagsEl.textContent = '';
    var tagSet = {};
    state.doc.entries.forEach(function (entry) {
      (entry.tags || []).forEach(function (tag) {
        if (tag) tagSet[tag] = true;
      });
    });
    var tags = Object.keys(tagSet).sort();
    if (!tags.length) return;
    function addPill(label, value) {
      var btn = el('button', 'pill' + (state.tag === value ? ' active' : ''), label);
      btn.type = 'button';
      btn.addEventListener('click', function () {
        state.tag = state.tag === value ? '' : value;
        renderTagPills();
        renderEntries();
      });
      tagsEl.appendChild(btn);
    }
    addPill('All tags', '');
    tags.forEach(function (tag) {
      addPill('#' + tag, tag);
    });
  }

  function detailsBlock(label, value) {
    var details = el('details', 'details');
    details.appendChild(el('summary', '', label));
    details.appendChild(el('pre', 'pre', value));
    return details;
  }

  function renderCard(entry) {
    var card = el('article', 'entry');
    var head = el('div', 'entry-head');
    var titleWrap = el('div', '');
    titleWrap.appendChild(el('h2', 'entry-title', entry.title));
    var subParts = [];
    if (entry.category) subParts.push(entry.category);
    if (entry.host) subParts.push(entry.port ? entry.host + ':' + entry.port : entry.host);
    if (entry.username) subParts.push(entry.username);
    if (subParts.length) titleWrap.appendChild(el('div', 'entry-sub', subParts.join(' · ')));
    head.appendChild(titleWrap);
    head.appendChild(el('span', 'badge', categoryGroup(entry.category)));
    card.appendChild(head);

    if (entry.tags && entry.tags.length) {
      var tagRow = el('div', 'chips');
      entry.tags.forEach(function (tag) {
        tagRow.appendChild(el('span', 'chip', tag));
      });
      card.appendChild(tagRow);
    }

    var meta = el('dl', 'meta');
    function addMeta(label, value) {
      if (!value) return;
      var row = el('div', 'meta-row');
      row.appendChild(el('dt', '', label));
      row.appendChild(el('dd', '', value));
      meta.appendChild(row);
    }
    addMeta('Username', entry.username);
    addMeta('Host', entry.host);
    addMeta('Port', entry.port);
    addMeta('URL', entry.url);
    addMeta('Engine', entry.db_engine);
    addMeta('Database', entry.db_name);
    if (meta.childNodes.length) card.appendChild(meta);

    var secretRow = el('div', 'secret-row');
    var secretVal = el('code', 'secret', '••••••••••••');
    var toggleBtn = el('button', 'btn', 'Show');
    toggleBtn.type = 'button';
    toggleBtn.addEventListener('click', function () {
      if (toggleBtn.textContent === 'Show') {
        secretVal.textContent = entry.password;
        toggleBtn.textContent = 'Hide';
      } else {
        secretVal.textContent = '••••••••••••';
        toggleBtn.textContent = 'Show';
      }
    });
    secretRow.appendChild(secretVal);
    secretRow.appendChild(toggleBtn);
    secretRow.appendChild(copyButton('Copy password', entry.password));
    card.appendChild(secretRow);

    var actions = el('div', 'actions');
    if (entry.username) actions.appendChild(copyButton('Copy username', entry.username));
    var cli = buildSafeCliCommand(entry);
    if (cli) actions.appendChild(copyButton('Copy command', cli));
    if ((entry.category || '').trim().toLowerCase() === 'database') {
      var dsn = buildDatabaseDsn(entry);
      if (dsn) actions.appendChild(copyButton('Copy DSN', dsn));
    }
    if (entry.totp) actions.appendChild(copyButton('Copy TOTP', entry.totp));
    if (entry.notes) actions.appendChild(copyButton('Copy notes', entry.notes));
    if (entry.ssh_private_key) actions.appendChild(copyButton('Copy SSH key', entry.ssh_private_key));
    if (actions.childNodes.length) card.appendChild(actions);

    if (cli) {
      var cliBlock = el('div', 'cli');
      cliBlock.appendChild(el('div', 'label', 'Safe CLI command (no password)'));
      cliBlock.appendChild(el('code', 'cli-code', cli));
      card.appendChild(cliBlock);
    }
    if (entry.notes) card.appendChild(detailsBlock('Notes', entry.notes));
    if (entry.totp) card.appendChild(detailsBlock('TOTP secret', entry.totp));
    if (entry.ssh_private_key) card.appendChild(detailsBlock('SSH private key', entry.ssh_private_key));
    return card;
  }

  function renderEntries() {
    entriesEl.textContent = '';
    var list = state.doc.entries.filter(matches);
    summaryEl.textContent = list.length + ' of ' + state.doc.entries.length + ' entries';
    if (!list.length) {
      entriesEl.appendChild(el('p', 'empty', 'No entries match the current filters.'));
      return;
    }
    list.forEach(function (entry) {
      entriesEl.appendChild(renderCard(entry));
    });
  }

  function renderAll() {
    renderTabs();
    renderTagPills();
    renderEntries();
  }

  function csvEscape(value) {
    var s = value === undefined || value === null ? '' : String(value);
    if (/[",\r\n]/.test(s)) {
      return '"' + s.replace(/"/g, '""') + '"';
    }
    return s;
  }

  function downloadCsv() {
    if (!state.doc) return;
    var header = ['title', 'username', 'password', 'notes', 'totp', 'url', 'category', 'tags', 'host', 'port', 'db_engine', 'db_name', 'ssh_private_key', 'project'];
    var rows = [header].concat(state.doc.entries.map(function (entry) {
      return [
        entry.title,
        entry.username,
        entry.password,
        entry.notes,
        entry.totp,
        entry.url,
        entry.category,
        (entry.tags || []).join('; '),
        entry.host,
        entry.port,
        entry.db_engine,
        entry.db_name,
        entry.ssh_private_key
      ];
    }));
    var csv = rows.map(function (row) {
      return row.map(csvEscape).join(',');
    }).join('\r\n') + '\r\n';
    var blob = new Blob([csv], { type: 'text/csv;charset=utf-8' });
    var url = URL.createObjectURL(blob);
    var a = document.createElement('a');
    a.href = url;
    a.download = 'glyph-handover.csv';
    document.body.appendChild(a);
    a.click();
    a.remove();
    setTimeout(function () {
      URL.revokeObjectURL(url);
    }, 1000);
  }

  form.addEventListener('submit', function (ev) {
    ev.preventDefault();
    errorEl.textContent = '';
    unlockBtn.disabled = true;
    var passphrase = passInput.value;
    decryptEnvelope(passphrase).then(function (doc) {
      if (!doc || !Array.isArray(doc.entries)) {
        throw new Error('Invalid payload');
      }
      state.doc = doc;
      state.search = '';
      state.category = 'All';
      state.tag = '';
      passInput.value = '';
      unlockView.hidden = true;
      appView.hidden = false;
      renderAll();
    }).catch(function () {
      errorEl.textContent = 'Could not decrypt handover file — check the passphrase';
    }).then(function () {
      unlockBtn.disabled = false;
    });
  });

  searchInput.addEventListener('input', function () {
    state.search = searchInput.value;
    renderEntries();
  });

  downloadBtn.addEventListener('click', downloadCsv);

  lockBtn.addEventListener('click', function () {
    state.doc = null;
    state.search = '';
    state.category = 'All';
    state.tag = '';
    searchInput.value = '';
    entriesEl.textContent = '';
    tabsEl.textContent = '';
    tagsEl.textContent = '';
    summaryEl.textContent = '';
    appView.hidden = true;
    unlockView.hidden = false;
    passInput.value = '';
    passInput.focus();
  });
})();
</script>
</body>
</html>
"##;
