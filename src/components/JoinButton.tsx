import { useState } from "react";
import { commands } from "../lib/ipc";
import type { CachedMeeting } from "../lib/ipc";

/** Opens the Teams link. Renders nothing for meetings with no link or cancelled ones. */
export function JoinButton({ meeting }: { meeting: CachedMeeting }) {
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  if (!meeting.joinUrl || meeting.isCancelled) return null;

  const join = async () => {
    setBusy(true);
    setFailed(false);
    try {
      const r = await commands.joinMeeting(meeting.id);
      if (r.status === "error") setFailed(true);
    } catch {
      setFailed(true);
    } finally {
      setBusy(false);
    }
  };

  return (
    <span className="join">
      <button
        type="button"
        className="btn-primary"
        aria-label={`Join ${meeting.title}`}
        disabled={busy}
        onClick={() => void join()}
      >
        Join
      </button>
      {failed && (
        <span role="alert" className="join-error">
          Couldn't open the link
        </span>
      )}
    </span>
  );
}
