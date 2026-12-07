use super::calendar::MeetingsUpdated;
use crate::error::AppResult;
use crate::join::SystemOpener;
use crate::state::AppState;
use std::sync::Arc;
use tauri::{AppHandle, State};
use tauri_specta::Event;

/// Signs in to Microsoft in the system browser, then loads the calendar.
/// Needs a client ID in settings.
#[tauri::command]
#[specta::specta]
pub async fn ms_sign_in(app: AppHandle, state: State<'_, Arc<AppState>>) -> AppResult<()> {
    let view = state.ms_sign_in(&SystemOpener).await?;
    let _ = MeetingsUpdated(view).emit(&app);
    Ok(())
}

/// Forgets the Microsoft session and returns to the sample calendar.
#[tauri::command]
#[specta::specta]
pub fn ms_sign_out(app: AppHandle, state: State<'_, Arc<AppState>>) -> AppResult<()> {
    let view = state.ms_sign_out()?;
    let _ = MeetingsUpdated(view).emit(&app);
    Ok(())
}
