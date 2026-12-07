use crate::ai::ProviderHealth;
use crate::error::{AppError, AppResult};
use crate::secrets::SecretKey;
use crate::state::AppState;
use std::sync::Arc;
use tauri::State;

pub fn set_api_key_impl(state: &AppState, key: &str) -> AppResult<()> {
    let key = key.trim();
    if key.is_empty() {
        return Err(AppError::InvalidInput("API key is empty".into()));
    }
    state.secrets.set(SecretKey::AnthropicApiKey, key)
}

pub fn clear_api_key_impl(state: &AppState) -> AppResult<()> {
    state.secrets.delete(SecretKey::AnthropicApiKey)
}

/// Needs the database (the model comes from settings), so a locked app fails
/// with `DbKeyMissing`.
pub async fn test_claude_impl(state: &AppState) -> AppResult<ProviderHealth> {
    state.db()?;
    Ok(state.ai().check().await?)
}

#[tauri::command]
#[specta::specta]
pub fn set_api_key(state: State<'_, Arc<AppState>>, key: String) -> AppResult<()> {
    set_api_key_impl(&state, &key)
}

#[tauri::command]
#[specta::specta]
pub fn clear_api_key(state: State<'_, Arc<AppState>>) -> AppResult<()> {
    clear_api_key_impl(&state)
}

#[tauri::command]
#[specta::specta]
pub async fn test_claude(state: State<'_, Arc<AppState>>) -> AppResult<ProviderHealth> {
    test_claude_impl(&state).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::SystemClock;
    use crate::db::Db;
    use crate::secrets::{MemorySecretStore, SecretStore};
    use std::sync::Arc;

    fn state() -> (AppState, Arc<MemorySecretStore>) {
        let secrets = Arc::new(MemorySecretStore::default());
        let st = AppState::in_memory(secrets.clone(), Arc::new(SystemClock)).unwrap();
        (st, secrets)
    }

    #[test]
    fn set_api_key_trims() {
        let (st, secrets) = state();
        set_api_key_impl(&st, "  sk-ant-test-0000\n").unwrap();
        assert_eq!(
            secrets.get(SecretKey::AnthropicApiKey).unwrap().as_deref(),
            Some("sk-ant-test-0000")
        );
    }

    #[test]
    fn set_api_key_rejects_blank() {
        let (st, secrets) = state();
        assert_eq!(
            set_api_key_impl(&st, " \t\n").unwrap_err(),
            AppError::InvalidInput("API key is empty".into())
        );
        assert_eq!(secrets.get(SecretKey::AnthropicApiKey).unwrap(), None);
    }

    #[test]
    fn clear_api_key_removes() {
        let (st, secrets) = state();
        set_api_key_impl(&st, "sk-ant-test-0000").unwrap();
        clear_api_key_impl(&st).unwrap();
        assert_eq!(secrets.get(SecretKey::AnthropicApiKey).unwrap(), None);
        // Clearing again is fine.
        clear_api_key_impl(&st).unwrap();
    }

    #[tokio::test]
    async fn test_claude_without_key_is_missing_api_key() {
        let (st, _) = state();
        assert_eq!(
            test_claude_impl(&st).await.unwrap_err(),
            AppError::Ai(crate::ai::AiError::MissingApiKey)
        );
    }

    #[tokio::test]
    async fn locked_app_can_set_key_but_test_claude_needs_the_db() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.db");
        let secrets: Arc<dyn SecretStore> = Arc::new(MemorySecretStore::default());
        drop(Db::open(&path, secrets.as_ref()).unwrap());
        secrets.delete(SecretKey::DbKey).unwrap();
        let st = AppState::open(path, secrets.clone(), Arc::new(SystemClock)).unwrap();
        assert!(st.is_locked());

        set_api_key_impl(&st, "sk-ant-test-0000").unwrap();
        assert!(secrets.get(SecretKey::AnthropicApiKey).unwrap().is_some());
        assert_eq!(
            test_claude_impl(&st).await.unwrap_err(),
            AppError::DbKeyMissing
        );
        clear_api_key_impl(&st).unwrap();
    }
}
