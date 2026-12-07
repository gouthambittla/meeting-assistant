use super::CalendarSource;
use super::model::{Meeting, ResponseStatus, SourceKind, TimeRange};
use crate::clock::Clock;
use crate::error::AppResult;
use async_trait::async_trait;
use chrono::{DateTime, Duration, Local, TimeZone, Timelike, Utc};
use std::sync::Arc;

/// Sample calendar used when no Microsoft account is connected.
pub struct FakeCalendar {
    clock: Arc<dyn Clock>,
}

impl FakeCalendar {
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Self { clock }
    }

    fn build(&self) -> Vec<Meeting> {
        let now = self
            .clock
            .now()
            .with_second(0)
            .and_then(|t| t.with_nanosecond(0))
            .expect("valid truncation");
        let m = |id: &str,
                 title: &str,
                 start: DateTime<Utc>,
                 mins: i64,
                 organizer: &str,
                 attendees: u32| Meeting {
            id: format!("sample-{id}"),
            series_master_id: None,
            title: title.into(),
            start,
            end: start + Duration::minutes(mins),
            is_all_day: false,
            all_day_date: None,
            organizer: Some(organizer.into()),
            attendees_count: attendees,
            join_url: Some(format!(
                "https://teams.microsoft.com/l/meetup-join/19%3ameeting_sample-{id}%40thread.v2/0"
            )),
            location: None,
            response: ResponseStatus::Accepted,
            is_cancelled: false,
            is_online_meeting: true,
        };

        let mut planning = m(
            "planning",
            "Sprint Planning",
            now + Duration::minutes(10),
            60,
            "Alex Chen",
            9,
        );
        planning.series_master_id = Some("sample-series-planning".into());
        let mut vendor = m(
            "vendor",
            "Vendor demo",
            now + Duration::hours(4),
            45,
            "Jordan Lee",
            5,
        );
        vendor.response = ResponseStatus::Declined;
        let mut one = m(
            "1on1",
            "1:1 with Priya",
            now + Duration::hours(5),
            30,
            "Priya Sharma",
            2,
        );
        one.join_url = None;
        one.is_online_meeting = false;
        one.location = Some("Room 4B".into());
        one.response = ResponseStatus::Organizer;
        let mut arch = m(
            "arch",
            "Architecture review",
            now + Duration::days(2),
            60,
            "Sam Rivera",
            7,
        );
        arch.is_cancelled = true;

        let today = now.with_timezone(&Local).date_naive();
        let midnight = Local
            .from_local_datetime(&today.and_hms_opt(0, 0, 0).unwrap())
            .earliest()
            .map(|t| t.with_timezone(&Utc))
            .unwrap_or_else(|| Utc.from_utc_datetime(&today.and_hms_opt(0, 0, 0).unwrap()));
        let mut freeze = m(
            "freeze",
            "Release freeze",
            midnight,
            24 * 60,
            "Alex Chen",
            1,
        );
        freeze.is_all_day = true;
        freeze.all_day_date = Some(today);
        freeze.join_url = None;
        freeze.is_online_meeting = false;

        vec![
            m(
                "standup",
                "Daily Standup",
                now - Duration::hours(2),
                15,
                "Priya Sharma",
                6,
            ),
            planning,
            m(
                "auth",
                "Auth migration sync",
                now + Duration::hours(3),
                30,
                "Sam Rivera",
                4,
            ),
            vendor,
            one,
            freeze,
            m(
                "retro",
                "Sprint Retro",
                now + Duration::days(1),
                60,
                "Alex Chen",
                8,
            ),
            arch,
            m(
                "demo",
                "Demo day",
                now + Duration::days(3),
                90,
                "Jordan Lee",
                20,
            ),
        ]
    }
}

#[async_trait]
impl CalendarSource for FakeCalendar {
    fn kind(&self) -> SourceKind {
        SourceKind::Sample
    }

    async fn list_events(&self, range: TimeRange) -> AppResult<Vec<Meeting>> {
        Ok(self
            .build()
            .into_iter()
            .filter(|m| m.start < range.end && m.end > range.start)
            .collect())
    }

    async fn user_first_name(&self) -> AppResult<Option<String>> {
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calendar::CalendarSource;
    use crate::calendar::model::*;
    use crate::clock::FixedClock;
    use chrono::{Duration, Local, TimeZone, Utc};
    use std::sync::Arc;

    fn now() -> chrono::DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 7, 5, 30, 0).unwrap()
    }
    fn cal() -> FakeCalendar {
        FakeCalendar::new(Arc::new(FixedClock::new(now())))
    }
    async fn all(c: &FakeCalendar) -> Vec<Meeting> {
        let r = TimeRange {
            start: now() - Duration::days(1),
            end: now() + Duration::days(8),
        };
        c.list_events(r).await.unwrap()
    }
    async fn get(id: &str) -> Meeting {
        all(&cal()).await.into_iter().find(|m| m.id == id).unwrap()
    }

    #[tokio::test]
    async fn returns_nine_sample_meetings_in_range() {
        assert_eq!(all(&cal()).await.len(), 9);
    }

    #[tokio::test]
    async fn filters_by_range() {
        let r = TimeRange {
            start: now(),
            end: now() + Duration::hours(1),
        };
        let mut ids: Vec<String> = cal()
            .list_events(r)
            .await
            .unwrap()
            .into_iter()
            .map(|m| m.id)
            .collect();
        ids.sort();
        // Overlap semantics: the all-day freeze event spans today, so it is included.
        assert_eq!(ids, vec!["sample-freeze", "sample-planning"]);
    }

    #[tokio::test]
    async fn planning_starts_in_ten_minutes() {
        let m = get("sample-planning").await;
        assert_eq!(m.start, now() + Duration::minutes(10));
        assert!(
            m.join_url
                .unwrap()
                .starts_with("https://teams.microsoft.com/l/meetup-join/")
        );
    }

    #[tokio::test]
    async fn one_on_one_has_no_join_url() {
        let m = get("sample-1on1").await;
        assert!(m.join_url.is_none());
        assert_eq!(m.location.as_deref(), Some("Room 4B"));
    }

    #[tokio::test]
    async fn vendor_is_declined() {
        assert_eq!(
            get("sample-vendor").await.response,
            ResponseStatus::Declined
        );
    }

    #[tokio::test]
    async fn arch_is_cancelled() {
        assert!(get("sample-arch").await.is_cancelled);
    }

    #[tokio::test]
    async fn freeze_is_all_day_with_date() {
        let m = get("sample-freeze").await;
        assert!(m.is_all_day);
        assert_eq!(
            m.all_day_date,
            Some(now().with_timezone(&Local).date_naive())
        );
    }

    #[test]
    fn kind_is_sample() {
        assert_eq!(cal().kind(), SourceKind::Sample);
    }
}
