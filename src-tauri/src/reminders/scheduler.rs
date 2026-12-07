//! Reminder scheduler: one task that shows a toast when a meeting is due and
//! sleeps until the next reminder (capped at 60 seconds for sleep/resume drift).
//!
//! `reminded_at` is written BEFORE the toast is shown. A failed `show` then
//! loses that one toast but can never repeat every tick; a missed toast beats
//! a spam loop. If the mark itself fails, no toast is shown for the same reason.

use super::rules::{self, reminder_body};
use crate::calendar::CalendarService;
use crate::db::MeetingsRepo;
use crate::notify::{Notifier, ReminderToast};
use crate::state::AppState;
use chrono::Local;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Notify, watch};

/// Longest sleep between checks; also the idle wait while locked.
pub const MAX_WAIT: Duration = Duration::from_secs(60);
const MIN_WAIT: Duration = Duration::from_secs(1);
/// Used when settings cannot be read (the documented default).
const DEFAULT_MINUTES: u8 = 10;

/// Wakes the scheduler early, e.g. after a settings change.
#[derive(Clone)]
pub struct SchedulerHandle {
    wake: Arc<Notify>,
}

impl SchedulerHandle {
    pub fn rearm(&self) {
        self.wake.notify_one();
    }
}

pub struct Scheduler;

impl Scheduler {
    /// Starts the loop on the current tokio runtime.
    pub fn spawn(state: Arc<AppState>, notifier: Arc<dyn Notifier>) -> SchedulerHandle {
        let wake = Arc::new(Notify::new());
        tokio::spawn(run(state, notifier, wake.clone()));
        SchedulerHandle { wake }
    }
}

/// The toast for `m`, with the body computed at `now`.
pub fn toast_for(
    m: &crate::calendar::Meeting,
    now: chrono::DateTime<chrono::Utc>,
) -> ReminderToast {
    ReminderToast {
        meeting_id: m.id.clone(),
        title: m.title.clone(),
        body: reminder_body(m, now, &Local),
        can_join: m.join_url.is_some(),
    }
}

/// One pass: shows what is due, then returns how long to sleep.
fn tick(state: &AppState, cal: &CalendarService, notifier: &dyn Notifier) -> Duration {
    let now = state.clock.now();
    let minutes = state
        .settings()
        .map(|s| s.reminder_minutes)
        .unwrap_or(DEFAULT_MINUTES);
    let Ok(view) = cal.view() else {
        return MAX_WAIT;
    };
    if let Ok(db) = state.db() {
        for id in rules::due(&view.meetings, now, minutes) {
            let Some(c) = view.meetings.iter().find(|c| c.meeting.id == id) else {
                continue;
            };
            if MeetingsRepo(&db).mark_reminded(&id, now).is_err() {
                continue;
            }
            if let Err(e) = notifier.show(&toast_for(&c.meeting, now)) {
                eprintln!("reminder toast failed: {e}");
            }
        }
    }
    // Recompute from the stored state so just-reminded meetings drop out.
    let Ok(view) = cal.view() else {
        return MAX_WAIT;
    };
    match rules::next_wake(&view.meetings, now, minutes) {
        Some(t) => (t - now)
            .to_std()
            .unwrap_or(MIN_WAIT)
            .clamp(MIN_WAIT, MAX_WAIT),
        None => MAX_WAIT,
    }
}

async fn run(state: Arc<AppState>, notifier: Arc<dyn Notifier>, wake: Arc<Notify>) {
    let mut current: Option<Arc<CalendarService>> = None;
    let mut rx: Option<watch::Receiver<u64>> = None;
    loop {
        let wait = match state.calendar() {
            // Locked: no calendar, no toasts. Idle and look again.
            Err(_) => {
                current = None;
                rx = None;
                MAX_WAIT
            }
            Ok(cal) => {
                // `reset` swaps in a new service with a new watch channel.
                if current.as_ref().is_none_or(|c| !Arc::ptr_eq(c, &cal)) {
                    rx = Some(cal.subscribe());
                    current = Some(cal.clone());
                }
                tick(&state, &cal, notifier.as_ref())
            }
        };
        let changed = async {
            match rx.as_mut() {
                Some(r) => {
                    if r.changed().await.is_err() {
                        std::future::pending::<()>().await;
                    }
                }
                None => std::future::pending::<()>().await,
            }
        };
        tokio::select! {
            _ = tokio::time::sleep(wait) => {}
            _ = wake.notified() => {}
            _ = changed => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::FixedClock;
    use crate::db::Settings;
    use crate::error::{AppError, AppResult};
    use crate::secrets::{MemorySecretStore, SecretKey, SecretStore};
    use chrono::{TimeZone, Utc};
    use std::sync::Mutex;

    #[derive(Default)]
    struct RecordingNotifier {
        shown: Mutex<Vec<ReminderToast>>,
        fail: bool,
    }

    impl Notifier for RecordingNotifier {
        fn show(&self, t: &ReminderToast) -> AppResult<()> {
            self.shown.lock().unwrap().push(t.clone());
            if self.fail {
                Err(AppError::Io("boom".into()))
            } else {
                Ok(())
            }
        }
    }

    impl RecordingNotifier {
        fn count(&self) -> usize {
            self.shown.lock().unwrap().len()
        }
    }

    fn noon_clock() -> Arc<FixedClock> {
        let noon = Local.with_ymd_and_hms(2026, 12, 7, 12, 0, 0).unwrap();
        Arc::new(FixedClock::new(noon.with_timezone(&Utc)))
    }

    async fn settle() {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    #[tokio::test(start_paused = true)]
    async fn due_meeting_toasts_once_and_is_marked() {
        let clock = noon_clock();
        let state = Arc::new(
            AppState::in_memory(Arc::new(MemorySecretStore::default()), clock.clone()).unwrap(),
        );
        // sample-planning starts in 10 minutes and has a join URL.
        state.calendar().unwrap().refresh().await;
        let notifier = Arc::new(RecordingNotifier::default());
        let handle = Scheduler::spawn(state.clone(), notifier.clone());
        settle().await;

        let shown = notifier.shown.lock().unwrap().clone();
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].meeting_id, "sample-planning");
        assert_eq!(shown[0].title, "Sprint Planning");
        assert!(shown[0].can_join);
        assert!(shown[0].body.starts_with("In 10 min · "));
        let db = state.db().unwrap();
        assert!(
            MeetingsRepo(&db)
                .get("sample-planning")
                .unwrap()
                .unwrap()
                .reminded_at
                .is_some()
        );

        // A rearm and later ticks do not repeat it.
        handle.rearm();
        settle().await;
        tokio::time::sleep(Duration::from_secs(130)).await;
        assert_eq!(notifier.count(), 1);
    }

    /// The app's refresh loop refreshes every five minutes while time passes.
    /// A sample meeting must count down, fire once when it enters the lead
    /// window, and never fire again on later refreshes.
    #[tokio::test(start_paused = true)]
    async fn sample_meeting_fires_once_as_the_clock_advances_across_refreshes() {
        let clock = noon_clock();
        let state = Arc::new(
            AppState::in_memory(Arc::new(MemorySecretStore::default()), clock.clone()).unwrap(),
        );
        state
            .save_settings(Settings {
                reminder_minutes: 5,
                ..Settings::default()
            })
            .unwrap();
        let cal = state.calendar().unwrap();
        cal.refresh().await;
        let notifier = Arc::new(RecordingNotifier::default());
        Scheduler::spawn(state.clone(), notifier.clone());
        settle().await;
        assert_eq!(notifier.count(), 0, "planning is 10 min away, lead is 5");

        // 12:05: planning (12:10) enters the 5-minute window.
        clock.advance(chrono::Duration::minutes(5));
        cal.refresh().await;
        tokio::time::sleep(MAX_WAIT + Duration::from_secs(1)).await;
        assert_eq!(notifier.count(), 1);
        assert_eq!(
            notifier.shown.lock().unwrap()[0].meeting_id,
            "sample-planning"
        );
        assert!(
            notifier.shown.lock().unwrap()[0]
                .body
                .starts_with("In 5 min · ")
        );

        // Later refreshes do not move the meeting or clear `reminded_at`.
        for _ in 0..3 {
            clock.advance(chrono::Duration::minutes(5));
            cal.refresh().await;
            tokio::time::sleep(MAX_WAIT + Duration::from_secs(1)).await;
        }
        assert_eq!(notifier.count(), 1);
    }

    /// Regression: with the default lead, a sample-mode refresh five minutes
    /// later must not re-arm and repeat the "In 10 min" reminder.
    #[tokio::test(start_paused = true)]
    async fn sample_refresh_after_reminder_does_not_repeat_it() {
        let clock = noon_clock();
        let state = Arc::new(
            AppState::in_memory(Arc::new(MemorySecretStore::default()), clock.clone()).unwrap(),
        );
        let cal = state.calendar().unwrap();
        cal.refresh().await;
        let notifier = Arc::new(RecordingNotifier::default());
        Scheduler::spawn(state.clone(), notifier.clone());
        settle().await;
        assert_eq!(notifier.count(), 1);

        clock.advance(chrono::Duration::minutes(5));
        cal.refresh().await;
        tokio::time::sleep(MAX_WAIT + Duration::from_secs(1)).await;
        assert_eq!(notifier.count(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn failed_show_does_not_repeat() {
        let clock = noon_clock();
        let state = Arc::new(
            AppState::in_memory(Arc::new(MemorySecretStore::default()), clock.clone()).unwrap(),
        );
        state.calendar().unwrap().refresh().await;
        let notifier = Arc::new(RecordingNotifier {
            fail: true,
            ..Default::default()
        });
        Scheduler::spawn(state, notifier.clone());
        tokio::time::sleep(Duration::from_secs(200)).await;
        assert_eq!(notifier.count(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn settings_rearm_picks_up_new_lead_time() {
        let clock = noon_clock();
        let state = Arc::new(
            AppState::in_memory(Arc::new(MemorySecretStore::default()), clock.clone()).unwrap(),
        );
        state
            .save_settings(Settings {
                reminder_minutes: 5,
                ..Settings::default()
            })
            .unwrap();
        state.calendar().unwrap().refresh().await;
        let notifier = Arc::new(RecordingNotifier::default());
        let handle = Scheduler::spawn(state.clone(), notifier.clone());
        settle().await;
        assert_eq!(notifier.count(), 0, "planning is 10 min away, lead is 5");

        state
            .save_settings(Settings {
                reminder_minutes: 15,
                ..Settings::default()
            })
            .unwrap();
        handle.rearm();
        settle().await;
        assert_eq!(notifier.count(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn idles_while_locked_and_resubscribes_after_reset() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.db");
        let secrets: Arc<dyn SecretStore> = Arc::new(MemorySecretStore::default());
        drop(crate::db::Db::open(&path, secrets.as_ref()).unwrap());
        secrets.delete(SecretKey::DbKey).unwrap();
        let clock = noon_clock();
        let state = Arc::new(AppState::open(path, secrets, clock).unwrap());
        assert!(state.is_locked());

        let notifier = Arc::new(RecordingNotifier::default());
        Scheduler::spawn(state.clone(), notifier.clone());
        tokio::time::sleep(Duration::from_secs(130)).await;
        assert_eq!(notifier.count(), 0);

        // Reset swaps in a new CalendarService and watch channel.
        state.reset().unwrap();
        tokio::time::sleep(MAX_WAIT + Duration::from_secs(1)).await;
        // The scheduler has re-subscribed; a refresh of the NEW service now
        // wakes it and the due meeting is reminded.
        state.calendar().unwrap().refresh().await;
        settle().await;
        assert_eq!(notifier.count(), 1);
        assert_eq!(
            notifier.shown.lock().unwrap()[0].meeting_id,
            "sample-planning"
        );
    }
}
