import type { CachedMeeting } from "./ipc";

export type Tone = "accent" | "muted" | "success" | "warn";

export interface DayGroup {
  day: string;
  label: string;
  meetings: CachedMeeting[];
}

export interface Grouped {
  nextUp: CachedMeeting | null;
  today: CachedMeeting[];
  upcoming: DayGroup[];
}

const WEEKDAYS = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

export function runtimeTimeZone(): string {
  return Intl.DateTimeFormat().resolvedOptions().timeZone;
}

function parts(d: Date, timeZone: string): Record<string, string> {
  const out: Record<string, string> = {};
  for (const p of new Intl.DateTimeFormat("en-GB", {
    timeZone,
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
    hourCycle: "h23",
  }).formatToParts(d)) {
    out[p.type] = p.value;
  }
  return out;
}

function dayKeyOf(d: Date, timeZone: string): string {
  const p = parts(d, timeZone);
  return `${p.year}-${p.month}-${p.day}`;
}

/** `YYYY-MM-DD` of the day the meeting belongs to; all-day events use their own date. */
export function localDayKey(m: CachedMeeting, timeZone: string): string {
  if (m.isAllDay && m.allDayDate) return m.allDayDate;
  return dayKeyOf(new Date(m.start), timeZone);
}

function addDays(key: string, n: number): string {
  const [y, mo, d] = key.split("-").map(Number);
  return new Date(Date.UTC(y, mo - 1, d + n)).toISOString().slice(0, 10);
}

function dayLabel(key: string): string {
  const [y, mo, d] = key.split("-").map(Number);
  const date = new Date(Date.UTC(y, mo - 1, d));
  return `${WEEKDAYS[date.getUTCDay()]} ${d} ${MONTHS[mo - 1]}`;
}

function isDeclined(m: CachedMeeting): boolean {
  return m.response === "declined";
}

function isReal(m: CachedMeeting): boolean {
  return !m.isAllDay && !m.isCancelled && !isDeclined(m);
}

function byTime(a: CachedMeeting, b: CachedMeeting): number {
  if (a.isAllDay !== b.isAllDay) return a.isAllDay ? -1 : 1;
  return new Date(a.start).getTime() - new Date(b.start).getTime();
}

export function groupMeetings(ms: CachedMeeting[], now: Date, timeZone: string): Grouped {
  const todayKey = dayKeyOf(now, timeZone);
  const tomorrowKey = addDays(todayKey, 1);
  const today: CachedMeeting[] = [];
  const byDay = new Map<string, CachedMeeting[]>();
  for (const m of [...ms].sort(byTime)) {
    const key = localDayKey(m, timeZone);
    if (key === todayKey) today.push(m);
    else if (key > todayKey) byDay.set(key, [...(byDay.get(key) ?? []), m]);
  }
  const upcoming = [...byDay.entries()]
    .sort(([a], [b]) => (a < b ? -1 : 1))
    .map(([day, meetings]) => ({
      day,
      label: day === tomorrowKey ? "Tomorrow" : dayLabel(day),
      meetings,
    }));
  const nextUp = today.find((m) => isReal(m) && new Date(m.end) > now) ?? null;
  return { nextUp, today, upcoming };
}

export function meetingStatus(m: CachedMeeting, now: Date): { text: string; tone: Tone } {
  if (m.isCancelled) return { text: "Cancelled", tone: "muted" };
  if (isDeclined(m)) return { text: "Declined", tone: "muted" };
  if (m.isAllDay) return { text: "All day", tone: "muted" };
  const start = new Date(m.start).getTime();
  const end = new Date(m.end).getTime();
  const t = now.getTime();
  if (end <= t) return { text: "Ended", tone: "muted" };
  let text = "";
  let tone: Tone = "muted";
  if (start <= t) {
    text = "Now";
    tone = "accent";
  } else {
    const mins = Math.ceil((start - t) / 60_000);
    if (mins <= 60) {
      text = `In ${mins} min`;
      tone = "accent";
    }
  }
  if (!m.joinUrl) text = text ? `${text} · No Teams link` : "No Teams link";
  return { text, tone };
}

export function greeting(
  now: Date,
  firstName: string | null,
  timeZone: string = runtimeTimeZone(),
): string {
  const hour = Number(parts(now, timeZone).hour);
  const part = hour < 12 ? "morning" : hour < 17 ? "afternoon" : "evening";
  return `Good ${part}, ${firstName || "there"}`;
}

export function summaryLine(today: CachedMeeting[], now: Date): string {
  const n = today.filter((m) => isReal(m) && new Date(m.end) > now).length;
  if (n === 0) return "No more meetings today";
  return `${n} meeting${n === 1 ? "" : "s"} left today`;
}

/** `HH:mm` in the given zone. */
export function formatTime(iso: string, timeZone: string): string {
  const p = parts(new Date(iso), timeZone);
  return `${p.hour}:${p.minute}`;
}

export function timeRange(m: CachedMeeting, timeZone: string): string {
  if (m.isAllDay) return "All day";
  return `${formatTime(m.start, timeZone)}–${formatTime(m.end, timeZone)}`;
}

/** "in 10 min", "in 2 h 5 min", or "now" for the Next up card. */
export function untilText(m: CachedMeeting, now: Date): string {
  const mins = Math.ceil((new Date(m.start).getTime() - now.getTime()) / 60_000);
  if (mins <= 0) return "now";
  if (mins < 60) return `in ${mins} min`;
  const h = Math.floor(mins / 60);
  const r = mins % 60;
  return r === 0 ? `in ${h} h` : `in ${h} h ${r} min`;
}
