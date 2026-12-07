use super::Db;
use crate::calendar::{Meeting, SourceKind, TimeRange};
use crate::error::{AppError, AppResult};
use chrono::{DateTime, SecondsFormat, Utc};
use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use specta::Type;
use std::collections::HashSet;

/// A cached meeting plus local bookkeeping that the calendar does not know.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CachedMeeting {
    #[serde(flatten)]
    pub meeting: Meeting,
    pub reminded_at: Option<DateTime<Utc>>,
}

/// Fixed-width UTC format so the strings sort the same as the instants.
fn ts(t: DateTime<Utc>) -> String {
    t.to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn parse_ts(s: &str) -> AppResult<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s)
        .map(|t| t.with_timezone(&Utc))
        .map_err(|e| AppError::Db(format!("bad stored time: {e}")))
}

fn source_str(k: SourceKind) -> &'static str {
    match k {
        SourceKind::Sample => "sample",
        SourceKind::Microsoft => "microsoft",
    }
}

fn row_to_cached(json: String, reminded: Option<String>) -> AppResult<CachedMeeting> {
    let meeting: Meeting = serde_json::from_str(&json)
        .map_err(|e| AppError::Db(format!("bad stored meeting: {e}")))?;
    let reminded_at = reminded.as_deref().map(parse_ts).transpose()?;
    Ok(CachedMeeting {
        meeting,
        reminded_at,
    })
}

pub struct MeetingsRepo<'a>(pub &'a Db);

impl MeetingsRepo<'_> {
    /// Makes the cache for `range` equal `meetings`: rows of `source` that
    /// overlap the range and are not in the list are deleted, the rest are
    /// upserted. Rows outside the range are untouched. `reminded_at` survives
    /// an upsert unless the meeting's start changed.
    pub fn replace_range(
        &self,
        source: SourceKind,
        range: TimeRange,
        meetings: &[Meeting],
        fetched_at: DateTime<Utc>,
    ) -> AppResult<()> {
        let keep: HashSet<&str> = meetings.iter().map(|m| m.id.as_str()).collect();
        let jsons = meetings
            .iter()
            .map(|m| serde_json::to_string(m).map_err(|e| AppError::Db(e.to_string())))
            .collect::<AppResult<Vec<_>>>()?;
        self.0.with_conn(|conn| {
            let tx = conn.unchecked_transaction()?;
            let stale: Vec<String> = {
                let mut stmt = tx.prepare(
                    "SELECT id FROM meetings WHERE source = ?1 AND start_utc < ?2 AND end_utc > ?3",
                )?;
                stmt.query_map(
                    params![source_str(source), ts(range.end), ts(range.start)],
                    |r| r.get::<_, String>(0),
                )?
                .collect::<rusqlite::Result<Vec<_>>>()?
            };
            for id in stale.iter().filter(|id| !keep.contains(id.as_str())) {
                tx.execute("DELETE FROM meetings WHERE id = ?1", params![id])?;
            }
            for (m, json) in meetings.iter().zip(&jsons) {
                tx.execute(
                    "INSERT INTO meetings (id, source, json, start_utc, end_utc, reminded_at, fetched_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, NULL, ?6)
                     ON CONFLICT(id) DO UPDATE SET
                        source = excluded.source,
                        json = excluded.json,
                        end_utc = excluded.end_utc,
                        fetched_at = excluded.fetched_at,
                        reminded_at = CASE WHEN meetings.start_utc = excluded.start_utc
                                           THEN meetings.reminded_at ELSE NULL END,
                        start_utc = excluded.start_utc",
                    params![
                        m.id,
                        source_str(source),
                        json,
                        ts(m.start),
                        ts(m.end),
                        ts(fetched_at)
                    ],
                )?;
            }
            // The fetch time is its own record: an empty fetch has no rows to carry it.
            tx.execute(
                "INSERT INTO calendar_meta (source, fetched_at) VALUES (?1, ?2)
                 ON CONFLICT(source) DO UPDATE SET fetched_at = excluded.fetched_at",
                params![source_str(source), ts(fetched_at)],
            )?;
            tx.commit()
        })
    }

    /// Meetings of `source` overlapping `range`, ordered by start.
    pub fn list(&self, source: SourceKind, range: TimeRange) -> AppResult<Vec<CachedMeeting>> {
        let rows = self.0.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT json, reminded_at FROM meetings
                 WHERE source = ?1 AND start_utc < ?2 AND end_utc > ?3 ORDER BY start_utc, id",
            )?;
            stmt.query_map(
                params![source_str(source), ts(range.end), ts(range.start)],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?)),
            )?
            .collect::<rusqlite::Result<Vec<_>>>()
        })?;
        rows.into_iter().map(|(j, r)| row_to_cached(j, r)).collect()
    }

    pub fn get(&self, id: &str) -> AppResult<Option<CachedMeeting>> {
        let row = self.0.with_conn(|conn| {
            conn.query_row(
                "SELECT json, reminded_at FROM meetings WHERE id = ?1",
                params![id],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?)),
            )
            .optional()
        })?;
        row.map(|(j, r)| row_to_cached(j, r)).transpose()
    }

    pub fn mark_reminded(&self, id: &str, at: DateTime<Utc>) -> AppResult<()> {
        self.0.with_conn(|conn| {
            conn.execute(
                "UPDATE meetings SET reminded_at = ?1 WHERE id = ?2",
                params![ts(at), id],
            )
            .map(|_| ())
        })
    }

    pub fn clear(&self) -> AppResult<()> {
        self.0.with_conn(|conn| {
            let tx = conn.unchecked_transaction()?;
            tx.execute("DELETE FROM meetings", [])?;
            tx.execute("DELETE FROM calendar_meta", [])?;
            tx.commit()
        })
    }

    /// Time of the last successful fetch for `source`.
    pub fn last_fetched(&self, source: SourceKind) -> AppResult<Option<DateTime<Utc>>> {
        let s: Option<String> = self.0.with_conn(|conn| {
            conn.query_row(
                "SELECT fetched_at FROM calendar_meta WHERE source = ?1",
                params![source_str(source)],
                |r| r.get(0),
            )
            .optional()
        })?;
        s.as_deref().map(parse_ts).transpose()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calendar::ResponseStatus;
    use chrono::{Duration, TimeZone};

    fn t0() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 7, 9, 0, 0).unwrap()
    }
    fn range() -> TimeRange {
        TimeRange {
            start: t0() - Duration::hours(1),
            end: t0() + Duration::days(8),
        }
    }
    fn meeting(id: &str, start: DateTime<Utc>) -> Meeting {
        Meeting {
            id: id.into(),
            series_master_id: None,
            title: format!("Meeting {id}"),
            start,
            end: start + Duration::minutes(30),
            is_all_day: false,
            all_day_date: None,
            organizer: None,
            attendees_count: 2,
            join_url: None,
            location: None,
            response: ResponseStatus::Accepted,
            is_cancelled: false,
            is_online_meeting: false,
        }
    }
    fn db() -> Db {
        Db::open_in_memory().unwrap()
    }
    fn ids(v: &[CachedMeeting]) -> Vec<&str> {
        v.iter().map(|c| c.meeting.id.as_str()).collect()
    }
    fn replace(repo: &MeetingsRepo, ms: &[Meeting]) {
        repo.replace_range(SourceKind::Sample, range(), ms, t0())
            .unwrap();
    }

    #[test]
    fn replace_and_list_ordered() {
        let db = db();
        let repo = MeetingsRepo(&db);
        replace(
            &repo,
            &[
                meeting("c", t0() + Duration::hours(3)),
                meeting("a", t0() + Duration::hours(1)),
                meeting("b", t0() + Duration::hours(2)),
            ],
        );
        let listed = repo.list(SourceKind::Sample, range()).unwrap();
        assert_eq!(ids(&listed), vec!["a", "b", "c"]);
        assert_eq!(listed[0].meeting, meeting("a", t0() + Duration::hours(1)));
        assert_eq!(repo.get("b").unwrap().unwrap().meeting.title, "Meeting b");
        assert!(repo.get("zzz").unwrap().is_none());
        assert_eq!(repo.last_fetched(SourceKind::Sample).unwrap(), Some(t0()));
    }

    #[test]
    fn replace_deletes_missing() {
        let db = db();
        let repo = MeetingsRepo(&db);
        replace(
            &repo,
            &[
                meeting("a", t0() + Duration::hours(1)),
                meeting("b", t0() + Duration::hours(2)),
            ],
        );
        replace(&repo, &[meeting("b", t0() + Duration::hours(2))]);
        assert_eq!(
            ids(&repo.list(SourceKind::Sample, range()).unwrap()),
            vec!["b"]
        );
    }

    #[test]
    fn upsert_preserves_reminded_at() {
        let db = db();
        let repo = MeetingsRepo(&db);
        let m = meeting("a", t0() + Duration::hours(1));
        replace(&repo, std::slice::from_ref(&m));
        repo.mark_reminded("a", t0()).unwrap();
        let mut renamed = m.clone();
        renamed.title = "Renamed".into();
        replace(&repo, &[renamed]);
        let got = repo.get("a").unwrap().unwrap();
        assert_eq!(got.meeting.title, "Renamed");
        assert_eq!(got.reminded_at, Some(t0()));
    }

    #[test]
    fn upsert_resets_reminded_at_when_start_changes() {
        let db = db();
        let repo = MeetingsRepo(&db);
        replace(&repo, &[meeting("a", t0() + Duration::hours(1))]);
        repo.mark_reminded("a", t0()).unwrap();
        replace(&repo, &[meeting("a", t0() + Duration::hours(2))]);
        let got = repo.get("a").unwrap().unwrap();
        assert_eq!(got.meeting.start, t0() + Duration::hours(2));
        assert_eq!(got.reminded_at, None);
    }

    #[test]
    fn clear_empties() {
        let db = db();
        let repo = MeetingsRepo(&db);
        replace(&repo, &[meeting("a", t0() + Duration::hours(1))]);
        repo.clear().unwrap();
        assert!(repo.list(SourceKind::Sample, range()).unwrap().is_empty());
        assert_eq!(repo.last_fetched(SourceKind::Sample).unwrap(), None);
    }

    #[test]
    fn other_source_rows_untouched_and_not_listed() {
        let db = db();
        let repo = MeetingsRepo(&db);
        repo.replace_range(
            SourceKind::Microsoft,
            range(),
            &[meeting("ms", t0() + Duration::hours(1))],
            t0(),
        )
        .unwrap();
        replace(&repo, &[meeting("a", t0() + Duration::hours(1))]);
        replace(&repo, &[]);
        assert!(repo.list(SourceKind::Sample, range()).unwrap().is_empty());
        assert_eq!(
            ids(&repo.list(SourceKind::Microsoft, range()).unwrap()),
            vec!["ms"]
        );
    }

    #[test]
    fn empty_replace_records_fetch_time() {
        let db = db();
        let repo = MeetingsRepo(&db);
        assert_eq!(repo.last_fetched(SourceKind::Sample).unwrap(), None);
        replace(&repo, &[]);
        assert_eq!(repo.last_fetched(SourceKind::Sample).unwrap(), Some(t0()));
    }

    #[test]
    fn rows_outside_range_untouched() {
        let db = db();
        let repo = MeetingsRepo(&db);
        let far = TimeRange {
            start: t0() + Duration::days(30),
            end: t0() + Duration::days(31),
        };
        let outside = meeting("far", t0() + Duration::days(30) + Duration::hours(1));
        repo.replace_range(SourceKind::Sample, far, &[outside], t0())
            .unwrap();
        replace(&repo, &[meeting("a", t0() + Duration::hours(1))]);
        replace(&repo, &[]);
        assert!(repo.list(SourceKind::Sample, range()).unwrap().is_empty());
        assert_eq!(
            ids(&repo.list(SourceKind::Sample, far).unwrap()),
            vec!["far"]
        );
    }
}
