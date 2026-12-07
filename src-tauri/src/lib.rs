pub mod ai;
pub mod auth;
pub mod calendar;
pub mod clock;
pub mod commands;
pub mod db;
pub mod error;
pub mod join;
pub mod notify;
pub mod reminders;
pub mod secrets;
pub mod state;

use std::sync::Arc;
use tauri::Manager;
use tauri_specta::{Builder, collect_commands, collect_events};

const KEYRING_SERVICE: &str = "com.meetingassistant.desktop";
/// AppUserModelID for toasts: the bundle identifier.
const TOAST_APP_ID: &str = "com.meetingassistant.desktop";

/// All commands and events exposed to the web view.
pub fn specta_builder() -> Builder<tauri::Wry> {
    Builder::<tauri::Wry>::new()
        .commands(collect_commands![
            commands::get_startup_state,
            commands::reset_local_data,
            commands::settings::get_settings,
            commands::settings::save_settings,
            commands::calendar::list_meetings,
            commands::calendar::join_meeting,
            commands::calendar::refresh_calendar,
            commands::auth::ms_sign_in,
            commands::auth::ms_sign_out,
            commands::ai::set_api_key,
            commands::ai::clear_api_key,
            commands::ai::test_claude,
            commands::system::send_test_reminder,
        ])
        .events(collect_events![
            commands::settings::SettingsChanged,
            commands::calendar::MeetingsUpdated
        ])
}

/// Refreshes the calendar on start, every five minutes, and right after the
/// laptop resumes from sleep. Does nothing while the app is locked.
fn spawn_refresh_loop(app: tauri::AppHandle) {
    use calendar::service::{POLL_INTERVAL, REFRESH_INTERVAL, refresh_due};
    use tauri_specta::Event;
    tauri::async_runtime::spawn(async move {
        let mut last_poll = chrono::Utc::now();
        let mut last_refresh: Option<chrono::DateTime<chrono::Utc>> = None;
        loop {
            let now = chrono::Utc::now();
            let due =
                last_refresh.is_none_or(|lr| refresh_due(last_poll, lr, now, REFRESH_INTERVAL));
            last_poll = now;
            if due {
                let state = app.state::<Arc<state::AppState>>();
                // A locked app has no calendar; try again on the next poll.
                if let Ok(cal) = state.calendar() {
                    let view = cal.refresh().await;
                    let _ = commands::calendar::MeetingsUpdated(view).emit(&app);
                    last_refresh = Some(chrono::Utc::now());
                }
            }
            tokio::time::sleep(POLL_INTERVAL).await;
        }
    });
}

/// The toast notifier. Toast actions are only partly wired: `Open` shows and
/// focuses the main window; the `open-meeting` event arrives in Task 10 and
/// joining in Task 11. Toasts and their buttons need the installed build, which
/// registers the AppUserModelID (the bundle identifier).
fn build_notifier(app: tauri::AppHandle) -> Arc<dyn notify::Notifier> {
    #[cfg(windows)]
    {
        use notify::ToastAction;
        let on_action = Arc::new(move |action: ToastAction| match action {
            ToastAction::Open(_id) => {
                // Task 10: emit `open-meeting` with the id.
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.show();
                    let _ = w.unminimize();
                    let _ = w.set_focus();
                }
            }
            ToastAction::Join(_id) => {
                // Task 10/11: join the meeting; nothing to do yet.
            }
        });
        Arc::new(notify::toast::WindowsToastNotifier::new(
            TOAST_APP_ID,
            on_action,
        ))
    }
    #[cfg(not(windows))]
    {
        let _ = app;
        struct Silent;
        impl notify::Notifier for Silent {
            fn show(&self, _: &notify::ReminderToast) -> error::AppResult<()> {
                Ok(())
            }
        }
        Arc::new(Silent)
    }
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
            let state = Arc::new(state::AppState::open(
                dir.join("app.db"),
                Arc::new(secrets::KeyringStore::new(KEYRING_SERVICE)),
                Arc::new(clock::SystemClock),
            )?);
            app.manage(state.clone());
            let notifier = build_notifier(app.handle().clone());
            app.manage(notifier.clone());
            // `block_on` enters the async runtime so the scheduler can spawn.
            let scheduler = tauri::async_runtime::block_on(async {
                reminders::Scheduler::spawn(state, notifier)
            });
            app.manage(scheduler);
            spawn_refresh_loop(app.handle().clone());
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
