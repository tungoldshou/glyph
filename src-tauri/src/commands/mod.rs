//! IPC command surface. Domain-split for readability; everything is re-exported
//! at this module's level so `commands::name` keeps working for `lib.rs`.

mod auth;
mod entries;
mod entry_writes;
mod import_export;
mod master_password;
mod projects;

pub use auth::*;
pub use entries::*;
pub use entry_writes::*;
pub use import_export::*;
pub use master_password::*;
pub use projects::*;

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectInput {
    pub name: String,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct VaultEntry {
    pub id: String,
    pub title: String,
    pub username: Option<String>,
    pub url: Option<String>,
    pub category: Option<String>,
    pub project_id: Option<String>,
    pub tags: Vec<String>,
    pub host: Option<String>,
    pub port: Option<String>,
    pub db_engine: Option<String>,
    pub db_name: Option<String>,
    pub is_favorite: bool,
    pub deleted_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct VaultEntryDetail {
    pub id: String,
    pub title: String,
    pub username: Option<String>,
    pub password_decrypted: String,
    pub notes_decrypted: Option<String>,
    pub totp_secret_decrypted: Option<String>,
    pub url: Option<String>,
    pub category: Option<String>,
    pub project_id: Option<String>,
    pub tags: Vec<String>,
    pub host: Option<String>,
    pub port: Option<String>,
    pub db_engine: Option<String>,
    pub db_name: Option<String>,
    pub ssh_private_key_decrypted: Option<String>,
    pub is_favorite: bool,
    pub deleted_at: Option<String>,
    /// `Option` rather than `String`: rows written before the column had a
    /// default can be NULL, and the detail view should still open for them.
    pub created_at: Option<String>,
    pub updated_at: String,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EntryInput {
    pub title: String,
    pub username: Option<String>,
    pub password_clear: String,
    pub notes_clear: Option<String>,
    pub totp_secret_clear: Option<String>,
    pub url: Option<String>,
    pub category: Option<String>,
    pub is_favorite: bool,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub host: Option<String>,
    #[serde(default)]
    pub port: Option<String>,
    #[serde(default)]
    pub db_engine: Option<String>,
    #[serde(default)]
    pub db_name: Option<String>,
    #[serde(default)]
    pub ssh_private_key_clear: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchUpdateInput {
    pub ids: Vec<String>,
    #[serde(default)]
    pub add_tags: Vec<String>,
    #[serde(default)]
    pub remove_tags: Vec<String>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
}

/// Trim, drop empties and remove exact (case-sensitive) duplicates while
/// preserving first-occurrence order.
pub fn normalize_tags(tags: &[String]) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for tag in tags {
        let trimmed = tag.trim();
        if trimmed.is_empty() {
            continue;
        }
        if seen.insert(trimmed.to_string()) {
            out.push(trimmed.to_string());
        }
    }
    out
}

/// Encode normalized tags as JSON; empty input maps to `None` so the column
/// stays NULL rather than storing an empty array.
pub fn encode_tags(tags: &[String]) -> Option<String> {
    let normalized = normalize_tags(tags);
    if normalized.is_empty() {
        None
    } else {
        serde_json::to_string(&normalized).ok()
    }
}

/// Decode a decrypted `tags` column. Falls back to splitting on `;` / `,` for
/// legacy or hand-imported plain values that are not valid JSON.
pub fn decode_tags(raw: Option<String>) -> Vec<String> {
    let Some(s) = raw else {
        return Vec::new();
    };
    if s.trim().is_empty() {
        return Vec::new();
    }
    match serde_json::from_str::<Vec<String>>(&s) {
        Ok(parsed) => normalize_tags(&parsed),
        Err(_) => {
            let parts: Vec<String> = s.split([';', ',']).map(|part| part.to_string()).collect();
            normalize_tags(&parts)
        }
    }
}
