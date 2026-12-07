import type { CachedMeeting } from "../lib/ipc";
import { timeRange, untilText } from "../lib/meetings";
import { JoinButton } from "./JoinButton";

export function NextUpCard({
  meeting,
  now,
  timeZone,
}: {
  meeting: CachedMeeting | null;
  now: Date;
  timeZone: string;
}) {
  if (!meeting) {
    return (
      <section className="card next-up" data-testid="next-up" aria-label="Next up">
        <div className="next-up-label">Next up</div>
        <p className="muted">Nothing else today</p>
      </section>
    );
  }
  const meta = [
    meeting.joinUrl ? "Teams" : meeting.location,
    `${meeting.attendeesCount} people`,
    meeting.seriesMasterId ? "recurring" : null,
  ].filter(Boolean);
  return (
    <section className="card next-up" data-testid="next-up" aria-label="Next up">
      <div className="next-up-label">Next up · {untilText(meeting, now)}</div>
      <h2 className="next-up-title">{meeting.title}</h2>
      <div className="mono next-up-time">{timeRange(meeting, timeZone)}</div>
      <div className="muted">{meta.join(" · ")}</div>
      <div className="next-up-actions">
        <JoinButton meeting={meeting} />
      </div>
    </section>
  );
}
