//! The single write path for new `entries` rows.
//!
//! Both `create_entry` and the CSV importer funnel through
//! [`insert_entry_row`]. That matters for more than tidiness: the `entries`
//! table declares `DEFAULT CURRENT_TIMESTAMP` on `created_at`/`updated_at`,
//! which stores `YYYY-MM-DD HH:MM:SS`. RFC3339 (`2026-10-25T01:30:00+00:00`)
//! is what every other writer produces, and the two formats do not sort
//! together as TEXT — space is 0x20, `T` is 0x54 — so any row that falls back
//! to the column default drops to the bottom of `ORDER BY updated_at DESC`.
//! Binding the timestamps here means no caller can reintroduce that format.

/// A fully encrypted row ready to be written to `entries`.
pub struct NewEntryRow {
    pub id: String,
    pub vault_id: String,
    pub title: String,
    pub username: Option<String>,
    pub encrypted_password: String,
    pub encrypted_notes: Option<String>,
    pub encrypted_totp_secret: Option<String>,
    pub url: Option<String>,
    pub category: Option<String>,
    pub is_favorite: bool,
    pub tags: Option<String>,
    pub host: Option<String>,
    pub port: Option<String>,
    pub db_engine: Option<String>,
    pub db_name: Option<String>,
    pub encrypted_ssh_key: Option<String>,
    pub project_id: Option<String>,
}

/// Insert one entry, always stamping `created_at`/`updated_at` as RFC3339.
///
/// The timestamp is read inside the function so importers get a fresh value per
/// row instead of one value smeared across the whole batch.
pub async fn insert_entry_row<'e, E>(executor: E, entry: &NewEntryRow) -> Result<(), String>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    let now = chrono::Utc::now().to_rfc3339();

    sqlx::query(
        r#"
        INSERT INTO entries (id, vault_id, title, username, encrypted_password, encrypted_notes, encrypted_totp_secret, url, category, is_favorite, tags, host, port, db_engine, db_name, encrypted_ssh_key, project_id, created_at, updated_at)
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        "#,
    )
    .bind(&entry.id)
    .bind(&entry.vault_id)
    .bind(&entry.title)
    .bind(&entry.username)
    .bind(&entry.encrypted_password)
    .bind(&entry.encrypted_notes)
    .bind(&entry.encrypted_totp_secret)
    .bind(&entry.url)
    .bind(&entry.category)
    .bind(entry.is_favorite)
    .bind(&entry.tags)
    .bind(&entry.host)
    .bind(&entry.port)
    .bind(&entry.db_engine)
    .bind(&entry.db_name)
    .bind(&entry.encrypted_ssh_key)
    .bind(&entry.project_id)
    .bind(&now)
    .bind(&now)
    .execute(executor)
    .await
    .map_err(crate::errors::redact_db)?;

    Ok(())
}
