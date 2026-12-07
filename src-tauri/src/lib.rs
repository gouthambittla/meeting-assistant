pub mod ai;
pub mod args;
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
pub mod tray;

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
            commands::retry_unlock,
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
            commands::system::take_pending_open_meeting,
            commands::system::get_status,
        ])
        .events(collect_events![
            commands::settings::SettingsChanged,
            commands::calendar::MeetingsUpdated,
            commands::system::OpenMeeting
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

/// The toast notifier. Toast actions go through `tray::handle_action`. Toasts
/// and their buttons need the installed build, which registers the
/// AppUserModelID (the bundle identifier).
fn build_notifier(app: tauri::AppHandle) -> Arc<dyn notify::Notifier> {
    #[cfg(windows)]
    {
        use notify::ToastAction;
        let on_action = Arc::new(move |action: ToastAction| {
            let launch = match action {
                ToastAction::Open(id) => args::LaunchAction::OpenMeeting(id),
                ToastAction::Join(id) => args::LaunchAction::Join(id),
            };
            tray::handle_action(&app, launch);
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
    let argv: Vec<String> = std::env::args().collect();
    let hidden = args::launched_hidden(&argv);
    tauri::Builder::default()
        // Must be registered first. A second launch forwards its arguments here.
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            tray::handle_action(app, args::parse_args(&argv));
        }))
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec![args::AUTOSTART_ARG]),
        ))
        .on_window_event(|window, event| {
            // Closing hides to the tray; "Quit" in the tray menu exits.
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .invoke_handler(builder.invoke_handler())
        .setup(move |app| {
            builder.mount_events(app);
            let dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&dir)?;
            // Never fails: an unopenable database starts the app locked, and
            // the UI offers a reset instead of the process exiting.
            let state = Arc::new(state::AppState::open(
                dir.join("app.db"),
                Arc::new(secrets::KeyringStore::new(KEYRING_SERVICE)),
                Arc::new(clock::SystemClock),
            ));
            app.manage(state.clone());
            let notifier = build_notifier(app.handle().clone());
            app.manage(notifier.clone());
            // `block_on` enters the async runtime so the scheduler can spawn.
            let scheduler = tauri::async_runtime::block_on(async {
                reminders::Scheduler::spawn(state, notifier)
            });
            app.manage(scheduler);
            spawn_refresh_loop(app.handle().clone());
            tray::setup_tray(app.handle())?;
            // The window starts hidden (config); autostart keeps it in the tray.
            if !hidden {
                tray::show_main_window(app.handle());
            }
            // A cold start with `--open-meeting`/`--join` acts on the first launch too.
            let launch = args::parse_args(&argv);
            if launch != args::LaunchAction::None {
                tray::handle_action(app.handle(), launch);
            }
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
