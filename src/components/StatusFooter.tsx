import { useEffect, useState } from "react";
import { commands, events } from "../lib/ipc";
import type { AppStatus } from "../lib/ipc";
import { STATUS_CHANGED } from "../lib/statusEvents";
import { safe } from "../lib/ipc/useMeetings";

export function StatusFooter() {
  const [status, setStatus] = useState<AppStatus | null>(null);

  useEffect(() => {
    let cancelled = false;
    const refresh = () =>
      void commands.getStatus().then((s) => {
        if (!cancelled) setStatus(s);
      });
    refresh();
    window.addEventListener(STATUS_CHANGED, refresh);
    const unlisteners: Array<() => void> = [];
    for (const ev of [events.settingsChanged, events.meetingsUpdated]) {
      void ev.listen(refresh).then((u) => {
        if (cancelled) safe(u);
        else unlisteners.push(u);
      });
    }
    return () => {
      cancelled = true;
      window.removeEventListener(STATUS_CHANGED, refresh);
      unlisteners.forEach(safe);
    };
  }, []);

  if (!status) return <footer className="status-footer" />;
  const calendar =
    status.calendarSource === "microsoft"
      ? `● m365${status.msAccount ? ` · ${status.msAccount}` : ""}`
      : "● calendar: sample";
  return (
    <footer className="status-footer">
      <div>{calendar}</div>
      <div>{status.hasApiKey ? "claude ready" : "claude: no key"}</div>
    </footer>
  );
}
