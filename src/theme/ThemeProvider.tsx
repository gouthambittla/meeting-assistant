import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useState,
  type ReactNode,
} from "react";
import { commands, events, type Settings, type ThemePref } from "../lib/ipc";
import { safe } from "../lib/ipc/useMeetings";

type Resolved = "dark" | "light";

interface ThemeContextValue {
  pref: ThemePref;
  resolved: Resolved;
  /** Resolves true when the preference was saved. */
  setPref(p: ThemePref): Promise<boolean>;
}

const ThemeContext = createContext<ThemeContextValue | null>(null);

const DARK_QUERY = "(prefers-color-scheme: dark)";

export function ThemeProvider({ children }: { children: ReactNode }) {
  const [settings, setSettings] = useState<Settings | null>(null);
  const [systemDark, setSystemDark] = useState(
    () => window.matchMedia(DARK_QUERY).matches,
  );

  useEffect(() => {
    const mq = window.matchMedia(DARK_QUERY);
    const onChange = (e: { matches: boolean }) => setSystemDark(e.matches);
    mq.addEventListener("change", onChange);
    return () => mq.removeEventListener("change", onChange);
  }, []);

  useEffect(() => {
    let cancelled = false;
    let unlisten: (() => void) | undefined;
    void commands.getSettings().then((r) => {
      if (!cancelled && r.status === "ok") setSettings(r.data);
    });
    void events.settingsChanged
      .listen((e) => setSettings(e.payload))
      .then((u) => {
        if (cancelled) safe(u);
        else unlisten = u;
      });
    return () => {
      cancelled = true;
      if (unlisten) safe(unlisten);
    };
  }, []);

  const pref: ThemePref = settings?.theme ?? "system";
  const resolved: Resolved =
    pref === "system" ? (systemDark ? "dark" : "light") : pref;

  useEffect(() => {
    document.documentElement.dataset.theme = resolved;
  }, [resolved]);

  const setPref = useCallback(async (p: ThemePref) => {
    const current = await commands.getSettings();
    if (current.status !== "ok") return false;
    const saved = await commands.saveSettings({ ...current.data, theme: p });
    if (saved.status !== "ok") return false;
    setSettings(saved.data);
    return true;
  }, []);

  const value = useMemo(
    () => ({ pref, resolved, setPref }),
    [pref, resolved, setPref],
  );
  return <ThemeContext.Provider value={value}>{children}</ThemeContext.Provider>;
}

export function useTheme(): ThemeContextValue {
  const ctx = useContext(ThemeContext);
  if (!ctx) throw new Error("useTheme must be used inside ThemeProvider");
  return ctx;
}
