use crate::calendar::SourceKind;
use crate::error::AppResult;
use crate::notify::{Notifier, ReminderToast};
use crate::reminders::{rules, scheduler::toast_for};
use crate::secrets::SecretKey;
use crate::state::AppState;
use serde::Serialize;
use specta::Type;
use std::sync::Arc;
use tauri::State;
use tauri_specta::Event;

/// Shows a toast for the next meeting, or a generic one when there is none.
/// Does not touch `reminded_at`.
pub fn send_test_reminder_impl(state: &AppState, notifier: &dyn Notifier) -> AppResult<()> {
    let now = state.clock.now();
    let view = state.calendar()?.view()?;
    let toast = match rules::next_upcoming(&view.meetings, now) {
        Some(m) => toast_for(m, now),
        None => ReminderToast {
            meeting_id: "test".into(),
            title: "Test reminder".into(),
            body: "Reminders are working".into(),
            can_join: false,
        },
    };
    notifier.show(&toast)
}

#[tauri::command]
#[specta::specta]
pub fn send_test_reminder(
    state: State<'_, Arc<AppState>>,
    notifier: State<'_, Arc<dyn Notifier>>,
) -> AppResult<()> {
    send_test_reminder_impl(&state, notifier.inner().as_ref())
}

/// What the sidebar footer shows. Booleans only; no secret ever leaves Rust.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AppStatus {
    pub has_api_key: bool,
    pub calendar_source: SourceKind,
    pub ms_signed_in: bool,
    /// Display name of the signed-in account; `None` until one is recorded.
    pub ms_account: Option<String>,
}

pub fn get_status_impl(state: &AppState) -> AppStatus {
    let has = |k| matches!(state.secrets.get(k), Ok(Some(_)));
    AppStatus {
        has_api_key: has(SecretKey::AnthropicApiKey),
        calendar_source: state
            .calendar()
            .and_then(|c| c.view())
            .map(|v| v.source)
            .unwrap_or(SourceKind::Sample),
        ms_signed_in: has(SecretKey::MsRefreshToken),
        ms_account: None,
    }
}

#[tauri::command]
#[specta::specta]
pub fn get_status(state: State<'_, Arc<AppState>>) -> AppStatus {
    get_status_impl(&state)
}

/// Emitted when the user asks to open a meeting (toast, second launch).
#[derive(Debug, Clone, Serialize, Type, Event)]
pub struct OpenMeeting {
    pub id: String,
}

/// The meeting a cold start was asked to open, once. Home calls this on mount.
#[tauri::command]
#[specta::specta]
pub fn take_pending_open_meeting(state: State<'_, Arc<AppState>>) -> Option<String> {
    state.take_pending_open()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::FixedClock;
    use crate::secrets::{MemorySecretStore, SecretStore};
    use chrono::{Local, TimeZone, Utc};
    use std::sync::Mutex;

    #[derive(Default)]
    struct Recording(Mutex<Vec<ReminderToast>>);

    impl Notifier for Recording {
        fn show(&self, t: &ReminderToast) -> AppResult<()> {
            self.0.lock().unwrap().push(t.clone());
            Ok(())
        }
    }

    fn state() -> AppState {
        let noon = Local.with_ymd_and_hms(2026, 12, 7, 12, 0, 0).unwrap();
        AppState::in_memory(
            Arc::new(MemorySecretStore::default()),
            Arc::new(FixedClock::new(noon.with_timezone(&Utc))),
        )
        .unwrap()
    }

    #[test]
    fn generic_toast_without_meetings() {
        let st = state();
        let n = Recording::default();
        send_test_reminder_impl(&st, &n).unwrap();
        let shown = n.0.lock().unwrap();
        assert_eq!(shown[0].title, "Test reminder");
        assert!(!shown[0].can_join);
    }

    #[test]
    fn get_status_reports_flags() {
        let secrets = Arc::new(MemorySecretStore::default());
        let noon = Local.with_ymd_and_hms(2026, 12, 7, 12, 0, 0).unwrap();
        let st = AppState::in_memory(
            secrets.clone(),
            Arc::new(FixedClock::new(noon.with_timezone(&Utc))),
        )
        .unwrap();
        let s = get_status_impl(&st);
        assert!(!s.has_api_key);
        assert_eq!(s.calendar_source, SourceKind::Sample);
        assert!(!s.ms_signed_in);
        assert_eq!(s.ms_account, None);

        secrets.set(SecretKey::AnthropicApiKey, "sk-test").unwrap();
        secrets.set(SecretKey::MsRefreshToken, "rt-test").unwrap();
        let s = get_status_impl(&st);
        assert!(s.has_api_key);
        assert!(s.ms_signed_in);
        // Only booleans leave the backend, never the key.
        assert!(!format!("{s:?}").contains("sk-test"));
    }

    #[tokio::test]
    async fn toast_for_next_meeting() {
        let st = state();
        st.calendar().unwrap().refresh().await;
        let n = Recording::default();
        send_test_reminder_impl(&st, &n).unwrap();
        let shown = n.0.lock().unwrap();
        assert_eq!(shown[0].meeting_id, "sample-planning");
        assert!(shown[0].can_join);
    }
}
