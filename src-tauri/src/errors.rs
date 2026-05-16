//! Centralized IPC error helpers.
//!
//! Raw SQLx / IO / crypto errors carry implementation details (table names,
//! file paths, primitive names) that help attackers map the internal model.
//! These helpers log the full error and return a stable category code to the
//! frontend — the UI shows them via i18n.

use std::fmt::Display;

pub fn redact_db<E: Display>(e: E) -> String {
    eprintln!("[glyph::db] {}", e);
    "DatabaseError".to_string()
}

pub fn redact_io<E: Display>(e: E) -> String {
    eprintln!("[glyph::io] {}", e);
    "IoError".to_string()
}

#[allow(dead_code)]
pub fn redact_crypto<E: Display>(e: E) -> String {
    eprintln!("[glyph::crypto] {}", e);
    "CryptoError".to_string()
}

#[allow(dead_code)]
pub fn redact_parse<E: Display>(e: E) -> String {
    eprintln!("[glyph::parse] {}", e);
    "ParseError".to_string()
}
