use argon2::{
    password_hash::{
        rand_core::OsRng,
        PasswordHash, PasswordHasher, PasswordVerifier, SaltString
    },
    Algorithm, Argon2, Params, Version
};
use chacha20poly1305::{
    aead::{Aead, AeadCore, KeyInit},
    ChaCha20Poly1305, Key, Nonce
};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use rand::RngCore;

/// Prefix marking the modern key-salt format. Anything not starting with this
/// is a legacy salt (UUID v4 string) used pre-migration and must be detected
/// for the one-time rekey upgrade.
pub const SALT_V2_PREFIX: &str = "v2:";

/// Strong Argon2id parameters used for all derivations going forward.
/// m=64 MiB, t=3, p=1. Single-thread keeps it deterministic on every host
/// and avoids issues on machines with few cores.
fn argon2_strong() -> Argon2<'static> {
    let params = Params::new(65536, 3, 1, None).expect("valid argon2 params");
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
}

/// Generate a fresh 16-byte random salt, base64-encoded with our v2 prefix.
pub fn generate_salt_v2() -> String {
    let mut salt = [0u8; 16];
    OsRng.fill_bytes(&mut salt);
    format!("{}{}", SALT_V2_PREFIX, BASE64.encode(salt))
}

pub fn is_v2_salt(salt: &str) -> bool {
    salt.starts_with(SALT_V2_PREFIX)
}

/// Hash a master password for `master_hash` storage using strong Argon2 params.
/// Stored format is a PHC string that embeds the params, so verification
/// remains backwards-compatible with anything hashed before.
pub fn hash_password(password: &str) -> Result<String, String> {
    let salt = SaltString::generate(&mut OsRng);
    let password_hash = argon2_strong()
        .hash_password(password.as_bytes(), &salt)
        .map_err(|e| e.to_string())?;
    Ok(password_hash.to_string())
}

pub fn verify_password(password: &str, hash: &str) -> bool {
    let parsed_hash = match PasswordHash::new(hash) {
        Ok(h) => h,
        Err(_) => return false,
    };
    // verify_password uses the params embedded in the PHC string, so this
    // works for both legacy (Argon2::default) and v2 (strong) hashes.
    Argon2::default()
        .verify_password(password.as_bytes(), &parsed_hash)
        .is_ok()
}

pub fn encrypt(data: &str, key: &[u8; 32]) -> Result<String, String> {
    let cipher = ChaCha20Poly1305::new(Key::from_slice(key));
    let nonce = ChaCha20Poly1305::generate_nonce(&mut OsRng);

    let ciphertext = cipher.encrypt(&nonce, data.as_bytes())
        .map_err(|e| e.to_string())?;

    let mut combined = nonce.to_vec();
    combined.extend(ciphertext);

    Ok(BASE64.encode(combined))
}

pub fn decrypt(encrypted_data: &str, key: &[u8; 32]) -> Result<String, String> {
    let decoded = BASE64.decode(encrypted_data).map_err(|e| e.to_string())?;

    if decoded.len() < 12 {
        return Err("Invalid data length".into());
    }

    let nonce = Nonce::from_slice(&decoded[0..12]);
    let ciphertext = &decoded[12..];

    let cipher = ChaCha20Poly1305::new(Key::from_slice(key));
    let plaintext = cipher.decrypt(nonce, ciphertext)
        .map_err(|e| e.to_string())?;

    String::from_utf8(plaintext).map_err(|e| e.to_string())
}

/// Derive a 32-byte symmetric key from `password` and `salt`.
///
/// Auto-dispatches between two modes for migration compatibility:
/// - **v2 salt** (`v2:<base64>`): decode the base64 to raw bytes and use strong
///   Argon2id parameters.
/// - **Legacy salt** (anything else, historically a UUIDv4 string): use the
///   raw string bytes and `Argon2::default()` so existing vaults still decrypt.
pub fn derive_key(password: &str, salt: &str) -> Result<[u8; 32], String> {
    let mut output = [0u8; 32];
    if let Some(b64) = salt.strip_prefix(SALT_V2_PREFIX) {
        let salt_bytes = BASE64
            .decode(b64)
            .map_err(|e| format!("Invalid v2 salt: {}", e))?;
        argon2_strong()
            .hash_password_into(password.as_bytes(), &salt_bytes, &mut output)
            .map_err(|e| format!("Key derivation failed: {}", e))?;
    } else {
        Argon2::default()
            .hash_password_into(password.as_bytes(), salt.as_bytes(), &mut output)
            .map_err(|e| format!("Key derivation failed: {}", e))?;
    }
    Ok(output)
}
