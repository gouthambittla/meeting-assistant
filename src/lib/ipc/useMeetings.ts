import { useCallback, useEffect, useState } from "react";
import { commands, events } from "./bindings";
import type { AppError, MeetingsView } from "./bindings";

/** Unlisten can throw once the IPC bridge is torn down (tests, window close). */
export function safe(u: () => unknown): void {
  try {
    // Tauri's unlisten may be async, so a failure can arrive as a rejection.
    void Promise.resolve(u()).catch(() => {});
  } catch {
    /* bridge already gone */
  }
}

function toAppError(e: unknown): AppError {
  return { kind: "calendar", message: e instanceof Error ? e.message : String(e) };
}

/**
 * Loads the cached meetings, follows `meetings-updated`, and exposes `refresh`.
 * `view` is null until the first load finishes; `error` is set if loading failed.
 */
export function useMeetings() {
  const [view, setView] = useState<MeetingsView | null>(null);
  const [error, setError] = useState<AppError | null>(null);
  const [refreshing, setRefreshing] = useState(false);

  useEffect(() => {
    let cancelled = false;
    const unlisteners: Array<() => void> = [];
    void events.meetingsUpdated.listen((e) => setView(e.payload)).then((u) => {
      if (cancelled) safe(u);
      else unlisteners.push(u);
    });
    commands
      .listMeetings()
      .then((r) => {
        if (cancelled) return;
        if (r.status === "ok") setView(r.data);
        else setError(r.error);
      })
      .catch((e: unknown) => {
        if (!cancelled) setError(toAppError(e));
      });
    return () => {
      cancelled = true;
      unlisteners.forEach(safe);
    };
  }, []);

  const refresh = useCallback(async (): Promise<AppError | null> => {
    setRefreshing(true);
    try {
      const r = await commands.refreshCalendar();
      if (r.status === "ok") {
        setView(r.data);
        setError(null);
        return null;
      }
      setError(r.error);
      return r.error;
    } catch (e) {
      const err = toAppError(e);
      setError(err);
      return err;
    } finally {
      setRefreshing(false);
    }
  }, []);

  return { view, error, loading: view === null && error === null, refreshing, refresh };
}
