use crate::error::{AppError, AppResult};

/// Opens URLs in the user's default handler (system browser, Teams, ...).
pub trait UrlOpener: Send + Sync {
    fn open(&self, url: &str) -> AppResult<()>;
    fn scheme_registered(&self, scheme: &str) -> bool;
}

/// Real opener backed by the operating system.
pub struct SystemOpener;

impl UrlOpener for SystemOpener {
    fn open(&self, url: &str) -> AppResult<()> {
        // The URL is not echoed: sign-in URLs carry a PKCE challenge and state.
        opener::open(url).map_err(|_| AppError::Io("Could not open the system browser".into()))
    }

    #[cfg(windows)]
    fn scheme_registered(&self, scheme: &str) -> bool {
        use std::os::windows::process::CommandExt;
        if !scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
        {
            return false;
        }
        std::process::Command::new("reg")
            .args(["query", &format!("HKCR\\{scheme}"), "/ve"])
            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }

    #[cfg(not(windows))]
    fn scheme_registered(&self, _scheme: &str) -> bool {
        false
    }
}
