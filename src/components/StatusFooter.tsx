import { useEffect, useState } from "react";
import { commands, events } from "../lib/ipc";
import type { AppStatus } from "../lib/ipc";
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
    const unlisteners: Array<() => void> = [];
    for (const ev of [events.settingsChanged, events.meetingsUpdated]) {
      void ev.listen(refresh).then((u) => {
        if (cancelled) safe(u);
        else unlisteners.push(u);
      });
    }
    return () => {
      cancelled = true;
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
