pub mod ai;
pub mod auth;
pub mod calendar;
pub mod settings;
pub mod system;

use crate::error::AppResult;
use crate::reminders::SchedulerHandle;
use crate::state::{AppState, StartupState};
use std::sync::Arc;
use tauri::State;

#[tauri::command]
#[specta::specta]
pub fn get_startup_state(state: State<'_, Arc<AppState>>) -> StartupState {
    state.startup_state()
}

#[tauri::command]
#[specta::specta]
pub fn reset_local_data(
    state: State<'_, Arc<AppState>>,
    scheduler: State<'_, SchedulerHandle>,
) -> AppResult<()> {
    state.reset()?;
    scheduler.rearm();
    Ok(())
}
