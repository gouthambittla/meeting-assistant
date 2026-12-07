use super::{CalendarSource, SourceKind, TimeRange};
use crate::clock::Clock;
use crate::db::{CachedMeeting, Db, MeetingsRepo};
use crate::error::{AppError, AppResult};
use chrono::{DateTime, Duration, Local, TimeZone, Utc};
use serde::Serialize;
use specta::Type;
use std::sync::{Arc, Mutex, RwLock};
use tokio::sync::watch;

/// How often the calendar is refreshed.
pub const REFRESH_INTERVAL: Duration = Duration::minutes(5);
/// How often the refresh loop wakes to check whether a refresh is due.
pub const POLL_INTERVAL: std::time::Duration = std::time::Duration::from_secs(30);

/// Whether the refresh loop should refresh now. True when the last refresh is
/// at least one interval old, or when the wall clock jumped more than twice the
/// interval since the previous poll (the laptop slept and has just resumed).
pub fn refresh_due(
    last_poll: DateTime<Utc>,
    last_refresh: DateTime<Utc>,
    now: DateTime<Utc>,
    interval: Duration,
) -> bool {
    now - last_poll > interval * 2 || now - last_refresh >= interval
}

/// What the UI shows: the cached meetings plus the state of the last refresh.
#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MeetingsView {
    pub source: SourceKind,
    pub meetings: Vec<CachedMeeting>,
    pub fetched_at: Option<DateTime<Utc>>,
    pub user_first_name: Option<String>,
    pub refresh_error: Option<AppError>,
}

pub struct CalendarService {
    db: Arc<Db>,
    clock: Arc<dyn Clock>,
    source: RwLock<Arc<dyn CalendarSource>>,
    first_name: Mutex<Option<String>>,
    version: watch::Sender<u64>,
}

fn lock_err() -> AppError {
    AppError::Calendar("calendar state lock poisoned".into())
}

impl CalendarService {
    pub fn new(db: Arc<Db>, clock: Arc<dyn Clock>, source: Arc<dyn CalendarSource>) -> Self {
        Self {
            db,
            clock,
            source: RwLock::new(source),
            first_name: Mutex::new(None),
            version: watch::channel(0).0,
        }
    }

    /// Switches the calendar source; the cache is cleared when the kind differs.
    pub fn set_source(&self, s: Arc<dyn CalendarSource>) -> AppResult<()> {
        let mut cur = self.source.write().map_err(|_| lock_err())?;
        if cur.kind() != s.kind() {
            MeetingsRepo(&self.db).clear()?;
            *self.first_name.lock().map_err(|_| lock_err())? = None;
        }
        *cur = s;
        Ok(())
    }

    fn source(&self) -> AppResult<Arc<dyn CalendarSource>> {
        Ok(self.source.read().map_err(|_| lock_err())?.clone())
    }

    /// Local midnight today up to local midnight eight days later.
    pub fn window(&self) -> TimeRange {
        let today = self.clock.now().with_timezone(&Local).date_naive();
        let midnight = |d: chrono::NaiveDate| {
            let naive = d.and_hms_opt(0, 0, 0).expect("midnight is valid");
            Local
                .from_local_datetime(&naive)
                .earliest()
                .map(|t| t.with_timezone(&Utc))
                .unwrap_or_else(|| Utc.from_utc_datetime(&naive))
        };
        TimeRange {
            start: midnight(today),
            end: midnight(today + chrono::Days::new(8)),
        }
    }

    /// The cached view, without contacting the calendar.
    pub fn view(&self) -> AppResult<MeetingsView> {
        let repo = MeetingsRepo(&self.db);
        let kind = self.source()?.kind();
        Ok(MeetingsView {
            source: kind,
            meetings: repo.list(kind, self.window())?,
            fetched_at: repo.last_fetched(kind)?,
            user_first_name: self.first_name.lock().map_err(|_| lock_err())?.clone(),
            refresh_error: None,
        })
    }

    /// Fetches the window from the source and updates the cache. Never fails:
    /// on error the cached view is returned with `refresh_error` set.
    pub async fn refresh(&self) -> MeetingsView {
        match self.try_refresh().await {
            Ok(()) => self.view().unwrap_or_else(|e| self.failed_view(e)),
            Err(e) => self.failed_view(e),
        }
    }

    fn failed_view(&self, e: AppError) -> MeetingsView {
        let kind = self
            .source()
            .map(|s| s.kind())
            .unwrap_or(SourceKind::Sample);
        let mut v = self.view().unwrap_or_else(|_| MeetingsView {
            source: kind,
            meetings: Vec::new(),
            fetched_at: None,
            user_first_name: None,
            refresh_error: None,
        });
        v.refresh_error = Some(e);
        v
    }

    async fn try_refresh(&self) -> AppResult<()> {
        let source = self.source()?;
        let kind = source.kind();
        let range = self.window();
        let meetings = source.list_events(range).await?;
        // A first-name failure must not fail the refresh.
        let name = source.user_first_name().await.ok().flatten();
        // Hold the source lock across the check and the write so a concurrent
        // `set_source` cannot clear the cache in between and have stale rows land.
        {
            let current = self.source.read().map_err(|_| lock_err())?;
            if current.kind() != kind {
                return Ok(());
            }
            MeetingsRepo(&self.db).replace_range(kind, range, &meetings, self.clock.now())?;
        }
        if let Some(name) = name {
            *self.first_name.lock().map_err(|_| lock_err())? = Some(name);
        }
        self.version.send_modify(|v| *v += 1);
        Ok(())
    }

    /// Receiver whose value is bumped after every successful refresh.
    pub fn subscribe(&self) -> watch::Receiver<u64> {
        self.version.subscribe()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calendar::Meeting;
    use crate::calendar::fake::FakeCalendar;
    use crate::clock::FixedClock;
    use async_trait::async_trait;

    struct FailingCalendar(AppError);

    #[async_trait]
    impl CalendarSource for FailingCalendar {
        fn kind(&self) -> SourceKind {
            SourceKind::Sample
        }
        async fn list_events(&self, _: TimeRange) -> AppResult<Vec<Meeting>> {
            Err(self.0.clone())
        }
        async fn user_first_name(&self) -> AppResult<Option<String>> {
            Err(self.0.clone())
        }
    }

    struct MicrosoftStub;

    #[async_trait]
    impl CalendarSource for MicrosoftStub {
        fn kind(&self) -> SourceKind {
            SourceKind::Microsoft
        }
        async fn list_events(&self, _: TimeRange) -> AppResult<Vec<Meeting>> {
            Ok(vec![])
        }
        async fn user_first_name(&self) -> AppResult<Option<String>> {
            Ok(Some("Dana".into()))
        }
    }

    fn clock() -> Arc<FixedClock> {
        // Local noon, so every sample meeting falls inside the local-day window.
        let noon = Local.with_ymd_and_hms(2026, 12, 7, 12, 0, 0).unwrap();
        Arc::new(FixedClock::new(noon.with_timezone(&Utc)))
    }

    fn service() -> CalendarService {
        let c = clock();
        CalendarService::new(
            Arc::new(Db::open_in_memory().unwrap()),
            c.clone(),
            Arc::new(FakeCalendar::new(c)),
        )
    }

    #[tokio::test]
    async fn refresh_fills_cache_from_source() {
        let s = service();
        assert!(s.view().unwrap().meetings.is_empty());
        let v = s.refresh().await;
        assert!(v.refresh_error.is_none());
        assert_eq!(v.meetings.len(), 9);
        assert_eq!(v.source, SourceKind::Sample);
        assert!(v.fetched_at.is_some());
        assert_eq!(s.view().unwrap().meetings.len(), 9);
    }

    #[tokio::test]
    async fn refresh_failure_keeps_cache() {
        let s = service();
        s.refresh().await;
        let mut rx = s.subscribe();
        rx.borrow_and_update();
        for err in [AppError::Calendar("offline".into()), AppError::AuthRequired] {
            s.set_source(Arc::new(FailingCalendar(err.clone())))
                .unwrap();
            let v = s.refresh().await;
            assert_eq!(v.meetings.len(), 9);
            assert_eq!(v.refresh_error, Some(err));
        }
        assert!(!rx.has_changed().unwrap());
    }

    #[tokio::test]
    async fn switching_source_kind_clears_cache() {
        let s = service();
        s.refresh().await;
        s.set_source(Arc::new(MicrosoftStub)).unwrap();
        let v = s.view().unwrap();
        assert!(v.meetings.is_empty());
        assert_eq!(v.source, SourceKind::Microsoft);
        let v = s.refresh().await;
        assert_eq!(v.user_first_name.as_deref(), Some("Dana"));
    }

    struct EmptySample;

    #[async_trait]
    impl CalendarSource for EmptySample {
        fn kind(&self) -> SourceKind {
            SourceKind::Sample
        }
        async fn list_events(&self, _: TimeRange) -> AppResult<Vec<Meeting>> {
            Ok(vec![])
        }
        async fn user_first_name(&self) -> AppResult<Option<String>> {
            Ok(None)
        }
    }

    #[tokio::test]
    async fn empty_refresh_records_fetch_time() {
        let s = service();
        s.refresh().await;
        s.set_source(Arc::new(EmptySample)).unwrap();
        let v = s.refresh().await;
        assert!(v.meetings.is_empty());
        assert_eq!(v.fetched_at, Some(clock().now()));
    }

    #[tokio::test]
    async fn view_lists_only_current_source_rows() {
        let c = clock();
        let db = Arc::new(Db::open_in_memory().unwrap());
        let s = CalendarService::new(
            db.clone(),
            c.clone(),
            Arc::new(FakeCalendar::new(c.clone())),
        );
        s.refresh().await;
        let w = s.window();
        let mut other = FakeCalendar::new(c.clone()).list_events(w).await.unwrap();
        other.truncate(1);
        other[0].id = "ms-1".into();
        MeetingsRepo(&db)
            .replace_range(SourceKind::Microsoft, w, &other, c.now())
            .unwrap();
        let v = s.view().unwrap();
        assert_eq!(v.meetings.len(), 9);
        // The other source's row is untouched by a sample refresh.
        s.refresh().await;
        assert!(MeetingsRepo(&db).get("ms-1").unwrap().is_some());
    }

    #[tokio::test]
    async fn failed_view_reports_current_source_kind() {
        let s = service();
        s.set_source(Arc::new(MicrosoftStub)).unwrap();
        struct FailMs;
        #[async_trait]
        impl CalendarSource for FailMs {
            fn kind(&self) -> SourceKind {
                SourceKind::Microsoft
            }
            async fn list_events(&self, _: TimeRange) -> AppResult<Vec<Meeting>> {
                Err(AppError::AuthRequired)
            }
            async fn user_first_name(&self) -> AppResult<Option<String>> {
                Ok(None)
            }
        }
        s.set_source(Arc::new(FailMs)).unwrap();
        let v = s.refresh().await;
        assert_eq!(v.source, SourceKind::Microsoft);
        assert!(v.refresh_error.is_some());
    }

    #[tokio::test]
    async fn same_kind_switch_keeps_cache() {
        let s = service();
        s.refresh().await;
        s.set_source(Arc::new(FakeCalendar::new(clock()))).unwrap();
        assert_eq!(s.view().unwrap().meetings.len(), 9);
    }

    #[tokio::test]
    async fn sample_refresh_keeps_start_and_reminded_at_as_time_passes() {
        let c = clock();
        let db = Arc::new(Db::open_in_memory().unwrap());
        let s = CalendarService::new(
            db.clone(),
            c.clone(),
            Arc::new(FakeCalendar::new(c.clone())),
        );
        s.refresh().await;
        let start = MeetingsRepo(&db)
            .get("sample-planning")
            .unwrap()
            .unwrap()
            .meeting
            .start;
        MeetingsRepo(&db)
            .mark_reminded("sample-planning", c.now())
            .unwrap();
        c.advance(REFRESH_INTERVAL);
        s.refresh().await;
        let after = MeetingsRepo(&db).get("sample-planning").unwrap().unwrap();
        assert_eq!(after.meeting.start, start);
        assert!(after.reminded_at.is_some());
    }

    #[tokio::test]
    async fn subscribe_bumps_after_refresh() {
        let s = service();
        let mut rx = s.subscribe();
        let before = *rx.borrow_and_update();
        s.refresh().await;
        assert!(rx.has_changed().unwrap());
        assert_eq!(*rx.borrow_and_update(), before + 1);
    }

    #[test]
    fn window_is_local_midnight_plus_eight_days() {
        let w = service().window();
        let start = w.start.with_timezone(&Local);
        assert_eq!(
            start.format("%Y-%m-%d %H:%M").to_string(),
            "2026-12-07 00:00"
        );
        let end = w.end.with_timezone(&Local);
        assert_eq!(end.format("%Y-%m-%d %H:%M").to_string(), "2026-12-15 00:00");
    }

    #[test]
    fn refresh_due_rules() {
        let t = Utc.with_ymd_and_hms(2026, 12, 7, 9, 0, 0).unwrap();
        let i = REFRESH_INTERVAL;
        let secs = |n| Duration::seconds(n);
        // Fresh refresh, normal poll: not due.
        assert!(!refresh_due(t, t, t + secs(30), i));
        // Interval elapsed: due.
        assert!(refresh_due(t + secs(270), t, t + secs(300), i));
        // Slept: gap over 10 minutes, even though last refresh was recent.
        assert!(refresh_due(t, t, t + Duration::minutes(11), i));
        // Exactly 10 minutes of gap is not a sleep, but the interval has passed.
        assert!(refresh_due(t, t, t + Duration::minutes(10), i));
        // Recent refresh and small gap: not due.
        assert!(!refresh_due(t + secs(100), t + secs(90), t + secs(130), i));
        // Sleep boundary with a recent refresh: a gap of exactly 10 minutes is
        // not a resume, one second more is.
        let m = Duration::minutes;
        assert!(!refresh_due(t, t + m(9), t + m(10), i));
        assert!(refresh_due(t, t + m(9), t + m(10) + secs(1), i));
    }
}
