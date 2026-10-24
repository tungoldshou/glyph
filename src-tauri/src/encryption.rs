use argon2::{
    password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Algorithm, Argon2, Params, Version,
};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use chacha20poly1305::{
    aead::{Aead, AeadCore, KeyInit, Payload},
    ChaCha20Poly1305, Key, Nonce,
};
use rand::RngCore;

/// Prefix marking the modern key-salt format. Anything not starting with this
/// is a legacy salt (UUID v4 string) used pre-migration and must be detected
/// for the one-time rekey upgrade.
pub const SALT_V2_PREFIX: &str = "v2:";

/// v3 salts carry their Argon2 parameters inline so we can grow them per-host
/// without a migration. Format: `v3:m=<KiB>,t=<iters>:<base64>`.
pub const SALT_V3_PREFIX: &str = "v3:";

/// Target latency we calibrate Argon2id toward. 600 ms is a usability-vs-cost
/// sweet spot: fast enough that users don't notice on each unlock, slow enough
/// that offline brute force needs ~600 ms per guess.
const ARGON2_TARGET_MS: u128 = 600;
/// Hard cap on memory cost (512 MiB) so we don't OOM on small devices that
/// happen to be slow CPUs.
const ARGON2_MAX_M_KIB: u32 = 524_288;
/// Fixed iteration count — increasing memory is cheaper for legit users than
/// for GPU attackers, so we scale memory first and keep t modest.
const ARGON2_T_DEFAULT: u32 = 4;
/// Conservative lower bound — same as legacy v2 strong params.
const ARGON2_MIN_M_KIB: u32 = 65_536;

/// Strong Argon2id parameters used for all derivations going forward.
/// m=64 MiB, t=3, p=1. Single-thread keeps it deterministic on every host
/// and avoids issues on machines with few cores.
fn argon2_strong() -> Argon2<'static> {
    let params = Params::new(ARGON2_MIN_M_KIB, 3, 1, None).expect("valid argon2 params");
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
}

fn argon2_with(m_kib: u32, t: u32) -> Argon2<'static> {
    let params = Params::new(m_kib, t, 1, None).expect("valid argon2 params");
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
}

/// One-shot self-benchmark: grow `m` from the v2 floor until a derive
/// exceeds `ARGON2_TARGET_MS`, then stick. Cached for the process lifetime.
pub fn calibrated_argon2_params() -> (u32, u32) {
    use std::sync::OnceLock;
    static CALIBRATED: OnceLock<(u32, u32)> = OnceLock::new();
    *CALIBRATED.get_or_init(|| {
        let mut m = ARGON2_MIN_M_KIB;
        let t = ARGON2_T_DEFAULT;
        let salt = [0u8; 16];
        let password = b"glyph-calibration-probe";
        let mut out = [0u8; 32];

        loop {
            let argon2 = argon2_with(m, t);
            let start = std::time::Instant::now();
            if argon2
                .hash_password_into(password, &salt, &mut out)
                .is_err()
            {
                return (m, t);
            }
            let elapsed = start.elapsed().as_millis();

            if elapsed >= ARGON2_TARGET_MS || m >= ARGON2_MAX_M_KIB {
                return (m, t);
            }
            // Grow ~30% per step and clamp.
            m = ((m as u64 * 130 / 100) as u32).min(ARGON2_MAX_M_KIB);
        }
    })
}

/// Generate a fresh 16-byte random salt, base64-encoded with our v2 prefix.
#[allow(dead_code)]
pub fn generate_salt_v2() -> String {
    let mut salt = [0u8; 16];
    OsRng.fill_bytes(&mut salt);
    format!("{}{}", SALT_V2_PREFIX, BASE64.encode(salt))
}

/// Generate a v3 salt carrying calibrated Argon2 params.
pub fn generate_salt_v3() -> String {
    let mut salt = [0u8; 16];
    OsRng.fill_bytes(&mut salt);
    let (m, t) = calibrated_argon2_params();
    format!("{}m={},t={}:{}", SALT_V3_PREFIX, m, t, BASE64.encode(salt))
}

#[allow(dead_code)]
pub fn is_v2_salt(salt: &str) -> bool {
    salt.starts_with(SALT_V2_PREFIX)
}

pub fn is_modern_salt(salt: &str) -> bool {
    salt.starts_with(SALT_V2_PREFIX) || salt.starts_with(SALT_V3_PREFIX)
}

/// Parse `m=<int>,t=<int>:<base64>` body of a v3 salt. Returns (m, t, salt_bytes).
fn parse_v3_body(body: &str) -> Result<(u32, u32, Vec<u8>), String> {
    let (params_part, b64) = body
        .rsplit_once(':')
        .ok_or_else(|| "Invalid v3 salt: missing salt body".to_string())?;
    let mut m: Option<u32> = None;
    let mut t: Option<u32> = None;
    for kv in params_part.split(',') {
        let (k, v) = kv
            .split_once('=')
            .ok_or_else(|| "Invalid v3 salt: malformed params".to_string())?;
        match k {
            "m" => {
                m = Some(
                    v.parse()
                        .map_err(|_| "Invalid v3 salt: bad m".to_string())?,
                )
            }
            "t" => {
                t = Some(
                    v.parse()
                        .map_err(|_| "Invalid v3 salt: bad t".to_string())?,
                )
            }
            _ => {}
        }
    }
    let m = m.ok_or_else(|| "Invalid v3 salt: missing m".to_string())?;
    let t = t.ok_or_else(|| "Invalid v3 salt: missing t".to_string())?;
    // Reject implausible params to prevent DOS via crafted DB.
    if !(ARGON2_MIN_M_KIB..=ARGON2_MAX_M_KIB).contains(&m) || !(1..=10).contains(&t) {
        return Err("Invalid v3 salt: params out of range".into());
    }
    let salt_bytes = BASE64
        .decode(b64)
        .map_err(|e| format!("Invalid v3 salt: {}", e))?;
    Ok((m, t, salt_bytes))
}

/// Minimum master-password length, in Unicode scalar values (not bytes), so
/// CJK passphrases are not penalised against ASCII ones.
const MASTER_PASSWORD_MIN_CHARS: usize = 8;

/// Reject master passwords we are not willing to encrypt a vault with.
///
/// The NUL check is not cosmetic: the passphrase is embedded in a SQLCipher
/// `PRAGMA key` literal, and a NUL byte would truncate that literal — the file
/// would be rekeyed with a passphrase nobody can reproduce.
pub fn validate_master_password(password: &str) -> Result<(), String> {
    if password.contains('\0') {
        return Err("Master password must not contain NUL characters".into());
    }
    if password.trim().is_empty() {
        return Err("Master password must not be empty".into());
    }
    if password.chars().count() < MASTER_PASSWORD_MIN_CHARS {
        return Err(format!(
            "Master password must be at least {} characters",
            MASTER_PASSWORD_MIN_CHARS
        ));
    }
    Ok(())
}

/// Hash a master password for `master_hash` storage using strong Argon2 params.
/// Stored format is a PHC string that embeds the params, so verification
/// remains backwards-compatible with anything hashed before.
///
/// Uses the machine-calibrated cost parameters rather than the fixed floor, so
/// the hash cost tracks the hardware (and matches what `generate_salt_v3`
/// embeds in the salt). The params travel inside the PHC string, so
/// `verify_password` keeps working for hashes made with older settings.
pub fn hash_password(password: &str) -> Result<String, String> {
    let salt = SaltString::generate(&mut OsRng);
    let (m_kib, t) = calibrated_argon2_params();
    let password_hash = argon2_with(m_kib, t)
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

/// Ciphertext written with AAD binding. Prefix prevents an attacker who
/// controls the DB from downgrading v1 records to legacy decrypt.
const CIPHERTEXT_V1_PREFIX: &str = "v1:";

/// Legacy encrypt path — kept for backwards-compatible reads of pre-v1 ciphertext.
/// All NEW writes should go through `encrypt_aad`.
#[allow(dead_code)]
pub fn encrypt(data: &str, key: &[u8; 32]) -> Result<String, String> {
    let cipher = ChaCha20Poly1305::new(Key::from_slice(key));
    let nonce = ChaCha20Poly1305::generate_nonce(&mut OsRng);

    let ciphertext = cipher
        .encrypt(&nonce, data.as_bytes())
        .map_err(|e| e.to_string())?;

    let mut combined = nonce.to_vec();
    combined.extend(ciphertext);

    Ok(BASE64.encode(combined))
}

/// Encrypt with associated data binding. The `aad` is included in the AEAD tag
/// computation, so swapping the resulting ciphertext into a different
/// `(entry_id, field)` slot will fail authentication on decrypt.
pub fn encrypt_aad(data: &str, key: &[u8; 32], aad: &[u8]) -> Result<String, String> {
    let cipher = ChaCha20Poly1305::new(Key::from_slice(key));
    let nonce = ChaCha20Poly1305::generate_nonce(&mut OsRng);

    let payload = Payload {
        msg: data.as_bytes(),
        aad,
    };
    let ciphertext = cipher.encrypt(&nonce, payload).map_err(|e| e.to_string())?;

    let mut combined = nonce.to_vec();
    combined.extend(ciphertext);

    Ok(format!(
        "{}{}",
        CIPHERTEXT_V1_PREFIX,
        BASE64.encode(combined)
    ))
}

/// Legacy decrypt — used directly only as a fallback for pre-v1 ciphertext.
pub fn decrypt(encrypted_data: &str, key: &[u8; 32]) -> Result<String, String> {
    let decoded = BASE64.decode(encrypted_data).map_err(|e| e.to_string())?;

    if decoded.len() < 12 {
        return Err("Invalid data length".into());
    }

    let nonce = Nonce::from_slice(&decoded[0..12]);
    let ciphertext = &decoded[12..];

    let cipher = ChaCha20Poly1305::new(Key::from_slice(key));
    let plaintext = cipher
        .decrypt(nonce, ciphertext)
        .map_err(|e| e.to_string())?;

    String::from_utf8(plaintext).map_err(|e| e.to_string())
}

/// Decrypt with AAD-aware dispatch. v1-prefixed ciphertext is verified against
/// `aad`; everything else falls back to the legacy path so existing vaults
/// keep working until the next re-encrypt round upgrades them in place.
pub fn decrypt_aad(encrypted_data: &str, key: &[u8; 32], aad: &[u8]) -> Result<String, String> {
    if let Some(rest) = encrypted_data.strip_prefix(CIPHERTEXT_V1_PREFIX) {
        let decoded = BASE64.decode(rest).map_err(|e| e.to_string())?;
        if decoded.len() < 12 {
            return Err("Invalid data length".into());
        }
        let nonce = Nonce::from_slice(&decoded[0..12]);
        let cipher = ChaCha20Poly1305::new(Key::from_slice(key));
        let payload = Payload {
            msg: &decoded[12..],
            aad,
        };
        let plaintext = cipher.decrypt(nonce, payload).map_err(|e| e.to_string())?;
        return String::from_utf8(plaintext).map_err(|e| e.to_string());
    }
    decrypt(encrypted_data, key)
}

/// Build the AAD for a given entry+field pair. Centralized so call sites can't
/// drift apart by accident.
pub fn entry_aad(entry_id: &str, field: &str) -> Vec<u8> {
    format!("{}|{}", entry_id, field).into_bytes()
}

/// Domain-separated SQLCipher DB key derivation, retained behind `#[allow(dead_code)]`
/// in case we ever want to bypass SQLCipher's internal PBKDF2 by passing raw key
/// bytes instead of a passphrase. The active code path uses the master password
/// directly as the SQLCipher passphrase and lets SQLCipher's own KDF do the work.
const DB_KEY_CONTEXT: &[u8] = b"glyph/sqlcipher-db-key/v1";

#[allow(dead_code)]
pub fn derive_db_key(data_key: &[u8; 32]) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(data_key);
    h.update(DB_KEY_CONTEXT);
    let digest = h.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

#[allow(dead_code)]
pub fn db_key_as_sqlcipher_pragma(db_key: &[u8; 32]) -> String {
    use std::fmt::Write;
    let mut s = String::with_capacity(2 + 64 + 1);
    s.push_str("x'");
    for b in db_key.iter() {
        let _ = write!(s, "{:02x}", b);
    }
    s.push('\'');
    s
}

/// Encrypt an optional metadata column (title/username/url/category). Empty
/// strings stay `None` to preserve sortable NULLs and to avoid leaking length.
pub fn maybe_encrypt(
    value: &Option<String>,
    key: &[u8; 32],
    aad: &[u8],
) -> Result<Option<String>, String> {
    match value {
        Some(v) if !v.is_empty() => Ok(Some(encrypt_aad(v, key, aad)?)),
        _ => Ok(None),
    }
}

/// Decrypt an optional metadata column. Values without the v1 prefix are
/// treated as legacy plaintext and returned unchanged — this preserves
/// backwards compatibility with vaults written before column encryption.
pub fn maybe_decrypt(
    value: Option<String>,
    key: &[u8; 32],
    aad: &[u8],
) -> Result<Option<String>, String> {
    match value {
        Some(v) if v.starts_with(CIPHERTEXT_V1_PREFIX) => Ok(Some(decrypt_aad(&v, key, aad)?)),
        Some(v) => Ok(Some(v)),
        None => Ok(None),
    }
}

/// Encrypt a *required* metadata column (title). Same dispatch rules as the
/// optional helper but the column never goes NULL.
pub fn encrypt_required(value: &str, key: &[u8; 32], aad: &[u8]) -> Result<String, String> {
    encrypt_aad(value, key, aad)
}

pub fn decrypt_required(value: &str, key: &[u8; 32], aad: &[u8]) -> Result<String, String> {
    if value.starts_with(CIPHERTEXT_V1_PREFIX) {
        decrypt_aad(value, key, aad)
    } else {
        // Legacy vault: this column was written before column-level encryption
        // existed. Reading it back as-is is required for compatibility, but it
        // means the value is sitting in the database in the clear — say so
        // loudly so a support log makes the exposure visible.
        eprintln!("[glyph::crypto] legacy plaintext field detected (rewrite on next save)");
        Ok(value.to_string())
    }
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
    if let Some(body) = salt.strip_prefix(SALT_V3_PREFIX) {
        let (m, t, salt_bytes) = parse_v3_body(body)?;
        argon2_with(m, t)
            .hash_password_into(password.as_bytes(), &salt_bytes, &mut output)
            .map_err(|e| format!("Key derivation failed: {}", e))?;
    } else if let Some(b64) = salt.strip_prefix(SALT_V2_PREFIX) {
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
