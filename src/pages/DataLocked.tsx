import { useState } from "react";
import { commands, type LockReason } from "../lib/ipc";
import "../components/shell.css";

/** Extra detail for reasons the main paragraph does not already cover. */
const REASON_TEXT: Partial<Record<LockReason, string>> = {
  cannotUnlock: "The stored key doesn't open the database, or the file is damaged.",
  keyUnavailable:
    "Windows Credential Manager couldn't be read. Restarting the app may fix this without a reset.",
};

export function DataLocked({
  reason,
  onReset,
}: {
  reason?: LockReason | null;
  onReset?: () => void;
}) {
  const detail = reason ? REASON_TEXT[reason] : undefined;
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);

  async function reset() {
    setBusy(true);
    setFailed(false);
    const r = await commands.resetLocalData();
    if (r.status === "ok") {
      (onReset ?? (() => window.location.reload()))();
    } else {
      setFailed(true);
      setBusy(false);
    }
  }

  return (
    <main className="locked">
      <h1>Local data can't be unlocked</h1>
      <p>
        The key for this computer's encrypted data is missing. Resetting deletes
        local meeting data and settings; your calendar will reload.
      </p>
      {detail && <p className="locked-reason">{detail}</p>}
      <button type="button" className="btn-primary" disabled={busy} onClick={reset}>
        Reset local data
      </button>
      {failed && <p role="alert">Reset failed. Try again.</p>}
    </main>
  );
}
