use super::{SecretKey, SecretStore};
use crate::error::{AppError, AppResult};

/// Windows Credential Manager backed store.
pub struct KeyringStore {
    service: String,
}

impl KeyringStore {
    pub fn new(service: &str) -> Self {
        Self {
            service: service.to_string(),
        }
    }

    fn entry(&self, k: SecretKey) -> AppResult<keyring::Entry> {
        keyring::Entry::new(&self.service, k.as_str()).map_err(map_err)
    }
}

// Messages never include the secret value.
fn map_err(e: keyring::Error) -> AppError {
    AppError::Secret(format!("credential store error: {e}"))
}

impl SecretStore for KeyringStore {
    fn get(&self, k: SecretKey) -> AppResult<Option<String>> {
        match self.entry(k)?.get_password() {
            Ok(v) => Ok(Some(v)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(map_err(e)),
        }
    }

    fn set(&self, k: SecretKey, v: &str) -> AppResult<()> {
        self.entry(k)?.set_password(v).map_err(map_err)
    }

    fn delete(&self, k: SecretKey) -> AppResult<()> {
        match self.entry(k)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(map_err(e)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Manual only: touches the real Windows Credential Manager.
    #[test]
    #[ignore]
    fn keyring_roundtrip_real() {
        let s = KeyringStore::new("com.meetingassistant.desktop.test");
        s.set(SecretKey::DbKey, "test-value-0000").unwrap();
        assert_eq!(
            s.get(SecretKey::DbKey).unwrap().as_deref(),
            Some("test-value-0000")
        );
        s.delete(SecretKey::DbKey).unwrap();
        s.delete(SecretKey::DbKey).unwrap();
        assert_eq!(s.get(SecretKey::DbKey).unwrap(), None);
    }
}
