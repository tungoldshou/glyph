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
    let key1 = encryption::derive_key(password, salt);
    let key2 = encryption::derive_key(password, salt);
    assert_eq!(key1, key2);

    let key3 = encryption::derive_key("different_password", salt);
    assert_ne!(key1, key3);
}

#[test]
fn test_encrypt_decrypt() {
    let password = "user_password";
    let salt = "random_salt";
    let key = encryption::derive_key(password, salt);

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
    let key = encryption::derive_key(password, salt);
    
    let encrypted = encryption::encrypt("data", &key).unwrap();
    
    let wrong_key = encryption::derive_key("wrong_password", salt);
    // Decryption might fail or produce garbage (Poly1305 check should fail authentication tag if using AEAD correcty)
    // chacha20poly1305 is AEAD, so it returns error if tag mismatches.
    let result = encryption::decrypt(&encrypted, &wrong_key);
    assert!(result.is_err());
}
