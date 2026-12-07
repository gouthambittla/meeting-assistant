//! Desktop notifications behind the `Notifier` trait.

#[cfg(windows)]
pub mod toast;

use crate::error::AppResult;

/// What a reminder toast shows. Never put secrets in these fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReminderToast {
    pub meeting_id: String,
    pub title: String,
    pub body: String,
    pub can_join: bool,
}

pub trait Notifier: Send + Sync {
    fn show(&self, t: &ReminderToast) -> AppResult<()>;
}

/// What the user chose on a toast; the payload is the meeting id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToastAction {
    Join(String),
    Open(String),
}

const MAX_ID_LEN: usize = 1024;

/// Parses a toast activation argument (`join:<id>` or `open:<id>`). Anything
/// else (unknown verb, empty or oversized id, control characters) is ignored.
pub fn parse_action(arg: &str) -> Option<ToastAction> {
    let (verb, id) = arg.split_once(':')?;
    if id.is_empty() || id.len() > MAX_ID_LEN || id.chars().any(char::is_control) {
        return None;
    }
    match verb {
        "join" => Some(ToastAction::Join(id.to_string())),
        "open" => Some(ToastAction::Open(id.to_string())),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_join_and_open() {
        assert_eq!(
            parse_action("join:abc"),
            Some(ToastAction::Join("abc".into()))
        );
        assert_eq!(
            parse_action("open:AAMk=:x"),
            Some(ToastAction::Open("AAMk=:x".into()))
        );
    }

    #[test]
    fn rejects_everything_else() {
        for bad in [
            "",
            "join",
            "join:",
            "open:",
            "delete:abc",
            "JOIN:abc",
            "https://example.com",
            "join:a\nb",
        ] {
            assert_eq!(parse_action(bad), None, "{bad:?}");
        }
        assert_eq!(parse_action(&format!("open:{}", "x".repeat(2000))), None);
    }
}
