use std::sync::{Mutex, MutexGuard};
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

/// Lock a mutex without letting a poisoned mutex take the whole vault down.
///
/// A panic inside any command that touched the lock would otherwise poison it
/// and make every later `lock().unwrap()` panic too — i.e. one transient bug
/// permanently bricks the app until restart. The data behind these locks is a
/// plain `Option`, so recovering the guard is always safe.
fn lock_recover<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub struct AppState {
    pub key: Mutex<Option<EncryptionKey>>,
    /// Wall-clock-ish marker of the last user activity, owned by the backend.
    /// `None` while locked. Stored as `Instant` because we only ever diff it.
    pub last_activity: Mutex<Option<Instant>>,
}

impl Default for AppState {
    fn default() -> Self {
        Self::new()
    }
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
        let guard = lock_recover(&self.key);
        let key = guard.as_ref().ok_or("Unauthorized")?;
        Ok(key.clone())
    }

    /// Cheap auth check — no key copy.
    pub fn require_authenticated(&self) -> Result<(), String> {
        let guard = lock_recover(&self.key);
        if guard.is_none() {
            return Err("Unauthorized".into());
        }
        Ok(())
    }

    /// Whether the vault is currently unlocked.
    pub fn is_unlocked(&self) -> bool {
        lock_recover(&self.key).is_some()
    }

    /// The inverse of [`require_authenticated`], for the handful of commands that
    /// only make sense on the lock screen (backup recovery). Guarding both ways
    /// keeps a single command from being usable in the state it was not designed
    /// for: recovery from inside a live session would swap the file out from
    /// under the pool that is serving the UI.
    pub fn require_locked(&self) -> Result<(), String> {
        if self.is_unlocked() {
            return Err("Vault is unlocked".into());
        }
        Ok(())
    }

    /// Install a freshly derived key (login, register, rekey) and mark activity.
    pub fn set_key(&self, key: EncryptionKey) {
        *lock_recover(&self.key) = Some(key);
        self.touch_activity();
    }

    pub fn touch_activity(&self) {
        *lock_recover(&self.last_activity) = Some(Instant::now());
    }

    pub fn clear(&self) {
        *lock_recover(&self.key) = None;
        *lock_recover(&self.last_activity) = None;
    }
}
