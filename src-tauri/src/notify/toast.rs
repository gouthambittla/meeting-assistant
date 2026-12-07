//! Windows toast notifier (WinRT). The only place WinRT is touched.
//!
//! Action buttons and activation need the app's AppUserModelID to be registered,
//! which the installer's Start-menu shortcut does; under `pnpm tauri dev` the
//! toast may show without working buttons.

use super::{Notifier, ReminderToast, ToastAction, parse_action};
use crate::error::{AppError, AppResult};
use std::sync::Arc;
use tauri_winrt_notification::Toast;

pub struct WindowsToastNotifier {
    app_id: String,
    on_action: Arc<dyn Fn(ToastAction) + Send + Sync>,
}

impl WindowsToastNotifier {
    pub fn new(app_id: &str, on_action: Arc<dyn Fn(ToastAction) + Send + Sync>) -> Self {
        Self {
            app_id: app_id.to_string(),
            on_action,
        }
    }
}

impl Notifier for WindowsToastNotifier {
    fn show(&self, t: &ReminderToast) -> AppResult<()> {
        let mut toast = Toast::new(&self.app_id).title(&t.title).text1(&t.body);
        if t.can_join {
            toast = toast.add_button("Join", &format!("join:{}", t.meeting_id));
        }
        toast = toast.add_button("Open", &format!("open:{}", t.meeting_id));
        let on_action = self.on_action.clone();
        let meeting_id = t.meeting_id.clone();
        toast
            .on_activated(move |arg| {
                // A click on the body carries no argument: open the meeting.
                let action = match arg {
                    None => Some(ToastAction::Open(meeting_id.clone())),
                    Some(a) => parse_action(&a),
                };
                if let Some(a) = action {
                    on_action(a);
                }
                Ok(())
            })
            .show()
            .map_err(|e| AppError::Io(format!("Could not show the notification: {e}")))
    }
}
