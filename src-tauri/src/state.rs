use std::sync::Mutex;

pub struct AppState {
    pub key: Mutex<Option<[u8; 32]>>,
}
