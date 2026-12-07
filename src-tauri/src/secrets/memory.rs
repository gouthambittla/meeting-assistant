use super::{SecretKey, SecretStore};
use crate::error::AppResult;
use std::collections::HashMap;
use std::sync::Mutex;

/// In-memory store for tests.
#[derive(Default)]
pub struct MemorySecretStore {
    map: Mutex<HashMap<SecretKey, String>>,
}

impl SecretStore for MemorySecretStore {
    fn get(&self, k: SecretKey) -> AppResult<Option<String>> {
        Ok(self.map.lock().unwrap().get(&k).cloned())
    }
    fn set(&self, k: SecretKey, v: &str) -> AppResult<()> {
        self.map.lock().unwrap().insert(k, v.to_string());
        Ok(())
    }
    fn delete(&self, k: SecretKey) -> AppResult<()> {
        self.map.lock().unwrap().remove(&k);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn get_missing_is_none() {
        assert_eq!(
            MemorySecretStore::default().get(SecretKey::DbKey).unwrap(),
            None
        );
    }

    #[test]
    fn set_then_get_then_delete() {
        let s = MemorySecretStore::default();
        s.set(SecretKey::AnthropicApiKey, "sk-ant-test-0000")
            .unwrap();
        assert_eq!(
            s.get(SecretKey::AnthropicApiKey).unwrap().as_deref(),
            Some("sk-ant-test-0000")
        );
        s.delete(SecretKey::AnthropicApiKey).unwrap();
        s.delete(SecretKey::AnthropicApiKey).unwrap(); // idempotent
        assert_eq!(s.get(SecretKey::AnthropicApiKey).unwrap(), None);
    }

    #[test]
    fn secret_key_names() {
        assert_eq!(SecretKey::MsRefreshToken.as_str(), "ms_refresh_token");
        assert_eq!(SecretKey::AnthropicApiKey.as_str(), "anthropic_api_key");
        assert_eq!(SecretKey::DbKey.as_str(), "db_key");
    }
}
