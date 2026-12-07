import type { CachedMeeting, MeetingsView } from "../lib/ipc";

/** Fixed clock for tests: 11:00 in Asia/Kolkata. */
export const NOW = new Date("2026-12-07T05:30:00Z");
export const TZ = "Asia/Kolkata";

const HOUR = 3_600_000;
const MIN = 60_000;

function iso(offsetMs: number): string {
  return new Date(NOW.getTime() + offsetMs).toISOString();
}

function meeting(
  id: string,
  title: string,
  startOffsetMs: number,
  mins: number,
  organizer: string,
  attendeesCount: number,
  extra: Partial<CachedMeeting> = {},
): CachedMeeting {
  return {
    id: `sample-${id}`,
    seriesMasterId: null,
    title,
    start: iso(startOffsetMs),
    end: iso(startOffsetMs + mins * MIN),
    isAllDay: false,
    allDayDate: null,
    organizer,
    attendeesCount,
    joinUrl: `https://teams.microsoft.com/l/meetup-join/19%3ameeting_sample-${id}%40thread.v2/0`,
    location: null,
    response: "accepted",
    isCancelled: false,
    isOnlineMeeting: true,
    remindedAt: null,
    ...extra,
  };
}

/** TS mirror of the Rust sample set (src-tauri/src/calendar/fake.rs) at NOW. */
export const sampleMeetings: CachedMeeting[] = [
  meeting("standup", "Daily Standup", -2 * HOUR, 15, "Priya Sharma", 6),
  meeting("planning", "Sprint Planning", 10 * MIN, 60, "Alex Chen", 9, {
    seriesMasterId: "sample-series-planning",
  }),
  meeting("auth", "Auth migration sync", 3 * HOUR, 30, "Sam Rivera", 4),
  meeting("vendor", "Vendor demo", 4 * HOUR, 45, "Jordan Lee", 5, {
    response: "declined",
  }),
  meeting("1on1", "1:1 with Priya", 5 * HOUR, 30, "Priya Sharma", 2, {
    joinUrl: null,
    isOnlineMeeting: false,
    location: "Room 4B",
    response: "organizer",
  }),
  // Local midnight in Asia/Kolkata (2026-12-07 00:00 +05:30) for 24 h.
  {
    ...meeting("freeze", "Release freeze", 0, 24 * 60, "Alex Chen", 1, {
      joinUrl: null,
      isOnlineMeeting: false,
      isAllDay: true,
      allDayDate: "2026-12-07",
    }),
    start: "2026-12-06T18:30:00.000Z",
    end: "2026-12-07T18:30:00.000Z",
  },
  meeting("retro", "Sprint Retro", 24 * HOUR, 60, "Alex Chen", 8),
  meeting("arch", "Architecture review", 48 * HOUR, 60, "Sam Rivera", 7, {
    isCancelled: true,
  }),
  meeting("demo", "Demo day", 72 * HOUR, 90, "Jordan Lee", 20),
];

export function sampleView(over: Partial<MeetingsView> = {}): MeetingsView {
  return {
    source: "sample",
    meetings: sampleMeetings,
    fetchedAt: iso(-5 * MIN),
    userFirstName: null,
    refreshError: null,
    ...over,
  };
}
