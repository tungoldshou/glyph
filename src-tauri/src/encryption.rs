use argon2::{
    password_hash::{
        rand_core::OsRng,
        PasswordHash, PasswordHasher, PasswordVerifier, SaltString
    },
    Argon2
};
use chacha20poly1305::{
    aead::{Aead, AeadCore, KeyInit},
    ChaCha20Poly1305, Key, Nonce
};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};


pub fn hash_password(password: &str) -> Result<String, String> {
    let salt = SaltString::generate(&mut OsRng);
    let argon2 = Argon2::default();
    let password_hash = argon2.hash_password(password.as_bytes(), &salt)
        .map_err(|e| e.to_string())?;
    Ok(password_hash.to_string())
}

pub fn verify_password(password: &str, hash: &str) -> bool {
    let parsed_hash = match PasswordHash::new(hash) {
        Ok(h) => h,
        Err(_) => return false,
    };
    Argon2::default().verify_password(password.as_bytes(), &parsed_hash).is_ok()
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

pub fn derive_key(password: &str, salt: &str) -> Result<[u8; 32], String> {
    let argon2 = Argon2::default();
    let mut output = [0u8; 32];
    argon2.hash_password_into(password.as_bytes(), salt.as_bytes(), &mut output)
        .map_err(|e| format!("Key derivation failed: {}", e))?;
    Ok(output)
}
