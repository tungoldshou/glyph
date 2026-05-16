use std::sync::Mutex;
use std::time::Instant;
use zeroize::{Zeroize, ZeroizeOnDrop};

#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct EncryptionKey(pub [u8; 32]);

impl EncryptionKey {
    pub fn new(key: [u8; 32]) -> Self {
        Self(key)
    }

    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

pub struct AppState {
    pub key: Mutex<Option<EncryptionKey>>,
    /// Wall-clock-ish marker of the last user activity, owned by the backend.
    /// `None` while locked. Stored as `Instant` because we only ever diff it.
    pub last_activity: Mutex<Option<Instant>>,
}

impl AppState {
    pub fn new() -> Self {
        Self {
            key: Mutex::new(None),
            last_activity: Mutex::new(None),
        }
    }

    /// Return a clone of the current key. The returned `EncryptionKey` zeroizes its
    /// inner bytes on drop, so callers can pass `key.as_bytes()` to encryption
    /// helpers without leaving plaintext key material on the stack.
    pub fn require_key(&self) -> Result<EncryptionKey, String> {
        let guard = self.key.lock().unwrap();
        let key = guard.as_ref().ok_or("Unauthorized")?;
        Ok(key.clone())
    }

    /// Cheap auth check — no key copy.
    pub fn require_authenticated(&self) -> Result<(), String> {
        let guard = self.key.lock().unwrap();
        if guard.is_none() {
            return Err("Unauthorized".into());
        }
        Ok(())
    }

    pub fn touch_activity(&self) {
        *self.last_activity.lock().unwrap() = Some(Instant::now());
    }

    pub fn clear(&self) {
        *self.key.lock().unwrap() = None;
        *self.last_activity.lock().unwrap() = None;
    }
}
