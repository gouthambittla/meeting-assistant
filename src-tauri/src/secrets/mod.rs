use crate::error::AppResult;

mod keyring_store;
mod memory;

pub use keyring_store::KeyringStore;
pub use memory::MemorySecretStore;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SecretKey {
    AnthropicApiKey,
    MsRefreshToken,
    DbKey,
}

impl SecretKey {
    pub fn as_str(&self) -> &'static str {
        match self {
            SecretKey::AnthropicApiKey => "anthropic_api_key",
            SecretKey::MsRefreshToken => "ms_refresh_token",
            SecretKey::DbKey => "db_key",
        }
    }
}

pub trait SecretStore: Send + Sync {
    fn get(&self, k: SecretKey) -> AppResult<Option<String>>;
    fn set(&self, k: SecretKey, v: &str) -> AppResult<()>;
    /// Deleting a missing entry is `Ok`.
    fn delete(&self, k: SecretKey) -> AppResult<()>;
}
