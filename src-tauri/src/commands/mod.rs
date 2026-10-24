//! IPC command surface. Domain-split for readability; everything is re-exported
//! at this module's level so `commands::name` keeps working for `lib.rs`.

mod auth;
mod entries;
mod entry_writes;
mod import_export;
mod master_password;

pub use auth::*;
pub use entries::*;
pub use entry_writes::*;
pub use import_export::*;
pub use master_password::*;

#[derive(serde::Serialize, serde::Deserialize, sqlx::FromRow)]
pub struct VaultEntry {
    pub id: String,
    pub title: String,
    pub username: Option<String>,
    pub url: Option<String>,
    pub category: Option<String>,
    pub is_favorite: bool,
    pub deleted_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(serde::Serialize, serde::Deserialize, sqlx::FromRow)]
pub struct VaultEntryDetail {
    pub id: String,
    pub title: String,
    pub username: Option<String>,
    pub password_decrypted: String,
    pub notes_decrypted: Option<String>,
    pub totp_secret_decrypted: Option<String>,
    pub url: Option<String>,
    pub category: Option<String>,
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
}
