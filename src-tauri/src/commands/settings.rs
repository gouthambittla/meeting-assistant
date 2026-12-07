use crate::db::Settings;
use crate::error::AppResult;
use crate::reminders::SchedulerHandle;
use crate::state::AppState;
use serde::{Deserialize, Serialize};
use specta::Type;
use std::sync::Arc;
use tauri::{AppHandle, State};
use tauri_plugin_autostart::ManagerExt;
use tauri_specta::Event;

/// Emitted after settings were saved.
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
pub struct SettingsChanged(pub Settings);

/// What to do to make autostart match `want`, given its `current` state.
pub fn autostart_change(want: bool, current: bool) -> Option<bool> {
    (want != current).then_some(want)
}

/// Makes Windows autostart match `Settings.start_with_windows`. A failure is
/// logged and ignored: the settings are already saved and the toggle is retried
/// on the next save.
fn sync_autostart(app: &AppHandle, want: bool) {
    let launch = app.autolaunch();
    let current = launch.is_enabled().unwrap_or(!want);
    let result = match autostart_change(want, current) {
        Some(true) => launch.enable(),
        Some(false) => launch.disable(),
        None => return,
    };
    if let Err(e) = result {
        eprintln!("could not change autostart: {e}");
    }
}

pub fn get_settings_impl(state: &AppState) -> AppResult<Settings> {
    state.settings()
}

pub fn save_settings_impl(state: &AppState, s: Settings) -> AppResult<Settings> {
    state.save_settings(s)
}

#[tauri::command]
#[specta::specta]
pub fn get_settings(state: State<'_, Arc<AppState>>) -> AppResult<Settings> {
    get_settings_impl(&state)
}

#[tauri::command]
#[specta::specta]
pub fn save_settings(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    scheduler: State<'_, SchedulerHandle>,
    settings: Settings,
) -> AppResult<Settings> {
    let saved = save_settings_impl(&state, settings)?;
    // The reminder lead time may have changed.
    scheduler.rearm();
    sync_autostart(&app, saved.start_with_windows);
    // A failed emit must not fail a save that already succeeded.
    let _ = SettingsChanged(saved.clone()).emit(&app);
    // Changing the Microsoft app signs out and swaps the calendar source.
    if let Ok(view) = state.calendar().and_then(|c| c.view()) {
        let _ = super::calendar::MeetingsUpdated(view).emit(&app);
    }
    Ok(saved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::SystemClock;
    use crate::error::AppError;
    use crate::secrets::MemorySecretStore;
    use std::sync::Arc;

    fn state() -> AppState {
        AppState::in_memory(
            Arc::new(MemorySecretStore::default()),
            Arc::new(SystemClock),
        )
        .unwrap()
    }

    #[test]
    fn autostart_changes_only_when_needed() {
        assert_eq!(autostart_change(true, false), Some(true));
        assert_eq!(autostart_change(false, true), Some(false));
        assert_eq!(autostart_change(true, true), None);
        assert_eq!(autostart_change(false, false), None);
    }

    #[test]
    fn save_then_get_returns_saved() {
        let st = state();
        let s = Settings {
            reminder_minutes: 25,
            ..Settings::default()
        };
        assert_eq!(save_settings_impl(&st, s.clone()).unwrap(), s);
        assert_eq!(get_settings_impl(&st).unwrap(), s);
    }

    #[test]
    fn invalid_settings_rejected_and_stored_value_unchanged() {
        let st = state();
        let bad = Settings {
            reminder_minutes: 61,
            ..Settings::default()
        };
        assert!(matches!(
            save_settings_impl(&st, bad),
            Err(AppError::InvalidInput(_))
        ));
        assert_eq!(get_settings_impl(&st).unwrap(), Settings::default());
    }
}
