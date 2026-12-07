pub mod calendar;
pub mod clock;
pub mod commands;
pub mod db;
pub mod error;
pub mod secrets;
pub mod state;

use std::sync::Arc;
use tauri::Manager;
use tauri_specta::{Builder, collect_commands, collect_events};

const KEYRING_SERVICE: &str = "com.meetingassistant.desktop";

/// All commands and events exposed to the web view.
pub fn specta_builder() -> Builder<tauri::Wry> {
    Builder::<tauri::Wry>::new()
        .commands(collect_commands![
            commands::get_startup_state,
            commands::reset_local_data,
            commands::settings::get_settings,
            commands::settings::save_settings,
        ])
        .events(collect_events![commands::settings::SettingsChanged])
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = specta_builder();
    tauri::Builder::default()
        .invoke_handler(builder.invoke_handler())
        .setup(move |app| {
            builder.mount_events(app);
            let dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&dir)?;
            let state = state::AppState::open(
                dir.join("app.db"),
                Arc::new(secrets::KeyringStore::new(KEYRING_SERVICE)),
                Arc::new(clock::SystemClock),
            )?;
            app.manage(state);
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    use specta_typescript::Typescript;

    #[test]
    fn export_bindings() {
        super::specta_builder()
            .export(
                Typescript::default().header("// GENERATED — do not edit\n// @ts-nocheck"),
                "../src/lib/ipc/bindings.ts",
            )
            .expect("export bindings");
    }
}
