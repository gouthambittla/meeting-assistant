use crate::error::{AppError, AppResult};
use serde::Serialize;
use specta::Type;
use url::Url;

/// How a meeting was opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum JoinedVia {
    TeamsApp,
    Browser,
}

const TEAMS_HOST: &str = "teams.microsoft.com";

/// `msteams:` deep link for an `https://teams.microsoft.com/...` URL; `None`
/// for anything else (other schemes, other hosts, unparsable input).
pub fn teams_app_url(join_url: &str) -> Option<String> {
    let url = Url::parse(join_url).ok()?;
    if url.scheme() != "https"
        || !url.host_str()?.eq_ignore_ascii_case(TEAMS_HOST)
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    // Every Teams join link lives under /l/. Anything else (notably `//host/..`,
    // which would become the authority of the msteams: URL) is not converted.
    if !url.path().starts_with("/l/") {
        return None;
    }
    let mut out = format!("msteams:{}", url.path());
    if let Some(q) = url.query() {
        out.push('?');
        out.push_str(q);
    }
    if let Some(f) = url.fragment() {
        out.push('#');
        out.push_str(f);
    }
    Some(out)
}

fn cannot_open() -> AppError {
    AppError::InvalidInput("This meeting link can't be opened".into())
}

/// Opens a meeting link: the Teams app when `msteams:` is registered and the
/// link is a Teams one, else the original URL in the browser. Only `https`
/// links are ever opened, since the URL comes from calendar data.
pub fn join(opener: &dyn UrlOpener, join_url: &str) -> AppResult<JoinedVia> {
    let url = Url::parse(join_url).map_err(|_| cannot_open())?;
    if url.scheme() != "https" {
        return Err(cannot_open());
    }
    // A failed `msteams:` open (e.g. a stale registration) falls through to the browser.
    if let Some(app_url) = teams_app_url(join_url)
        && opener.scheme_registered("msteams")
        && opener.open(&app_url).is_ok()
    {
        return Ok(JoinedVia::TeamsApp);
    }
    opener.open(url.as_str())?;
    Ok(JoinedVia::Browser)
}

/// Opens URLs in the user's default handler (system browser, Teams, ...).
pub trait UrlOpener: Send + Sync {
    fn open(&self, url: &str) -> AppResult<()>;
    fn scheme_registered(&self, scheme: &str) -> bool;
}

/// Real opener backed by the operating system (Windows registry for schemes).
pub struct SystemOpener;

/// Name used by the join design for the real opener.
pub type WindowsUrlOpener = SystemOpener;

impl UrlOpener for SystemOpener {
    fn open(&self, url: &str) -> AppResult<()> {
        // The URL is not echoed: sign-in URLs carry a PKCE challenge and state.
        opener::open(url).map_err(|_| AppError::Io("Could not open the link".into()))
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    const MEETUP: &str =
        "https://teams.microsoft.com/l/meetup-join/19%3ameeting_x%40thread.v2/0?context=%7b%7d";

    /// Records opened URLs; `app` says whether `msteams:` is registered and
    /// `fail_app` makes opening an `msteams:` URL fail (after recording it).
    struct Recorder {
        app: bool,
        fail_app: bool,
        opened: Mutex<Vec<String>>,
    }
    impl Recorder {
        fn new(app: bool) -> Self {
            Self {
                app,
                fail_app: false,
                opened: Mutex::default(),
            }
        }
        fn opened(&self) -> Vec<String> {
            self.opened.lock().unwrap().clone()
        }
    }
    impl UrlOpener for Recorder {
        fn open(&self, url: &str) -> AppResult<()> {
            self.opened.lock().unwrap().push(url.to_string());
            if self.fail_app && url.starts_with("msteams:") {
                return Err(AppError::Io("Could not open the link".into()));
            }
            Ok(())
        }
        fn scheme_registered(&self, scheme: &str) -> bool {
            self.app && scheme == "msteams"
        }
    }

    #[test]
    fn converts_meetup_join_url() {
        assert_eq!(
            teams_app_url(MEETUP).as_deref(),
            Some("msteams:/l/meetup-join/19%3ameeting_x%40thread.v2/0?context=%7b%7d")
        );
        assert_eq!(
            teams_app_url("https://teams.microsoft.com/l/x/0?a=b#frag").as_deref(),
            Some("msteams:/l/x/0?a=b#frag")
        );
    }

    #[test]
    fn host_case_insensitive() {
        assert_eq!(
            teams_app_url("HTTPS://Teams.Microsoft.COM/l/meetup-join/a/0").as_deref(),
            Some("msteams:/l/meetup-join/a/0")
        );
    }

    #[test]
    fn rejects_http_and_other_hosts() {
        for u in [
            "http://teams.microsoft.com/l/meetup-join/a/0",
            "https://evil.example.com/l/meetup-join/a/0",
            "https://teams.microsoft.com.evil.example/l/meetup-join/a/0",
            "https://user@evil.example.com/teams.microsoft.com/l/a",
            "msteams:/l/meetup-join/a/0",
            "not a url",
            "https://teams.microsoft.com//evil.example/x",
            "https://teams.microsoft.com/foo",
            "https://teams.microsoft.com/",
            "https://teams.microsoft.com@evil.example/",
            "https://teams.microsoft.com:pw@teams.microsoft.com/l/a",
            "https://teams.microsoft.com:8443/l/meetup-join/a/0",
            "https://teams.m\u{0131}crosoft.com/l/meetup-join/a/0",
            "https://t\u{0435}ams.microsoft.com/l/meetup-join/a/0",
        ] {
            assert_eq!(teams_app_url(u), None, "{u}");
        }
    }

    #[test]
    fn join_prefers_app_when_registered() {
        let o = Recorder::new(true);
        assert_eq!(join(&o, MEETUP).unwrap(), JoinedVia::TeamsApp);
        assert_eq!(
            o.opened(),
            ["msteams:/l/meetup-join/19%3ameeting_x%40thread.v2/0?context=%7b%7d"]
        );
    }

    #[test]
    fn join_falls_back_to_browser_when_app_open_fails() {
        let o = Recorder {
            fail_app: true,
            ..Recorder::new(true)
        };
        assert_eq!(join(&o, MEETUP).unwrap(), JoinedVia::Browser);
        let opened = o.opened();
        assert_eq!(opened.len(), 2);
        assert!(opened[0].starts_with("msteams:"));
        assert_eq!(opened[1], MEETUP);
    }

    #[test]
    fn join_falls_back_to_browser() {
        let o = Recorder::new(false);
        assert_eq!(join(&o, MEETUP).unwrap(), JoinedVia::Browser);
        assert_eq!(o.opened(), [MEETUP]);
    }

    #[test]
    fn join_non_teams_url_opens_as_is() {
        let o = Recorder::new(true);
        let u = "https://zoom.example.com/j/123?pwd=abc";
        assert_eq!(join(&o, u).unwrap(), JoinedVia::Browser);
        assert_eq!(o.opened(), [u]);
    }

    #[test]
    fn join_refuses_non_https_urls() {
        for u in [
            "file:///C:/Windows/System32/calc.exe",
            "http://zoom.example.com/j/1",
            "http://teams.microsoft.com/l/meetup-join/a/0",
            "javascript:alert(1)",
            "msteams:/l/meetup-join/a/0",
            "ms-settings:network",
            "",
        ] {
            let o = Recorder::new(true);
            assert_eq!(
                join(&o, u).unwrap_err(),
                AppError::InvalidInput("This meeting link can't be opened".into()),
                "{u}"
            );
            assert!(o.opened().is_empty(), "{u}");
        }
    }
}
