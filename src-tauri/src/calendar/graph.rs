use super::{CalendarSource, Meeting, ResponseStatus, SourceKind, TimeRange};
use crate::auth::MsAuth;
use crate::error::{AppError, AppResult};
use async_trait::async_trait;
use chrono::{DateTime, NaiveDateTime, SecondsFormat, TimeZone, Utc};
use serde_json::Value;
use std::sync::Arc;
use url::Url;

const SELECT: &str = "id,seriesMasterId,subject,start,end,isAllDay,isCancelled,isOnlineMeeting,\
onlineMeeting,organizer,attendees,location,responseStatus";
/// Safety cap on `@odata.nextLink` pages.
const MAX_PAGES: usize = 20;

/// Calendar read from Microsoft Graph with the signed-in user's token.
pub struct GraphCalendar {
    auth: Arc<MsAuth>,
    http: reqwest::Client,
    /// `https://graph.microsoft.com/v1.0` (injectable for tests).
    base: Url,
}

impl GraphCalendar {
    pub fn new(auth: Arc<MsAuth>, http: reqwest::Client, base: Url) -> Self {
        Self { auth, http, base }
    }

    fn url(&self, segments: &[&str]) -> AppResult<Url> {
        let mut u = self.base.clone();
        u.path_segments_mut()
            .map_err(|_| AppError::Calendar("invalid Graph URL".into()))?
            .pop_if_empty()
            .extend(segments);
        Ok(u)
    }

    async fn get(&self, url: Url) -> AppResult<Value> {
        let token = self.auth.access_token().await?;
        let resp = self
            .http
            .get(url)
            .bearer_auth(token)
            .header("Prefer", "outlook.timezone=\"UTC\"")
            .send()
            .await
            .map_err(|_| AppError::Calendar("Could not reach Microsoft Graph (offline?)".into()))?;
        let status = resp.status();
        if status.as_u16() == 401 {
            self.auth.invalidate_access_token();
            return Err(AppError::AuthRequired);
        }
        if !status.is_success() {
            return Err(AppError::Calendar(format!(
                "Microsoft Graph returned {status}"
            )));
        }
        resp.json()
            .await
            .map_err(|_| AppError::Calendar("Unreadable response from Microsoft Graph".into()))
    }
}

fn parse_graph_time(v: &Value) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(v.get("dateTime")?.as_str()?, "%Y-%m-%dT%H:%M:%S%.f").ok()
}

fn non_empty(v: Option<&Value>) -> Option<String> {
    v.and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string)
}

/// Maps one Graph event (requested in UTC) to a `Meeting`; `None` if unusable.
pub fn map_event(e: &Value) -> Option<Meeting> {
    let id = non_empty(e.get("id"))?;
    let start = parse_graph_time(e.get("start")?)?;
    let end = parse_graph_time(e.get("end")?)?;
    let is_all_day = e.get("isAllDay").and_then(Value::as_bool).unwrap_or(false);
    let join_url = non_empty(e.pointer("/onlineMeeting/joinUrl"));
    let to_utc = |n: NaiveDateTime| -> DateTime<Utc> { Utc.from_utc_datetime(&n) };
    let response = match e
        .pointer("/responseStatus/response")
        .and_then(Value::as_str)
    {
        Some("organizer") => ResponseStatus::Organizer,
        Some("accepted") => ResponseStatus::Accepted,
        Some("tentativelyAccepted") => ResponseStatus::TentativelyAccepted,
        Some("declined") => ResponseStatus::Declined,
        Some("notResponded") => ResponseStatus::NotResponded,
        _ => ResponseStatus::None,
    };
    Some(Meeting {
        id,
        series_master_id: non_empty(e.get("seriesMasterId")),
        title: non_empty(e.get("subject")).unwrap_or_else(|| "(No title)".into()),
        start: to_utc(start),
        end: to_utc(end),
        is_all_day,
        all_day_date: is_all_day.then(|| start.date()),
        organizer: non_empty(e.pointer("/organizer/emailAddress/name"))
            .or_else(|| non_empty(e.pointer("/organizer/emailAddress/address"))),
        attendees_count: e
            .get("attendees")
            .and_then(Value::as_array)
            .map_or(0, |a| a.len() as u32),
        is_online_meeting: e
            .get("isOnlineMeeting")
            .and_then(Value::as_bool)
            .unwrap_or(false)
            || join_url.is_some(),
        join_url,
        location: non_empty(e.pointer("/location/displayName")),
        response,
        is_cancelled: e
            .get("isCancelled")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}

#[async_trait]
impl CalendarSource for GraphCalendar {
    fn kind(&self) -> SourceKind {
        SourceKind::Microsoft
    }

    async fn list_events(&self, range: TimeRange) -> AppResult<Vec<Meeting>> {
        let mut first = self.url(&["me", "calendarView"])?;
        first
            .query_pairs_mut()
            .append_pair(
                "startDateTime",
                &range.start.to_rfc3339_opts(SecondsFormat::Secs, true),
            )
            .append_pair(
                "endDateTime",
                &range.end.to_rfc3339_opts(SecondsFormat::Secs, true),
            )
            .append_pair("$select", SELECT)
            .append_pair("$orderby", "start/dateTime")
            .append_pair("$top", "100");
        let mut next = Some(first);
        let mut out = Vec::new();
        for _ in 0..MAX_PAGES {
            let Some(url) = next.take() else {
                return Ok(out);
            };
            let page = self.get(url).await?;
            if let Some(items) = page.get("value").and_then(Value::as_array) {
                out.extend(items.iter().filter_map(map_event));
            }
            if let Some(link) = page.get("@odata.nextLink").and_then(Value::as_str) {
                let link = Url::parse(link)
                    .map_err(|_| AppError::Calendar("Invalid next page link".into()))?;
                // Never send the bearer token to another origin.
                if link.origin() != self.base.origin() {
                    return Err(AppError::Calendar(
                        "Microsoft Graph returned an unexpected next page link".into(),
                    ));
                }
                next = Some(link);
            }
        }
        if next.is_some() {
            return Err(AppError::Calendar(
                "Microsoft Graph returned too many pages of events".into(),
            ));
        }
        Ok(out)
    }

    async fn user_first_name(&self) -> AppResult<Option<String>> {
        let mut url = self.url(&["me"])?;
        url.query_pairs_mut().append_pair("$select", "givenName");
        let me = self.get(url).await?;
        Ok(non_empty(me.get("givenName")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::MsAuthConfig;

    use crate::clock::FixedClock;
    use crate::error::AppError;
    use crate::secrets::MemorySecretStore;
    use chrono::{NaiveDate, TimeZone, Utc};
    use wiremock::matchers::{header, method, path, query_param, query_param_is_missing};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const PAGE1: &str = include_str!("../../tests/fixtures/graph/calendarview_page1.json");
    const PAGE2: &str = include_str!("../../tests/fixtures/graph/calendarview_page2.json");
    const ME: &str = include_str!("../../tests/fixtures/graph/me.json");

    fn json(body: String) -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_raw(body, "application/json")
    }

    fn range() -> TimeRange {
        TimeRange {
            start: Utc.with_ymd_and_hms(2026, 12, 7, 0, 0, 0).unwrap(),
            end: Utc.with_ymd_and_hms(2026, 12, 15, 0, 0, 0).unwrap(),
        }
    }

    fn graph(server: &MockServer) -> GraphCalendar {
        let clock = Arc::new(FixedClock::new(
            Utc.with_ymd_and_hms(2026, 12, 7, 12, 0, 0).unwrap(),
        ));
        let auth = Arc::new(MsAuth::new(
            MsAuthConfig {
                client_id: "client-1".into(),
                tenant: "organizations".into(),
                authority_base: Url::parse("http://127.0.0.1:1").unwrap(),
            },
            Arc::new(MemorySecretStore::default()),
            reqwest::Client::new(),
            clock,
        ));
        auth.seed_access_token("fake-access-token-1");
        GraphCalendar::new(
            auth,
            reqwest::Client::new(),
            Url::parse(&format!("{}/v1.0", server.uri())).unwrap(),
        )
    }

    fn page1(server: &MockServer) -> String {
        PAGE1.replace(
            "__NEXT__",
            &format!("{}/v1.0/me/calendarView?page=2", server.uri()),
        )
    }

    async fn mount_pages(server: &MockServer) {
        Mock::given(method("GET"))
            .and(path("/v1.0/me/calendarView"))
            .and(query_param("page", "2"))
            .respond_with(json(PAGE2.to_string()))
            .mount(server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1.0/me/calendarView"))
            .and(query_param_is_missing("page"))
            .respond_with(json(page1(server)))
            .mount(server)
            .await;
    }

    fn event(i: usize) -> serde_json::Value {
        let v: serde_json::Value = serde_json::from_str(PAGE1).unwrap();
        v["value"][i].clone()
    }

    #[tokio::test]
    async fn follows_next_link() {
        let server = MockServer::start().await;
        mount_pages(&server).await;
        let events = graph(&server).list_events(range()).await.unwrap();
        let ids: Vec<_> = events.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["evt-1", "evt-2", "evt-3"]);
    }

    #[tokio::test]
    async fn does_not_follow_next_link_to_another_host() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v1.0/me/calendarView"))
            .respond_with(json(PAGE1.replace("__NEXT__", "http://example.com/steal")))
            .mount(&server)
            .await;
        assert!(matches!(
            graph(&server).list_events(range()).await,
            Err(AppError::Calendar(_))
        ));
    }

    #[tokio::test]
    async fn sends_utc_prefer_header_and_select() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v1.0/me/calendarView"))
            .and(header("Prefer", "outlook.timezone=\"UTC\""))
            .and(header("Authorization", "Bearer fake-access-token-1"))
            .and(query_param("startDateTime", "2026-12-07T00:00:00Z"))
            .and(query_param("endDateTime", "2026-12-15T00:00:00Z"))
            .and(wiremock::matchers::query_param_contains(
                "$select",
                "onlineMeeting",
            ))
            .respond_with(json(r#"{"value":[]}"#.into()))
            .expect(1)
            .mount(&server)
            .await;
        assert!(
            graph(&server)
                .list_events(range())
                .await
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn maps_teams_join_url() {
        let m = map_event(&event(0)).unwrap();
        assert_eq!(m.id, "evt-1");
        assert_eq!(m.series_master_id.as_deref(), Some("series-1"));
        assert_eq!(m.title, "Sprint Planning");
        assert_eq!(
            m.join_url.as_deref(),
            Some("https://teams.microsoft.com/l/meetup-join/19%3ameeting_example%40thread.v2/0")
        );
        assert!(m.is_online_meeting);
        assert_eq!(
            m.start,
            Utc.with_ymd_and_hms(2026, 12, 8, 15, 0, 0).unwrap()
        );
        assert_eq!(m.end, Utc.with_ymd_and_hms(2026, 12, 8, 16, 0, 0).unwrap());
        assert_eq!(m.organizer.as_deref(), Some("Alex Chen"));
        assert_eq!(m.attendees_count, 2);
        assert_eq!(m.response, ResponseStatus::Accepted);
        assert_eq!(m.location, None);
    }

    #[test]
    fn maps_declined_and_cancelled() {
        let m = map_event(&event(1)).unwrap();
        assert_eq!(m.response, ResponseStatus::Declined);
        assert!(m.is_cancelled);
        assert_eq!(m.location.as_deref(), Some("Room 4B"));
    }

    #[test]
    fn maps_all_day_event_to_floating_date() {
        let v: serde_json::Value = serde_json::from_str(PAGE2).unwrap();
        let m = map_event(&v["value"][0]).unwrap();
        assert!(m.is_all_day);
        assert_eq!(m.all_day_date, NaiveDate::from_ymd_opt(2026, 12, 8));
        assert_eq!(m.response, ResponseStatus::Organizer);
    }

    #[test]
    fn maps_event_without_online_meeting() {
        let m = map_event(&event(1)).unwrap();
        assert_eq!(m.join_url, None);
        assert!(!m.is_online_meeting);
    }

    #[test]
    fn event_without_id_is_skipped() {
        assert!(map_event(&serde_json::json!({"subject": "x"})).is_none());
    }

    #[tokio::test]
    async fn status_401_maps_to_auth_required() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(401).set_body_string("{\"error\":{}}"))
            .mount(&server)
            .await;
        let g = graph(&server);
        assert_eq!(g.list_events(range()).await, Err(AppError::AuthRequired));
        assert_eq!(g.user_first_name().await, Err(AppError::AuthRequired));
    }

    #[tokio::test]
    async fn server_error_maps_to_calendar_error() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(503))
            .mount(&server)
            .await;
        assert!(matches!(
            graph(&server).list_events(range()).await,
            Err(AppError::Calendar(_))
        ));
    }

    #[tokio::test]
    async fn user_first_name_from_me() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v1.0/me"))
            .respond_with(json(ME.to_string()))
            .mount(&server)
            .await;
        assert_eq!(
            graph(&server).user_first_name().await.unwrap().as_deref(),
            Some("Dana")
        );
    }

    #[tokio::test]
    async fn too_many_pages_is_an_error_not_partial_data() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v1.0/me/calendarView"))
            .respond_with(json(page1(&server)))
            .mount(&server)
            .await;
        assert!(matches!(
            graph(&server).list_events(range()).await,
            Err(AppError::Calendar(_))
        ));
    }
}
