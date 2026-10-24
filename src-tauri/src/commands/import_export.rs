//! CSV import/export commands.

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
        "SELECT id, title, username, encrypted_password, encrypted_notes, encrypted_totp_secret, url, category FROM entries WHERE deleted_at IS NULL"
    )
    .fetch_all(&pool)
    .await
    .map_err(crate::errors::redact_db)?;

    let mut wtr = csv::Writer::from_writer(vec![]);

    // Write header
    wtr.write_record([
        "title", "username", "password", "notes", "totp", "url", "category",
    ])
    .map_err(crate::errors::redact_db)?;

    for row in rows {
        let id: String = row.get("id");
        let title_raw: String = row.get("title");
        let username_raw: Option<String> = row.get("username");
        let url_raw: Option<String> = row.get("url");
        let category_raw: Option<String> = row.get("category");
        let encrypted_password: String = row.get("encrypted_password");
        let encrypted_notes: Option<String> = row.get("encrypted_notes");
        let encrypted_totp_secret: Option<String> = row.get("encrypted_totp_secret");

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

        wtr.write_record(&[
            title,
            username.unwrap_or_default(),
            password,
            notes,
            totp,
            url.unwrap_or_default(),
            category.unwrap_or_default(),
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
type EntryIdentity = (String, Option<String>, Option<String>, Option<String>);

fn identity(
    title: &str,
    username: &Option<String>,
    url: &Option<String>,
    password: &Option<String>,
) -> EntryIdentity {
    (
        title.to_string(),
        username.clone(),
        url.clone(),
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
                if record.len() < 3 {
                    errors.push(ImportPreviewError {
                        row: row_num,
                        message: format!(
                            "Need at least 3 columns (title, username, password); got {}",
                            record.len()
                        ),
                    });
                    continue;
                }
                let title = record.get(0).unwrap_or("").trim().to_string();
                if title.is_empty() {
                    errors.push(ImportPreviewError {
                        row: row_num,
                        message: "Title is empty".into(),
                    });
                    continue;
                }
                let password = record.get(2).unwrap_or("");
                if password.is_empty() {
                    errors.push(ImportPreviewError {
                        row: row_num,
                        message: "Password is empty".into(),
                    });
                    continue;
                }
                valid.push(ImportPreviewItem {
                    title,
                    username: record.get(1).and_then(opt_string),
                    url: record.get(5).and_then(opt_string),
                    category: record.get(6).and_then(opt_string),
                    has_totp: record.get(4).map(|s| !s.is_empty()).unwrap_or(false),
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
    let existing = sqlx::query("SELECT id, title, username, url, encrypted_password FROM entries")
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
        let encrypted_password: String = row.get("encrypted_password");

        let title =
            encryption::decrypt_required(&title_raw, key, &encryption::entry_aad(&id, "title"))
                .unwrap_or_else(|_| title_raw.clone());
        let username =
            encryption::maybe_decrypt(username_raw, key, &encryption::entry_aad(&id, "username"))
                .unwrap_or(None);
        let url = encryption::maybe_decrypt(url_raw, key, &encryption::entry_aad(&id, "url"))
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

        seen.insert(identity(&title, &username, &url, &password));
    }

    let mut rdr = csv::Reader::from_reader(csv_data.as_bytes());
    let mut imported: u32 = 0;
    let mut skipped: u32 = 0;
    let mut duplicates: u32 = 0;
    let mut rejected: Vec<RejectedRow> = Vec::new();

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
        if record.len() < 3 {
            skipped += 1;
            let title = record.get(0).unwrap_or("").trim().to_string();
            push_rejected(&mut rejected, line, "malformed", &title, &None, &None);
            continue;
        }
        let title = record.get(0).unwrap_or("").trim().to_string();
        let username = record.get(1).and_then(opt_string);
        let url = record.get(5).and_then(opt_string);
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
        let password_clear = Zeroizing::new(record.get(2).unwrap_or("").to_string());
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
        let incoming = identity(&title, &username, &url, &Some(password_clear.to_string()));
        if !seen.insert(incoming) {
            duplicates += 1;
            push_rejected(&mut rejected, line, "duplicate", &title, &username, &url);
            continue;
        }

        let notes_clear = record.get(3).and_then(opt_string).map(Zeroizing::new);
        let totp_secret_clear = record.get(4).and_then(opt_string).map(Zeroizing::new);
        let category = record.get(6).and_then(opt_string);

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
