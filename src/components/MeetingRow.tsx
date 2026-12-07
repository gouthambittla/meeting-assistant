import type { CachedMeeting } from "../lib/ipc";
import { meetingStatus, timeRange } from "../lib/meetings";
import { JoinButton } from "./JoinButton";

export function MeetingRow({
  meeting,
  now,
  timeZone,
  expanded,
  highlighted,
  onToggle,
}: {
  meeting: CachedMeeting;
  now: Date;
  timeZone: string;
  expanded: boolean;
  highlighted: boolean;
  onToggle: (id: string) => void;
}) {
  const status = meetingStatus(meeting, now);
  const detailId = `detail-${meeting.id}`;
  return (
    <li
      id={`meeting-${meeting.id}`}
      className="meeting-row"
      data-highlighted={highlighted ? "true" : undefined}
    >
      <button
        type="button"
        className="meeting-head"
        aria-expanded={expanded}
        aria-controls={detailId}
        onClick={() => onToggle(meeting.id)}
      >
        <span className="mono meeting-time">{timeRange(meeting, timeZone)}</span>
        <span className="meeting-main">
          <span className="meeting-title">{meeting.title}</span>
          {status.text && (
            <span className={`meeting-status tone-${status.tone}`}>{status.text}</span>
          )}
        </span>
      </button>
      {expanded && (
        <div id={detailId} className="meeting-detail">
          <dl>
            {meeting.organizer && (
              <>
                <dt>Organizer</dt>
                <dd>{meeting.organizer}</dd>
              </>
            )}
            <dt>Attendees</dt>
            <dd>{meeting.attendeesCount}</dd>
            {meeting.location && (
              <>
                <dt>Location</dt>
                <dd>{meeting.location}</dd>
              </>
            )}
            {meeting.seriesMasterId && (
              <>
                <dt>Repeats</dt>
                <dd>Recurring</dd>
              </>
            )}
          </dl>
          <JoinButton meeting={meeting} />
        </div>
      )}
    </li>
  );
}
