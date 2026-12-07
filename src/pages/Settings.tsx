import { useCallback, useEffect, useRef, useState } from "react";
import { commands } from "../lib/ipc";
import type {
  AppError,
  AppStatus,
  Settings as SettingsData,
  ThemePref,
} from "../lib/ipc";
import { STATUS_CHANGED } from "../lib/statusEvents";
import { useTheme } from "../theme/ThemeProvider";
import "./settings.css";

const GUID_RE =
  /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
const GUID_MESSAGE =
  "Client ID must look like 00000000-0000-0000-0000-000000000000";
const REMINDER_MESSAGE = "Enter a number from 0 to 60";
const DEBOUNCE_MS = 300;

/** Turns a Rust error into the short text the UI shows. */
export function describeError(e: AppError): string {
  if (e.kind === "ai") {
    const m = e.message;
    if (/No Claude API key/i.test(m)) return "No API key saved";
    if (/key was rejected/i.test(m)) return "Invalid API key";
    if (/rate limit/i.test(m)) {
      const secs = /(\d+)\s*s\b/.exec(m)?.[1];
      return secs
        ? `Rate limited — try again in ${secs} s`
        : "Rate limited — try again shortly";
    }
    if (/Could not reach/i.test(m)) return "Network error";
  }
  return e.message;
}

const THEMES: Array<[ThemePref, string]> = [
  ["system", "System"],
  ["dark", "Dark"],
  ["light", "Light"],
];

export function Settings() {
  const { pref, setPref } = useTheme();
  const [settings, setSettings] = useState<SettingsData | null>(null);
  const [status, setStatus] = useState<AppStatus | null>(null);
  const [saved, setSaved] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);

  const [keyInput, setKeyInput] = useState("");
  const [replacing, setReplacing] = useState(false);
  const [keyError, setKeyError] = useState<string | null>(null);
  const [claudeMsg, setClaudeMsg] = useState<{ ok: boolean; text: string } | null>(null);
  const [testing, setTesting] = useState(false);

  const [model, setModel] = useState("");
  const [clientId, setClientId] = useState("");
  const [tenant, setTenant] = useState("");
  const [minutes, setMinutes] = useState("");
  const [msError, setMsError] = useState<string | null>(null);
  const [reminderMsg, setReminderMsg] = useState<string | null>(null);
  const [msActionError, setMsActionError] = useState<string | null>(null);
  // True while ms_sign_in waits for the browser (up to 5 minutes).
  const [signingIn, setSigningIn] = useState(false);
  const [reminderSent, setReminderSent] = useState<string | null>(null);

  const current = useRef<SettingsData | null>(null);
  const themeRef = useRef(pref);
  useEffect(() => {
    themeRef.current = pref;
  }, [pref]);
  const pending = useRef<Partial<SettingsData>>({});
  const timer = useRef<number | undefined>(undefined);

  const refreshStatus = useCallback(async () => {
    setStatus(await commands.getStatus());
    window.dispatchEvent(new Event(STATUS_CHANGED));
  }, []);

  useEffect(() => {
    let cancelled = false;
    void commands.getSettings().then((r) => {
      if (cancelled || r.status !== "ok") return;
      current.current = r.data;
      setSettings(r.data);
      setModel(r.data.claudeModel);
      setClientId(r.data.msClientId ?? "");
      setTenant(r.data.msTenant);
      setMinutes(String(r.data.reminderMinutes));
    });
    void commands.getStatus().then((s) => {
      if (!cancelled) setStatus(s);
    });
    return () => {
      cancelled = true;
    };
  }, []);

  /** Saves the full current settings with `patch` applied. The theme always comes from the theme provider. */
  const persist = useCallback(async (patch: Partial<SettingsData>): Promise<boolean> => {
    if (!current.current) return true;
    const next = { ...current.current, ...patch, theme: themeRef.current };
    current.current = next;
    setSettings(next);
    const r = await commands.saveSettings(next);
    if (r.status === "ok") {
      setSaveError(null);
      setSaved(true);
      return true;
    }
    setSaved(false);
    setSaveError(describeError(r.error));
    return false;
  }, []);

  /** Saves any queued edit now; resolves false if that save failed. */
  const flush = useCallback(async (): Promise<boolean> => {
    window.clearTimeout(timer.current);
    const patch = pending.current;
    pending.current = {};
    if (Object.keys(patch).length === 0) return true;
    return persist(patch);
  }, [persist]);

  const later = useCallback(
    (patch: Partial<SettingsData>) => {
      pending.current = { ...pending.current, ...patch };
      window.clearTimeout(timer.current);
      timer.current = window.setTimeout(() => void flush(), DEBOUNCE_MS);
    },
    [flush],
  );

  /** Drops a queued save of `key`, for when the field became invalid. */
  const cancel = useCallback((key: keyof SettingsData) => {
    delete pending.current[key];
  }, []);

  // Do not lose an edit made just before leaving the page.
  useEffect(
    () => () => {
      void flush();
    },
    [flush],
  );

  if (!settings || !status) {
    return (
      <div className="settings">
        <h1 className="page-title">Settings</h1>
      </div>
    );
  }

  const saveKey = async () => {
    const key = keyInput.trim();
    if (!key) {
      setKeyError("Enter an API key");
      return;
    }
    const r = await commands.setApiKey(key);
    if (r.status === "ok") {
      setKeyInput("");
      setKeyError(null);
      setReplacing(false);
      setClaudeMsg(null);
      await refreshStatus();
    } else {
      setKeyError(describeError(r.error));
    }
  };

  const removeKey = async () => {
    const r = await commands.clearApiKey();
    if (r.status !== "ok") setKeyError(describeError(r.error));
    else setClaudeMsg(null);
    await refreshStatus();
  };

  const testClaude = async () => {
    setTesting(true);
    setClaudeMsg(null);
    const r = await commands.testClaude();
    setTesting(false);
    if (r.status !== "ok") {
      setClaudeMsg({ ok: false, text: describeError(r.error) });
    } else if (r.data.ok) {
      setClaudeMsg({ ok: true, text: `Connected · ${r.data.model}` });
    } else {
      setClaudeMsg({ ok: false, text: r.data.message });
    }
  };

  const onModel = (v: string) => {
    setModel(v);
    if (v.trim()) later({ claudeModel: v.trim() });
  };

  const onClientId = (v: string) => {
    setClientId(v);
    const t = v.trim();
    if (t && !GUID_RE.test(t)) {
      setMsError(GUID_MESSAGE);
      cancel("msClientId");
      return;
    }
    setMsError(null);
    later({ msClientId: t || null });
  };

  const onTenant = (v: string) => {
    setTenant(v);
    if (v.trim()) later({ msTenant: v.trim() });
  };

  const onMinutes = (v: string) => {
    setMinutes(v);
    const n = Number(v);
    if (v.trim() === "" || !Number.isInteger(n) || n < 0 || n > 60) {
      setReminderMsg(REMINDER_MESSAGE);
      cancel("reminderMinutes");
      return;
    }
    setReminderMsg(null);
    later({ reminderMinutes: n });
  };

  const signIn = async () => {
    if (signingIn) return;
    setMsActionError(null);
    setSigningIn(true);
    try {
      if (!(await flush())) return;
      const r = await commands.msSignIn();
      if (r.status !== "ok") setMsActionError(describeError(r.error));
      await refreshStatus();
    } finally {
      setSigningIn(false);
    }
  };
  const signOut = async () => {
    setMsActionError(null);
    const r = await commands.msSignOut();
    if (r.status !== "ok") setMsActionError(describeError(r.error));
    await refreshStatus();
  };

  const sendTest = async () => {
    const r = await commands.sendTestReminder();
    setReminderSent(r.status === "ok" ? "Test reminder sent" : describeError(r.error));
  };

  const clientIdValid = clientId.trim() !== "" && !msError;
  const showKeyInput = !status.hasApiKey || replacing;

  return (
    <div className="settings">
      <h1 className="page-title">Settings</h1>
      <p className="settings-status" role="status" aria-live="polite">
        {saveError ?? (saved ? "Saved" : "")}
      </p>

      <section className="settings-card" aria-labelledby="s-claude">
        <h2 id="s-claude">Claude</h2>
        {showKeyInput ? (
          <div className="settings-row">
            <label htmlFor="api-key">Anthropic API key</label>
            <div className="settings-inline">
              <input
                id="api-key"
                type="password"
                autoComplete="off"
                spellCheck={false}
                value={keyInput}
                onChange={(e) => setKeyInput(e.target.value)}
              />
              <button type="button" className="btn primary" onClick={() => void saveKey()}>
                Save
              </button>
              {replacing && (
                <button
                  type="button"
                  className="btn"
                  onClick={() => {
                    setReplacing(false);
                    setKeyInput("");
                    setKeyError(null);
                  }}
                >
                  Cancel
                </button>
              )}
            </div>
          </div>
        ) : (
          <div className="settings-inline">
            <span>Saved in Windows Credential Manager</span>
            <button type="button" className="btn" onClick={() => setReplacing(true)}>
              Replace
            </button>
            <button type="button" className="btn" onClick={() => void removeKey()}>
              Remove
            </button>
          </div>
        )}
        {keyError && (
          <p className="settings-error" role="alert">
            {keyError}
          </p>
        )}
        <div className="settings-inline">
          <button type="button" className="btn" disabled={testing} onClick={() => void testClaude()}>
            Test Claude
          </button>
          {claudeMsg && (
            <span
              role="status"
              className={claudeMsg.ok ? "settings-ok" : "settings-error"}
            >
              {claudeMsg.text}
            </span>
          )}
        </div>
        <div className="settings-row">
          <label htmlFor="model">Model</label>
          <input
            id="model"
            className="mono"
            value={model}
            onChange={(e) => onModel(e.target.value)}
          />
        </div>
      </section>

      <section className="settings-card" aria-labelledby="s-ms">
        <h2 id="s-ms">Microsoft 365</h2>
        <div className="settings-row">
          <label htmlFor="client-id">Client ID</label>
          <input
            id="client-id"
            className="mono"
            value={clientId}
            aria-invalid={msError ? true : undefined}
            aria-describedby={msError ? "client-id-error" : undefined}
            onChange={(e) => onClientId(e.target.value)}
          />
          {msError && (
            <p id="client-id-error" className="settings-error">
              {msError}
            </p>
          )}
        </div>
        <div className="settings-row">
          <label htmlFor="tenant">Tenant</label>
          <input
            id="tenant"
            className="mono"
            value={tenant}
            onChange={(e) => onTenant(e.target.value)}
          />
        </div>
        <div className="settings-inline">
          {status.msSignedIn ? (
            <>
              <span>
                Signed in{status.msAccount ? ` · ${status.msAccount}` : ""}
              </span>
              <button type="button" className="btn" onClick={() => void signOut()}>
                Sign out
              </button>
            </>
          ) : (
            <>
              <button
                type="button"
                className="btn primary"
                disabled={!clientIdValid || signingIn}
                aria-busy={signingIn}
                aria-describedby={clientId.trim() === "" ? "signin-hint" : undefined}
                onClick={() => void signIn()}
              >
                {signingIn ? "Waiting for browser…" : "Sign in"}
              </button>
              {clientId.trim() === "" && (
                <span id="signin-hint" className="settings-hint">
                  Add a client ID first
                </span>
              )}
            </>
          )}
        </div>
        {msActionError && (
          <p className="settings-error" role="alert">
            {msActionError}
          </p>
        )}
        <p className="settings-hint">
          Without a client ID the app shows sample meetings.
        </p>
      </section>

      <section className="settings-card" aria-labelledby="s-rem">
        <h2 id="s-rem">Reminders</h2>
        <div className="settings-row">
          <label htmlFor="minutes">Minutes before a meeting</label>
          <input
            id="minutes"
            type="number"
            min={0}
            max={60}
            value={minutes}
            aria-invalid={reminderMsg ? true : undefined}
            onChange={(e) => onMinutes(e.target.value)}
          />
          {reminderMsg && <p className="settings-error">{reminderMsg}</p>}
        </div>
        <div className="settings-inline">
          <button type="button" className="btn" onClick={() => void sendTest()}>
            Send test reminder
          </button>
          {reminderSent && <span className="settings-hint">{reminderSent}</span>}
        </div>
      </section>

      <section className="settings-card" aria-labelledby="s-app">
        <h2 id="s-app">App</h2>
        <label className="settings-switch">
          <input
            type="checkbox"
            role="switch"
            checked={settings.startWithWindows}
            onChange={(e) => void persist({ startWithWindows: e.target.checked })}
          />
          Start with Windows
        </label>
        <div className="settings-row">
          <span id="theme-label">Theme</span>
          <div className="segmented" role="group" aria-labelledby="theme-label">
            {THEMES.map(([value, label]) => (
              <button
                key={value}
                type="button"
                aria-pressed={pref === value}
                onClick={() => {
                  void setPref(value).then((ok) => {
                    setSaved(ok);
                    if (!ok) setSaveError("Could not save theme");
                  });
                }}
              >
                {label}
              </button>
            ))}
          </div>
        </div>
      </section>
    </div>
  );
}
