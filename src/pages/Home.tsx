import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Link, useSearchParams } from "react-router";
import { MeetingList } from "../components/MeetingList";
import { NextUpCard } from "../components/NextUpCard";
import { commands, events, useMeetings } from "../lib/ipc";
import { safe } from "../lib/ipc/useMeetings";
import {
  formatTime,
  greeting,
  groupMeetings,
  runtimeTimeZone,
  summaryLine,
} from "../lib/meetings";
import "./home.css";

/** `timeZone` is only overridden in tests. */
export function Home({ timeZone = runtimeTimeZone() }: { timeZone?: string }) {
  const { view, error, loading } = useMeetings();
  const [params, setParams] = useSearchParams();
  const [now, setNow] = useState(() => new Date());
  const [highlightedId, setHighlightedId] = useState<string | null>(() =>
    params.get("meeting"),
  );
  const expandedId = params.get("meeting");
  // Id waiting to be scrolled into view; cleared once the row has been scrolled to.
  const scrollTarget = useRef<string | null>(params.get("meeting"));

  useEffect(() => {
    const t = setInterval(() => setNow(new Date()), 30_000);
    return () => clearInterval(t);
  }, []);

  const open = useCallback(
    (id: string) => {
      scrollTarget.current = id;
      setHighlightedId(id);
      setParams({ meeting: id });
    },
    [setParams],
  );

  // A cold start may have been asked to open a meeting before the page existed.
  useEffect(() => {
    let cancelled = false;
    void commands
      .takePendingOpenMeeting()
      .then((id) => {
        if (id && !cancelled) open(id);
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [open]);

  useEffect(() => {
    let cancelled = false;
    let unlisten: (() => void) | null = null;
    void events.openMeeting
      .listen((e) => {
        open(e.payload.id);
        // Clear the stored id so a later remount does not re-open a stale meeting.
        void commands.takePendingOpenMeeting().catch(() => {});
      })
      .then((u) => {
        if (cancelled) safe(u);
        else unlisten = u;
      });
    return () => {
      cancelled = true;
      if (unlisten) safe(unlisten);
    };
  }, [open]);

  useEffect(() => {
    const id = scrollTarget.current;
    if (!id || !view) return;
    const el = document.getElementById(`meeting-${id}`);
    if (!el) return;
    scrollTarget.current = null;
    el.scrollIntoView?.({ block: "center" });
  }, [highlightedId, view]);

  const toggle = useCallback(
    (id: string) => {
      setHighlightedId(null);
      if (params.get("meeting") === id) setParams({});
      else setParams({ meeting: id });
    },
    [params, setParams],
  );

  const grouped = useMemo(
    () => (view ? groupMeetings(view.meetings, now, timeZone) : null),
    [view, now, timeZone],
  );

  if (loading || !view || !grouped) {
    if (error) {
      return (
        <section className="page home">
          <div className="banner" role="alert">
            Couldn't load meetings
          </div>
        </section>
      );
    }
    return (
      <section className="page home" aria-label="Loading meetings">
        <div className="skeleton skeleton-title" />
        <div className="skeleton skeleton-line" />
        <div className="skeleton skeleton-card" />
      </section>
    );
  }

  const listProps = { now, timeZone, expandedId, highlightedId, onToggle: toggle };
  const empty = view.meetings.length === 0;
  const err = view.refreshError;

  return (
    <section className="page home">
      {err && (
        <div className="banner" role="status">
          <span>
            Couldn't refresh
            {view.fetchedAt ? ` · showing ${formatTime(view.fetchedAt, timeZone)}` : ""}
          </span>
          {err.kind === "authRequired" && <Link to="/settings">Sign in again</Link>}
        </div>
      )}
      <header className="home-header">
        <h1 className="home-greeting">{greeting(now, view.userFirstName, timeZone)}</h1>
        {view.source === "sample" && <span className="pill">Sample data</span>}
      </header>
      <p className="home-summary">{summaryLine(grouped.today, now)}</p>

      {empty ? (
        <p className="empty">No meetings in the next 7 days</p>
      ) : (
        <>
          <div className="home-columns">
            <NextUpCard meeting={grouped.nextUp} now={now} timeZone={timeZone} />
            <section className="card today" aria-label="Today">
              <h2 className="section-title">Today</h2>
              {grouped.today.length === 0 ? (
                <p className="muted">No meetings today</p>
              ) : (
                <MeetingList meetings={grouped.today} {...listProps} />
              )}
            </section>
          </div>
          <section className="upcoming" aria-label="Next 7 days">
            <h2 className="section-title">Next 7 days</h2>
            {grouped.upcoming.length === 0 && <p className="muted">Nothing scheduled</p>}
            {grouped.upcoming.map((d) => (
              <div key={d.day} className="day-group">
                <h3 className="day-label">{d.label}</h3>
                <MeetingList meetings={d.meetings} {...listProps} />
              </div>
            ))}
          </section>
        </>
      )}
    </section>
  );
}
