pub mod ai;
pub mod auth;
pub mod calendar;
pub mod settings;

use crate::error::AppResult;
use crate::state::{AppState, StartupState};
use tauri::State;

#[tauri::command]
#[specta::specta]
pub fn get_startup_state(state: State<'_, AppState>) -> StartupState {
    state.startup_state()
}

#[tauri::command]
#[specta::specta]
pub fn reset_local_data(state: State<'_, AppState>) -> AppResult<()> {
    state.reset()
}
