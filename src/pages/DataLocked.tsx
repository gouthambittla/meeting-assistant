import { useState } from "react";
import { commands, type LockReason } from "../lib/ipc";
import "../components/shell.css";

const CANNOT_UNLOCK = "The stored key doesn't open the database, or the file is damaged.";
const UNAVAILABLE =
  "Windows Credential Manager couldn't be read. Your local data hasn't been changed.";
const STILL_UNAVAILABLE = "Still can't read Windows Credential Manager. Try again in a moment.";

export function DataLocked({
  reason: initialReason,
  onUnlocked,
}: {
  reason?: LockReason | null;
  /** Called once the data is usable again; reloads the app by default. */
  onUnlocked?: () => void;
}) {
  const [reason, setReason] = useState(initialReason ?? null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const unlocked = onUnlocked ?? (() => window.location.reload());

  async function reset() {
    setBusy(true);
    setError(null);
    const r = await commands.resetLocalData();
    if (r.status === "ok") {
      unlocked();
    } else {
      setError("Reset failed. Try again.");
      setBusy(false);
    }
  }

  // Credential Manager may be back: open the existing data, never delete it.
  async function retry() {
    setBusy(true);
    setError(null);
    try {
      const s = await commands.retryUnlock();
      if (!s.locked) {
        unlocked();
        return;
      }
      setReason(s.reason);
      if (s.reason === "keyUnavailable") setError(STILL_UNAVAILABLE);
    } catch {
      setError(STILL_UNAVAILABLE);
    }
    setBusy(false);
  }

  if (reason === "keyUnavailable") {
    return (
      <main className="locked">
        <h1>Local data can't be unlocked</h1>
        <p className="locked-reason">{UNAVAILABLE}</p>
        <button type="button" className="btn-primary" disabled={busy} onClick={retry}>
          Try again
        </button>
        {error && <p role="alert">{error}</p>}
      </main>
    );
  }

  return (
    <main className="locked">
      <h1>Local data can't be unlocked</h1>
      <p>
        The key for this computer's encrypted data is missing. Resetting deletes
        local meeting data and settings; your calendar will reload.
      </p>
      {reason === "cannotUnlock" && <p className="locked-reason">{CANNOT_UNLOCK}</p>}
      <button type="button" className="btn-primary" disabled={busy} onClick={reset}>
        Reset local data
      </button>
      {error && <p role="alert">{error}</p>}
    </main>
  );
}
