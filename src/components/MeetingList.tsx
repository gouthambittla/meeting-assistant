import type { CachedMeeting } from "../lib/ipc";
import { MeetingRow } from "./MeetingRow";

export function MeetingList({
  meetings,
  now,
  timeZone,
  expandedId,
  highlightedId,
  onToggle,
}: {
  meetings: CachedMeeting[];
  now: Date;
  timeZone: string;
  expandedId: string | null;
  highlightedId: string | null;
  onToggle: (id: string) => void;
}) {
  return (
    <ul className="meeting-list">
      {meetings.map((m) => (
        <MeetingRow
          key={m.id}
          meeting={m}
          now={now}
          timeZone={timeZone}
          expanded={expandedId === m.id}
          highlighted={highlightedId === m.id}
          onToggle={onToggle}
        />
      ))}
    </ul>
  );
}
