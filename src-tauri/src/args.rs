//! Command-line arguments: toast fallbacks, second-instance launches and
//! autostart. Pure parsing; acting on the result lives in `tray.rs`.

/// Argument that Windows autostart passes so the app starts hidden in the tray.
pub const AUTOSTART_ARG: &str = "--autostart";

/// What a launch (first or second instance) asks the running app to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchAction {
    None,
    OpenMeeting(String),
    Join(String),
}

const MAX_ID_LEN: usize = 1024;

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= MAX_ID_LEN && !id.chars().any(char::is_control)
}

/// Parses `--open-meeting <id>` or `--join <id>` from `args` (the program name
/// may be first; it is ignored). Unknown flags, a missing or invalid value, or
/// no flag give `LaunchAction::None`.
pub fn parse_args(args: &[String]) -> LaunchAction {
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let make: fn(String) -> LaunchAction = match arg.as_str() {
            "--open-meeting" => LaunchAction::OpenMeeting,
            "--join" => LaunchAction::Join,
            _ => continue,
        };
        return match it.next() {
            Some(id) if valid_id(id) => make(id.clone()),
            _ => LaunchAction::None,
        };
    }
    LaunchAction::None
}

/// True when the app was started by Windows autostart and should stay hidden.
pub fn launched_hidden(args: &[String]) -> bool {
    args.iter().any(|a| a == AUTOSTART_ARG)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parse_open_meeting() {
        assert_eq!(
            parse_args(&v(&["app.exe", "--open-meeting", "abc"])),
            LaunchAction::OpenMeeting("abc".into())
        );
    }

    #[test]
    fn parse_join() {
        assert_eq!(
            parse_args(&v(&["app.exe", "--join", "abc"])),
            LaunchAction::Join("abc".into())
        );
    }

    #[test]
    fn parse_unknown_is_none() {
        assert_eq!(
            parse_args(&v(&["app.exe", "--wat", "x"])),
            LaunchAction::None
        );
        assert_eq!(parse_args(&[]), LaunchAction::None);
    }

    #[test]
    fn parse_missing_value_is_none() {
        assert_eq!(parse_args(&v(&["app.exe", "--join"])), LaunchAction::None);
        assert_eq!(
            parse_args(&v(&["app.exe", "--open-meeting", ""])),
            LaunchAction::None
        );
    }

    #[test]
    fn autostart_flag_is_hidden_launch_and_not_an_action() {
        let a = v(&["app.exe", "--autostart"]);
        assert!(launched_hidden(&a));
        assert_eq!(parse_args(&a), LaunchAction::None);
        assert!(!launched_hidden(&v(&["app.exe"])));
    }
}
