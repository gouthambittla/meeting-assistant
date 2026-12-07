import { useState } from "react";
import { commands } from "../lib/ipc";
import "../components/shell.css";

export function DataLocked({ onReset }: { onReset?: () => void }) {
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
      <button type="button" className="btn-primary" disabled={busy} onClick={reset}>
        Reset local data
      </button>
      {failed && <p role="alert">Reset failed. Try again.</p>}
    </main>
  );
}
