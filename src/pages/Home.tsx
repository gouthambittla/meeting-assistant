import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Link, useLocation, useSearchParams } from "react-router";
import { MeetingList } from "../components/MeetingList";
import { NextUpCard } from "../components/NextUpCard";
import { useMeetings } from "../lib/ipc";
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
  const location = useLocation();
  const [now, setNow] = useState(() => new Date());
  const expandedId = params.get("meeting");
  // A `?meeting=` that arrives by navigation (toast, command bar, a link) is
  // highlighted; one the user set by clicking a row here is not.
  const toggled = (location.state as { toggled?: boolean } | null)?.toggled === true;
  const highlightedId = toggled ? null : expandedId;
  // The navigation whose highlighted row has been scrolled into view.
  const scrolledFor = useRef<string | null>(null);

  useEffect(() => {
    const t = setInterval(() => setNow(new Date()), 30_000);
    return () => clearInterval(t);
  }, []);

  // Scroll once per navigation, so a later refresh does not scroll again but
  // re-opening the same meeting does.
  useEffect(() => {
    if (!highlightedId || !view || scrolledFor.current === location.key) return;
    const el = document.getElementById(`meeting-${highlightedId}`);
    if (!el) return;
    scrolledFor.current = location.key;
    el.scrollIntoView?.({ block: "center" });
  }, [highlightedId, view, location.key]);

  const toggle = useCallback(
    (id: string) => {
      const next: Record<string, string> =
        params.get("meeting") === id ? {} : { meeting: id };
      setParams(next, { state: { toggled: true } });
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
