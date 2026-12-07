//! System tray, window residency and dispatch of launch/toast actions.

use crate::args::LaunchAction;
use crate::commands::system::OpenMeeting;
use crate::error::AppResult;
use crate::join::JoinedVia;
use crate::state::AppState;
use std::sync::Arc;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};
use tauri_specta::Event;

/// What the dispatcher needs from the UI; faked in tests.
pub trait Ui {
    fn show_window(&self);
    /// Remember the id for a web view that is not listening yet and tell a
    /// running one to open it.
    fn open_meeting(&self, id: &str);
}

/// Acts on `action`. `join` opens the Teams link; if it fails the user is
/// taken to the meeting so they can see why. Holds no locks.
pub fn dispatch(
    ui: &dyn Ui,
    action: LaunchAction,
    join: impl FnOnce(&str) -> AppResult<JoinedVia>,
) {
    match action {
        LaunchAction::None => ui.show_window(),
        LaunchAction::OpenMeeting(id) => {
            ui.show_window();
            ui.open_meeting(&id);
        }
        LaunchAction::Join(id) => {
            if join(&id).is_err() {
                ui.show_window();
                ui.open_meeting(&id);
            }
        }
    }
}

/// `Ui` over the real app handle.
pub struct AppUi(pub AppHandle);

impl Ui for AppUi {
    fn show_window(&self) {
        show_main_window(&self.0);
    }
    fn open_meeting(&self, id: &str) {
        self.0.state::<Arc<AppState>>().set_pending_open(id);
        let _ = OpenMeeting { id: id.to_string() }.emit(&self.0);
    }
}

pub fn show_main_window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

/// Runs `action` against the real app (toast buttons, second launches).
pub fn handle_action(app: &AppHandle, action: LaunchAction) {
    let state = app.state::<Arc<AppState>>().inner().clone();
    dispatch(&AppUi(app.clone()), action, |id| state.join_meeting(id));
}

/// Creates the tray icon: tooltip, Open/Quit menu, left click shows the window.
pub fn setup_tray(app: &AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &quit])?;
    let mut tray = TrayIconBuilder::with_id("main")
        .tooltip("Meeting Assistant")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => show_main_window(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::AppError;
    use std::cell::RefCell;

    #[derive(Default)]
    struct FakeUi(RefCell<Vec<String>>);
    impl Ui for FakeUi {
        fn show_window(&self) {
            self.0.borrow_mut().push("show".into());
        }
        fn open_meeting(&self, id: &str) {
            self.0.borrow_mut().push(format!("open:{id}"));
        }
    }

    fn ok(_: &str) -> AppResult<JoinedVia> {
        Ok(JoinedVia::Browser)
    }
    fn fail(_: &str) -> AppResult<JoinedVia> {
        Err(AppError::NotFound("Meeting not found".into()))
    }

    #[test]
    fn no_args_just_shows_window() {
        let ui = FakeUi::default();
        dispatch(&ui, LaunchAction::None, ok);
        assert_eq!(*ui.0.borrow(), ["show"]);
    }

    #[test]
    fn open_shows_then_opens_meeting() {
        let ui = FakeUi::default();
        dispatch(&ui, LaunchAction::OpenMeeting("m1".into()), ok);
        assert_eq!(*ui.0.borrow(), ["show", "open:m1"]);
    }

    #[test]
    fn join_success_leaves_window_alone() {
        let ui = FakeUi::default();
        dispatch(&ui, LaunchAction::Join("m1".into()), ok);
        assert!(ui.0.borrow().is_empty());
    }

    #[test]
    fn join_failure_shows_the_meeting() {
        let ui = FakeUi::default();
        dispatch(&ui, LaunchAction::Join("m1".into()), fail);
        assert_eq!(*ui.0.borrow(), ["show", "open:m1"]);
    }
}
