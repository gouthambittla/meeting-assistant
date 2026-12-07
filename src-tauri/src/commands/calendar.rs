use crate::calendar::MeetingsView;
use crate::error::AppResult;
use crate::join::JoinedVia;
use crate::state::AppState;
use serde::Serialize;
use specta::Type;
use std::sync::Arc;
use tauri::{AppHandle, State};
use tauri_specta::Event;

/// Emitted after every calendar refresh, with the resulting view.
#[derive(Debug, Clone, Serialize, Type, Event)]
pub struct MeetingsUpdated(pub MeetingsView);

#[tauri::command]
#[specta::specta]
pub fn list_meetings(state: State<'_, Arc<AppState>>) -> AppResult<MeetingsView> {
    state.calendar()?.view()
}

/// Refreshes from the calendar. Fails only while the app is locked; a failed
/// fetch comes back as the cached view with `refreshError` set.
#[tauri::command]
#[specta::specta]
pub async fn refresh_calendar(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> AppResult<MeetingsView> {
    let view = state.calendar()?.refresh().await;
    let _ = MeetingsUpdated(view.clone()).emit(&app);
    Ok(view)
}

/// Opens the meeting's Teams link (Teams app, else the browser).
#[tauri::command]
#[specta::specta]
pub fn join_meeting(state: State<'_, Arc<AppState>>, id: String) -> AppResult<JoinedVia> {
    state.join_meeting(&id)
}
