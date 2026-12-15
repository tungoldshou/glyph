//! CSV import/export commands.

use super::{decode_tags, encode_tags, normalize_tags};
use crate::database::DbState;
use crate::encryption;
use crate::state::AppState;
use sqlx::Row;
use std::path::Path;
use tauri::State;
use zeroize::Zeroizing;

/// Read a CSV file off-disk after sanity-checking the path. We accept any
/// absolute path the user picks via Tauri's file dialog — the dialog plugin
/// already enforces the OS-level scope check. We just make sure the file
/// exists, is regular, and isn't suspiciously huge (50 MB cap to bound RAM).
fn read_csv_file(path: &Path) -> Result<String, String> {
    let meta = std::fs::metadata(path).map_err(crate::errors::redact_io)?;
    if !meta.is_file() {
        return Err("Not a regular file".into());
    }
    if meta.len() > 50 * 1024 * 1024 {
        return Err("File too large (50 MB max)".into());
    }
    std::fs::read_to_string(path).map_err(crate::errors::redact_io)
}

#[tauri::command]
pub async fn export_entries(
    db: State<'_, DbState>,
    state: State<'_, AppState>,
) -> Result<String, String> {
    let key = state.require_key()?;
    let pool = db.get()?;

    let rows = sqlx::query(
        "SELECT e.id, e.title, e.username, e.encrypted_password, e.encrypted_notes, e.encrypted_totp_secret, e.url, e.category, e.tags, e.host, e.port, e.db_engine, e.db_name, e.encrypted_ssh_key, e.project_id, p.name AS project_name FROM entries e LEFT JOIN projects p ON p.id = e.project_id WHERE e.deleted_at IS NULL"
    )
    .fetch_all(&pool)
    .await
    .map_err(crate::errors::redact_db)?;

    let mut wtr = csv::Writer::from_writer(vec![]);

    // Write header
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

    for row in rows {
        let id: String = row.get("id");
        let title_raw: String = row.get("title");
        let username_raw: Option<String> = row.get("username");
        let url_raw: Option<String> = row.get("url");
        let category_raw: Option<String> = row.get("category");
        let tags_raw: Option<String> = row.get("tags");
        let host_raw: Option<String> = row.get("host");
        let port_raw: Option<String> = row.get("port");
        let db_engine_raw: Option<String> = row.get("db_engine");
        let db_name_raw: Option<String> = row.get("db_name");
        let encrypted_password: String = row.get("encrypted_password");
        let encrypted_notes: Option<String> = row.get("encrypted_notes");
        let encrypted_totp_secret: Option<String> = row.get("encrypted_totp_secret");
        let encrypted_ssh_key: Option<String> = row.get("encrypted_ssh_key");

        let title = encryption::decrypt_required(
            &title_raw,
            key.as_bytes(),
            &encryption::entry_aad(&id, "title"),
        )?;
        let username = encryption::maybe_decrypt(
            username_raw,
            key.as_bytes(),
            &encryption::entry_aad(&id, "username"),
        )?;
        let url =
            encryption::maybe_decrypt(url_raw, key.as_bytes(), &encryption::entry_aad(&id, "url"))?;
        let category = encryption::maybe_decrypt(
            category_raw,
            key.as_bytes(),
            &encryption::entry_aad(&id, "category"),
        )?;

        let password = encryption::decrypt_aad(
            &encrypted_password,
            key.as_bytes(),
            &encryption::entry_aad(&id, "password"),
        )?;
        let notes = match encrypted_notes {
            Some(n) => {
                encryption::decrypt_aad(&n, key.as_bytes(), &encryption::entry_aad(&id, "notes"))?
            }
            None => "".to_string(),
        };
        let totp = match encrypted_totp_secret {
            Some(t) => {
                encryption::decrypt_aad(&t, key.as_bytes(), &encryption::entry_aad(&id, "totp"))?
            }
            None => "".to_string(),
        };
        let tags_plain = encryption::maybe_decrypt(
            tags_raw,
            key.as_bytes(),
            &encryption::entry_aad(&id, "tags"),
        )?;
        let tags = decode_tags(tags_plain).join("; ");
        let host = encryption::maybe_decrypt(
            host_raw,
            key.as_bytes(),
            &encryption::entry_aad(&id, "host"),
        )?;
        let port = encryption::maybe_decrypt(
            port_raw,
            key.as_bytes(),
            &encryption::entry_aad(&id, "port"),
        )?;
        let db_engine = encryption::maybe_decrypt(
            db_engine_raw,
            key.as_bytes(),
            &encryption::entry_aad(&id, "db_engine"),
        )?;
        let db_name = encryption::maybe_decrypt(
            db_name_raw,
            key.as_bytes(),
            &encryption::entry_aad(&id, "db_name"),
        )?;
        let ssh_private_key = match encrypted_ssh_key {
            Some(k) => {
                encryption::decrypt_aad(&k, key.as_bytes(), &encryption::entry_aad(&id, "ssh_key"))?
            }
            None => "".to_string(),
        };
        let project_id: Option<String> = row.get("project_id");
        let project_name_raw: Option<String> = row.get("project_name");
        let project = match project_id {
            Some(pid) => encryption::maybe_decrypt(
                project_name_raw,
                key.as_bytes(),
                &encryption::entry_aad(&pid, "name"),
            )?
            .unwrap_or_default(),
            None => String::new(),
        };

        wtr.write_record(&[
            title,
            username.unwrap_or_default(),
            password,
            notes,
            totp,
            url.unwrap_or_default(),
            category.unwrap_or_default(),
            tags,
            host.unwrap_or_default(),
            port.unwrap_or_default(),
            db_engine.unwrap_or_default(),
            db_name.unwrap_or_default(),
            ssh_private_key,
            project,
        ])
        .map_err(crate::errors::redact_db)?;
    }

    let data = String::from_utf8(wtr.into_inner().map_err(crate::errors::redact_db)?)
        .map_err(crate::errors::redact_db)?;

    Ok(data)
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportPreviewItem {
    pub title: String,
    pub username: Option<String>,
    pub url: Option<String>,
    pub category: Option<String>,
    pub has_totp: bool,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportPreviewError {
    pub row: usize,
    pub message: String,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportPreview {
    pub valid: Vec<ImportPreviewItem>,
    pub errors: Vec<ImportPreviewError>,
}

fn opt_string(s: &str) -> Option<String> {
    if s.is_empty() {
        None
    } else {
        Some(s.to_string())
    }
}

/// Column index mapping resolved from the CSV header row. Falls back to the
/// historical positional layout (0..=6) when standard headers are absent.
#[derive(Clone, Copy)]
struct ColumnMap {
    positional: bool,
    title: Option<usize>,
    username: Option<usize>,
    password: Option<usize>,
    notes: Option<usize>,
    totp: Option<usize>,
    url: Option<usize>,
    category: Option<usize>,
    tags: Option<usize>,
    host: Option<usize>,
    port: Option<usize>,
    db_engine: Option<usize>,
    db_name: Option<usize>,
    ssh_private_key: Option<usize>,
    project: Option<usize>,
}

impl ColumnMap {
    fn positional() -> Self {
        Self {
            positional: true,
            title: Some(0),
            username: Some(1),
            password: Some(2),
            notes: Some(3),
            totp: Some(4),
            url: Some(5),
            category: Some(6),
            tags: None,
            host: None,
            port: None,
            db_engine: None,
            db_name: None,
            ssh_private_key: None,
            project: None,
        }
    }

    fn from_headers(headers: &csv::StringRecord) -> Self {
        let mut map = Self {
            positional: false,
            title: None,
            username: None,
            password: None,
            notes: None,
            totp: None,
            url: None,
            category: None,
            tags: None,
            host: None,
            port: None,
            db_engine: None,
            db_name: None,
            ssh_private_key: None,
            project: None,
        };
        for (idx, header) in headers.iter().enumerate() {
            let normalized = header.trim().to_ascii_lowercase();
            let slot = match normalized.as_str() {
                "title" => &mut map.title,
                "username" => &mut map.username,
                "password" => &mut map.password,
                "notes" => &mut map.notes,
                "totp" => &mut map.totp,
                "url" => &mut map.url,
                "category" => &mut map.category,
                "tags" => &mut map.tags,
                "host" => &mut map.host,
                "port" => &mut map.port,
                "db_engine" => &mut map.db_engine,
                "db_name" => &mut map.db_name,
                "ssh_private_key" => &mut map.ssh_private_key,
                "project" | "project_name" => &mut map.project,
                _ => continue,
            };
            if slot.is_none() {
                *slot = Some(idx);
            }
        }
        if map.title.is_some() && map.password.is_some() {
            map
        } else {
            Self::positional()
        }
    }
}

fn column_map_for<R: std::io::Read>(rdr: &mut csv::Reader<R>) -> ColumnMap {
    match rdr.headers() {
        Ok(headers) => ColumnMap::from_headers(headers),
        Err(_) => ColumnMap::positional(),
    }
}

fn column_value(record: &csv::StringRecord, index: Option<usize>) -> Option<&str> {
    index.and_then(|idx| record.get(idx))
}

fn parse_tags(raw: Option<&str>) -> Vec<String> {
    match raw {
        Some(s) if !s.trim().is_empty() => {
            let parts: Vec<String> = s.split([';', ',']).map(|part| part.to_string()).collect();
            normalize_tags(&parts)
        }
        _ => Vec::new(),
    }
}

/// Path-based variant: reads the CSV in Rust to avoid the 4× IPC copy that the
/// frontend `readTextFile` → invoke(csvData) path incurs for large files.
#[tauri::command]
pub async fn preview_import_csv(
    path: String,
    state: State<'_, AppState>,
) -> Result<ImportPreview, String> {
    state.require_authenticated()?;
    let csv_data = read_csv_file(Path::new(&path))?;
    parse_preview(&csv_data)
}

/// One CSV row that was not imported, and why.
///
/// The counts alone were not actionable: "120 duplicates" tells the user nothing
/// about *which* of their rows vanished, so they cannot tell a real duplicate
/// from a legitimate second account on the same site.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RejectedRow {
    /// 1-based CSV *record* number, counting the header as 1. This matches a
    /// spreadsheet's row gutter for a file with one line per record; it is not a
    /// byte-exact physical line number, because the reader folds blank lines and
    /// lets quoted fields span several lines.
    pub line: u32,
    /// Machine token: `malformed` | `missing-title` | `missing-password` | `duplicate`.
    pub reason: String,
    pub title: String,
    pub username: Option<String>,
    pub url: Option<String>,
}

/// Cap on the per-row detail. A 50 MB CSV could otherwise produce a rejected
/// list big enough to stall the IPC bridge and the DOM; the counts stay exact
/// either way, so the UI can say "showing the first N".
const MAX_REJECTED_DETAIL: usize = 200;

/// Outcome of a CSV import. `skipped` counts malformed rows (too few columns,
/// empty title, empty password); `duplicates` counts rows that matched an
/// existing entry or an earlier row in the same file.
///
/// The old return type was a bare `usize`, which made "imported 0 of 500" look
/// identical to "all 500 were already there" — the UI could not tell the user
/// which had happened.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportResult {
    pub imported: u32,
    pub skipped: u32,
    pub duplicates: u32,
    pub rejected: Vec<RejectedRow>,
}

/// Identity of an entry for duplicate detection: everything the user can see at
/// a glance, not just two of the fields.
///
/// `(title, username)` alone made collisions routine — two `GitHub` rows for the
/// same handle but different sites, or a rotated password on the same account,
/// were silently swallowed and only surfaced as an anonymous counter.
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

#[tauri::command]
pub async fn import_csv(
    path: String,
    db: State<'_, DbState>,
    state: State<'_, AppState>,
) -> Result<ImportResult, String> {
    state.require_authenticated()?;
    let csv_data = Zeroizing::new(read_csv_file(Path::new(&path))?);
    import_csv_string(&csv_data, &db, &state).await
}

fn parse_preview(csv_data: &str) -> Result<ImportPreview, String> {
    let mut rdr = csv::Reader::from_reader(csv_data.as_bytes());
    let columns = column_map_for(&mut rdr);
    let mut valid = Vec::new();
    let mut errors = Vec::new();

    for (idx, result) in rdr.records().enumerate() {
        let row_num = idx + 2; // header is row 1, data starts at row 2
        match result {
            Err(e) => {
                errors.push(ImportPreviewError {
                    row: row_num,
                    message: e.to_string(),
                });
                continue;
            }
            Ok(record) => {
                if columns.positional && record.len() < 3 {
                    errors.push(ImportPreviewError {
                        row: row_num,
                        message: format!(
                            "Need at least 3 columns (title, username, password); got {}",
                            record.len()
                        ),
                    });
                    continue;
                }
                let title = column_value(&record, columns.title)
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if title.is_empty() {
                    errors.push(ImportPreviewError {
                        row: row_num,
                        message: "Title is empty".into(),
                    });
                    continue;
                }
                let password = column_value(&record, columns.password).unwrap_or("");
                if password.is_empty() {
                    errors.push(ImportPreviewError {
                        row: row_num,
                        message: "Password is empty".into(),
                    });
                    continue;
                }
                valid.push(ImportPreviewItem {
                    title,
                    username: column_value(&record, columns.username).and_then(opt_string),
                    url: column_value(&record, columns.url).and_then(opt_string),
                    category: column_value(&record, columns.category).and_then(opt_string),
                    has_totp: column_value(&record, columns.totp)
                        .map(|s| !s.is_empty())
                        .unwrap_or(false),
                });
            }
        }
    }

    Ok(ImportPreview { valid, errors })
}

async fn import_csv_string(
    csv_data: &str,
    db: &State<'_, DbState>,
    state: &State<'_, AppState>,
) -> Result<ImportResult, String> {
    let key = state.require_key()?;
    let pool = db.get()?;
    import_csv_into(&pool, key.as_bytes(), csv_data).await
}

/// Core of the CSV import, with every Tauri handle stripped out.
///
/// Public so the dedupe rules can be exercised against a real encrypted database
/// from an integration test: the command wrapper needs `State<'_, _>`, which an
/// integration test cannot construct, and hand-copying the SQL into a test would
/// keep passing after the production path changed.
pub async fn import_csv_into(
    pool: &sqlx::SqlitePool,
    key: &[u8; 32],
    csv_data: &str,
) -> Result<ImportResult, String> {
    let vault_id: String = sqlx::query_scalar("SELECT id FROM vaults LIMIT 1")
        .fetch_one(pool)
        .await
        .map_err(crate::errors::redact_db)?;

    // Identity for duplicate detection, taken after decryption. Metadata columns
    // may still hold legacy plaintext, so decrypt through the tolerant helpers
    // rather than assuming ciphertext.
    let existing =
        sqlx::query("SELECT id, title, username, url, host, encrypted_password FROM entries")
            .fetch_all(pool)
            .await
            .map_err(crate::errors::redact_db)?;

    let mut seen: std::collections::HashSet<EntryIdentity> =
        std::collections::HashSet::with_capacity(existing.len());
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
        // A password we cannot read cannot be compared, so it must not be used to
        // claim a match. `None` never equals the `Some(..)` an incoming row always
        // has, which means a corrupt row simply stops deduping instead of
        // swallowing unrelated imports.
        let password = encryption::decrypt_aad(
            &encrypted_password,
            key,
            &encryption::entry_aad(&id, "password"),
        )
        .ok();

        seen.insert(identity(&title, &username, &url, &host, &password));
    }

    let mut rdr = csv::Reader::from_reader(csv_data.as_bytes());
    let columns = column_map_for(&mut rdr);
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

    // Bad rows are skipped rather than aborting the whole import — the preview
    // already showed them — but every one of them is reported individually so the
    // user can fix the source file instead of guessing from a count.
    for (idx, result) in rdr.records().enumerate() {
        let line = idx as u32 + 2; // header is record 1, data starts at 2
        let record = match result {
            Ok(r) => r,
            Err(_) => {
                skipped += 1;
                push_rejected(&mut rejected, line, "malformed", "", &None, &None);
                continue;
            }
        };
        if columns.positional && record.len() < 3 {
            skipped += 1;
            let title = column_value(&record, columns.title)
                .unwrap_or("")
                .trim()
                .to_string();
            push_rejected(&mut rejected, line, "malformed", &title, &None, &None);
            continue;
        }
        let title = column_value(&record, columns.title)
            .unwrap_or("")
            .trim()
            .to_string();
        let username = column_value(&record, columns.username).and_then(opt_string);
        let url = column_value(&record, columns.url).and_then(opt_string);
        let host = column_value(&record, columns.host).and_then(opt_string);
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
        let password_clear = Zeroizing::new(
            column_value(&record, columns.password)
                .unwrap_or("")
                .to_string(),
        );
        if password_clear.is_empty() {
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

        // Re-importing the same CSV must not double every entry; that was the
        // single most common way users ended up with a vault full of clones.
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

        let notes_clear = column_value(&record, columns.notes)
            .and_then(opt_string)
            .map(Zeroizing::new);
        let totp_secret_clear = column_value(&record, columns.totp)
            .and_then(opt_string)
            .map(Zeroizing::new);
        let category = column_value(&record, columns.category).and_then(opt_string);
        let tags = parse_tags(column_value(&record, columns.tags));
        let port = column_value(&record, columns.port).and_then(opt_string);
        let db_engine = column_value(&record, columns.db_engine).and_then(opt_string);
        let db_name = column_value(&record, columns.db_name).and_then(opt_string);
        let ssh_private_key_clear = column_value(&record, columns.ssh_private_key)
            .filter(|s| !s.trim().is_empty())
            .map(|s| Zeroizing::new(s.to_string()));

        let project_id = match column_value(&record, columns.project).and_then(opt_string) {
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
                    let pid =
                        crate::commands::default_project_id(&mut *tx, &vault_id).await?;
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

        crate::commands::insert_entry_row(
            &mut *tx,
            &crate::commands::NewEntryRow {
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
