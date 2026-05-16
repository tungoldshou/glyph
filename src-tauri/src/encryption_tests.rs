use crate::encryption;

#[test]
fn test_hash_password() {
    let password = "my_secret_password";
    let hash = encryption::hash_password(password).expect("hashing failed");
    assert!(!hash.is_empty());
    assert!(hash.starts_with("$argon2"));
}

#[test]
fn test_verify_password() {
    let password = "my_secret_password";
    let hash = encryption::hash_password(password).unwrap();
    assert!(encryption::verify_password(password, &hash));
    assert!(!encryption::verify_password("wrong_password", &hash));
}

#[test]
fn test_derive_key_stable() {
    let password = "password123";
    let salt = "fixed_salt_uuid";
    let key1 = encryption::derive_key(password, salt).unwrap();
    let key2 = encryption::derive_key(password, salt).unwrap();
    assert_eq!(key1, key2);

    let key3 = encryption::derive_key("different_password", salt).unwrap();
    assert_ne!(key1, key3);
}

#[test]
fn test_encrypt_decrypt() {
    let password = "user_password";
    let salt = "random_salt";
    let key = encryption::derive_key(password, salt).unwrap();

    let plaintext = "This is a secret message!";
    let encrypted = encryption::encrypt(plaintext, &key).expect("encryption failed");
    
    assert_ne!(plaintext, encrypted);
    
    let decrypted = encryption::decrypt(&encrypted, &key).expect("decryption failed");
    assert_eq!(plaintext, decrypted);
}

#[test]
fn test_decrypt_invalid_key() {
    let password = "user_password";
    let salt = "some_random_salt_string_sufficiently_long";
    let key = encryption::derive_key(password, salt).unwrap();

    let encrypted = encryption::encrypt("data", &key).unwrap();

    let wrong_key = encryption::derive_key("wrong_password", salt).unwrap();
    let result = encryption::decrypt(&encrypted, &wrong_key);
    assert!(result.is_err());
}

#[test]
fn test_v2_salt_format_and_detection() {
    let salt = encryption::generate_salt_v2();
    assert!(salt.starts_with("v2:"));
    assert!(encryption::is_v2_salt(&salt));

    // Legacy UUID-shaped salt must not be classified as v2.
    let legacy = "550e8400-e29b-41d4-a716-446655440000";
    assert!(!encryption::is_v2_salt(legacy));
}

#[test]
fn test_v2_salt_round_trip_and_isolation() {
    // Two v2 salts produced back-to-back must be unique.
    let a = encryption::generate_salt_v2();
    let b = encryption::generate_salt_v2();
    assert_ne!(a, b);

    // Same password + same v2 salt is deterministic.
    let pwd = "correct horse battery staple";
    let k1 = encryption::derive_key(pwd, &a).unwrap();
    let k2 = encryption::derive_key(pwd, &a).unwrap();
    assert_eq!(k1, k2);

    // Different v2 salt yields a different key for the same password.
    let k_other = encryption::derive_key(pwd, &b).unwrap();
    assert_ne!(k1, k_other);

    // Encrypt/decrypt cycles through the v2-derived key.
    let ct = encryption::encrypt("v2 payload", &k1).unwrap();
    let pt = encryption::decrypt(&ct, &k1).unwrap();
    assert_eq!(pt, "v2 payload");
}

#[test]
fn test_aad_round_trip() {
    let key = encryption::derive_key("pw", &encryption::generate_salt_v3()).unwrap();
    let aad_a = encryption::entry_aad("entry-A", "password");
    let aad_b = encryption::entry_aad("entry-B", "password");

    let ct = encryption::encrypt_aad("secret", &key, &aad_a).unwrap();
    assert!(ct.starts_with("v1:"), "AAD ciphertext must carry v1 prefix");

    // Same AAD round-trips cleanly.
    let pt = encryption::decrypt_aad(&ct, &key, &aad_a).unwrap();
    assert_eq!(pt, "secret");

    // Swapping the ciphertext to a different entry slot must fail.
    assert!(encryption::decrypt_aad(&ct, &key, &aad_b).is_err());
}

#[test]
fn test_legacy_ciphertext_decrypts_via_aad_path() {
    // A pre-v1 ciphertext (no `v1:` prefix) must still open through decrypt_aad
    // so existing vaults keep working until the next rekey round.
    let key = encryption::derive_key("pw", &encryption::generate_salt_v3()).unwrap();
    let legacy = encryption::encrypt("legacy", &key).unwrap();
    assert!(!legacy.starts_with("v1:"));
    // AAD is ignored on legacy ciphertext.
    let pt = encryption::decrypt_aad(&legacy, &key, b"ignored").unwrap();
    assert_eq!(pt, "legacy");
}

#[test]
fn test_v3_salt_with_calibrated_params() {
    let salt = encryption::generate_salt_v3();
    assert!(salt.starts_with("v3:"));
    assert!(encryption::is_modern_salt(&salt));
    // Round-trip a key derivation through v3.
    let k1 = encryption::derive_key("pw", &salt).unwrap();
    let k2 = encryption::derive_key("pw", &salt).unwrap();
    assert_eq!(k1, k2);
}

#[test]
fn test_db_key_is_deterministic_and_distinct() {
    let data_key = [42u8; 32];
    let db_key_a = encryption::derive_db_key(&data_key);
    let db_key_b = encryption::derive_db_key(&data_key);
    assert_eq!(db_key_a, db_key_b, "same input must yield same db key");

    // Different data key → different db key.
    let other = [7u8; 32];
    let db_key_other = encryption::derive_db_key(&other);
    assert_ne!(db_key_a, db_key_other);

    // db_key must not equal data_key (domain separation worked).
    assert_ne!(db_key_a, data_key);
}

#[test]
fn test_db_key_sqlcipher_pragma_format() {
    let data_key = [0xab; 32];
    let db_key = encryption::derive_db_key(&data_key);
    let p = encryption::db_key_as_sqlcipher_pragma(&db_key);
    assert!(p.starts_with("x'") && p.ends_with('\''));
    // 64 hex digits between the quotes.
    assert_eq!(p.len(), 2 + 64 + 1);
    assert!(p.chars().skip(2).take(64).all(|c| c.is_ascii_hexdigit()));
}

#[test]
fn test_legacy_and_v2_keys_are_independent() {
    // A given password produces different keys under legacy vs v2 salts,
    // proving the migration must re-encrypt ciphertext, not just swap salts.
    let pwd = "vault-password";
    let legacy_salt = "uuid-like-but-not-v2";
    let v2_salt = encryption::generate_salt_v2();

    let legacy_key = encryption::derive_key(pwd, legacy_salt).unwrap();
    let v2_key = encryption::derive_key(pwd, &v2_salt).unwrap();
    assert_ne!(legacy_key, v2_key);

    // Ciphertext made with the legacy key cannot be opened with the v2 key.
    let ct = encryption::encrypt("payload", &legacy_key).unwrap();
    assert!(encryption::decrypt(&ct, &v2_key).is_err());
}
