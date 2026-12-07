//! Pure reminder rules: who is eligible, what is due, when to wake next.

use crate::calendar::{Meeting, ResponseStatus};
use crate::db::CachedMeeting;
use chrono::{DateTime, Duration, TimeZone, Utc};

/// Whether a meeting may be reminded about at all: not all-day, not cancelled,
/// not declined, and not reminded before.
pub fn is_eligible(m: &CachedMeeting) -> bool {
    let x = &m.meeting;
    !x.is_all_day
        && !x.is_cancelled
        && x.response != ResponseStatus::Declined
        && m.reminded_at.is_none()
}

/// Ids of eligible meetings with `start - minutes <= now < start`. A reminder
/// whose time passed while the meeting has not started is still due (late
/// start, resume from sleep); one whose meeting started never is. `0` minutes
/// means no reminder, since the window is empty.
pub fn due(meetings: &[CachedMeeting], now: DateTime<Utc>, minutes: u8) -> Vec<String> {
    let lead = Duration::minutes(i64::from(minutes));
    meetings
        .iter()
        .filter(|m| is_eligible(m))
        .filter(|m| m.meeting.start - lead <= now && now < m.meeting.start)
        .map(|m| m.meeting.id.clone())
        .collect()
}

/// Earliest `start - minutes` strictly after `now` among eligible meetings.
pub fn next_wake(
    meetings: &[CachedMeeting],
    now: DateTime<Utc>,
    minutes: u8,
) -> Option<DateTime<Utc>> {
    let lead = Duration::minutes(i64::from(minutes));
    meetings
        .iter()
        .filter(|m| is_eligible(m))
        .map(|m| m.meeting.start - lead)
        .filter(|t| *t > now)
        .min()
}

/// The next meeting that starts after `now` and could be reminded about,
/// ignoring whether it was already reminded.
pub fn next_upcoming(meetings: &[CachedMeeting], now: DateTime<Utc>) -> Option<&Meeting> {
    meetings
        .iter()
        .map(|m| &m.meeting)
        .filter(|m| {
            !m.is_all_day
                && !m.is_cancelled
                && m.response != ResponseStatus::Declined
                && m.start > now
        })
        .min_by_key(|m| m.start)
}

/// `"In 10 min · 11:00–12:00"`, or `"Starting now · ..."` under a minute.
/// Times are 24-hour in `tz`.
pub fn reminder_body<Tz: TimeZone>(m: &Meeting, now: DateTime<Utc>, tz: &Tz) -> String
where
    Tz::Offset: std::fmt::Display,
{
    let secs = (m.start - now).num_seconds();
    let range = format!(
        "{}–{}",
        m.start.with_timezone(tz).format("%H:%M"),
        m.end.with_timezone(tz).format("%H:%M")
    );
    if secs < 60 {
        format!("Starting now · {range}")
    } else {
        let mins = ((secs + 30) / 60).max(1);
        format!("In {mins} min · {range}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{FixedOffset, TimeZone};

    fn at(h: u32, m: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 7, h, m, 0).unwrap()
    }

    fn cached(id: &str, start: DateTime<Utc>) -> CachedMeeting {
        CachedMeeting {
            meeting: Meeting {
                id: id.into(),
                series_master_id: None,
                title: format!("Meeting {id}"),
                start,
                end: start + Duration::hours(1),
                is_all_day: false,
                all_day_date: None,
                organizer: None,
                attendees_count: 2,
                join_url: None,
                location: None,
                response: ResponseStatus::Accepted,
                is_cancelled: false,
                is_online_meeting: false,
            },
            reminded_at: None,
        }
    }

    #[test]
    fn not_due_before_window() {
        assert!(due(&[cached("a", at(11, 0))], at(10, 49), 10).is_empty());
    }

    #[test]
    fn due_at_window_start() {
        assert_eq!(due(&[cached("a", at(11, 0))], at(10, 50), 10), ["a"]);
    }

    #[test]
    fn due_after_late_start() {
        assert_eq!(due(&[cached("a", at(11, 0))], at(10, 58), 10), ["a"]);
    }

    #[test]
    fn not_due_after_meeting_started() {
        assert!(due(&[cached("a", at(11, 0))], at(11, 0), 10).is_empty());
        assert!(due(&[cached("a", at(11, 0))], at(11, 5), 10).is_empty());
    }

    #[test]
    fn not_due_when_reminded() {
        let mut m = cached("a", at(11, 0));
        m.reminded_at = Some(at(10, 50));
        assert!(due(&[m], at(10, 55), 10).is_empty());
    }

    #[test]
    fn skips_all_day_cancelled_declined() {
        let mut all_day = cached("all-day", at(11, 0));
        all_day.meeting.is_all_day = true;
        let mut cancelled = cached("cancelled", at(11, 0));
        cancelled.meeting.is_cancelled = true;
        let mut declined = cached("declined", at(11, 0));
        declined.meeting.response = ResponseStatus::Declined;
        let all = [all_day, cancelled, declined, cached("ok", at(11, 0))];
        assert_eq!(due(&all, at(10, 55), 10), ["ok"]);
        assert_eq!(next_wake(&all[..3], at(10, 0), 10), None);
    }

    #[test]
    fn zero_minutes_never_due_after_start() {
        // 0 minutes means no reminder: the window `start <= now < start` is empty.
        let m = [cached("a", at(11, 0))];
        assert!(due(&m, at(10, 59), 0).is_empty());
        assert!(due(&m, at(11, 0), 0).is_empty());
    }

    #[test]
    fn next_wake_picks_earliest_eligible() {
        let mut reminded = cached("early", at(10, 20));
        reminded.reminded_at = Some(at(10, 0));
        let all = [
            cached("late", at(13, 0)),
            cached("soon", at(11, 0)),
            reminded,
            cached("past", at(9, 0)),
        ];
        assert_eq!(next_wake(&all, at(10, 0), 10), Some(at(10, 50)));
        // Exactly at the wake time it is due now, not "next".
        assert_eq!(next_wake(&all, at(10, 50), 10), Some(at(12, 50)));
        assert_eq!(next_wake(&[], at(10, 0), 10), None);
    }

    #[test]
    fn next_upcoming_skips_started_cancelled_and_declined() {
        let mut cancelled = cached("c", at(10, 30));
        cancelled.meeting.is_cancelled = true;
        let all = [cached("past", at(9, 0)), cancelled, cached("n", at(12, 0))];
        assert_eq!(next_upcoming(&all, at(10, 0)).unwrap().id, "n");
        assert!(next_upcoming(&all, at(13, 0)).is_none());
    }

    #[test]
    fn body_in_ten_min() {
        let tz = FixedOffset::east_opt(5 * 3600 + 1800).unwrap();
        let m = cached("a", at(5, 30)).meeting;
        assert_eq!(reminder_body(&m, at(5, 20), &tz), "In 10 min · 11:00–12:00");
    }

    #[test]
    fn body_starting_now() {
        let tz = FixedOffset::east_opt(5 * 3600 + 1800).unwrap();
        let m = cached("a", at(5, 30)).meeting;
        assert_eq!(
            reminder_body(&m, at(5, 29) + Duration::seconds(30), &tz),
            "Starting now · 11:00–12:00"
        );
    }

    #[test]
    fn body_minutes_round_and_never_below_one() {
        let tz = Utc;
        let m = cached("a", at(11, 0)).meeting;
        assert_eq!(
            reminder_body(&m, at(10, 58) + Duration::seconds(10), &tz),
            "In 2 min · 11:00–12:00"
        );
        assert_eq!(reminder_body(&m, at(10, 59), &tz), "In 1 min · 11:00–12:00");
    }
}
