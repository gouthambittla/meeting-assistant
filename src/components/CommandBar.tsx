import { Command } from "cmdk";
import { useEffect, useMemo, useRef, useState } from "react";
import { useNavigate } from "react-router";
import { commands, useMeetings } from "../lib/ipc";
import type { CachedMeeting } from "../lib/ipc";
import { formatTime, groupMeetings, runtimeTimeZone } from "../lib/meetings";
import { useTheme } from "../theme/ThemeProvider";
import "./commandBar.css";

interface Props {
  open: boolean;
  onOpenChange(open: boolean): void;
}

const NAV: Array<[label: string, path: string]> = [
  ["Go to Home", "/"],
  ["Go to Live meeting", "/live"],
  ["Go to Reports", "/reports"],
  ["Go to Ask Claude", "/ask"],
  ["Go to Connectors", "/connectors"],
  ["Go to Skills", "/skills"],
  ["Go to Memory", "/memory"],
  ["Go to Settings", "/settings"],
];

/** Plain substring match on the item's value and keywords. */
function filter(value: string, search: string, keywords?: string[]): number {
  const hay = [value, ...(keywords ?? [])].join(" ").toLowerCase();
  return hay.includes(search.trim().toLowerCase()) ? 1 : 0;
}

export function CommandBar({ open, onOpenChange }: Props) {
  // While closed, track the focused element so it can be restored on close.
  const trigger = useRef<HTMLElement | null>(null);
  useEffect(() => {
    if (open) return;
    const onFocusIn = (e: FocusEvent) => {
      trigger.current = e.target as HTMLElement;
    };
    document.addEventListener("focusin", onFocusIn);
    return () => {
      document.removeEventListener("focusin", onFocusIn);
      // Runs as the bar opens (or unmounts); restoring happens in the effect below.
    };
  }, [open]);
  const wasOpen = useRef(false);
  useEffect(() => {
    if (wasOpen.current && !open) {
      // Run after the dialog's own focus handling has settled.
      const t = setTimeout(() => trigger.current?.focus(), 0);
      return () => clearTimeout(t);
    }
    wasOpen.current = open;
  }, [open]);

  return (
    <Command.Dialog
      open={open}
      onOpenChange={onOpenChange}
      label="Command bar"
      filter={filter}
      className="cmdk-dialog"
      overlayClassName="cmdk-overlay"
      contentClassName="cmdk-content"
    >
      {/* Mounted only while open, so data hooks run on demand. */}
      <Body close={() => onOpenChange(false)} />
    </Command.Dialog>
  );
}

function Body({ close }: { close(): void }) {
  const navigate = useNavigate();
  const { resolved, setPref } = useTheme();
  const { view, loading, refresh } = useMeetings();
  const tz = runtimeTimeZone();

  const { meetings, nextUp } = useMemo(() => {
    const g = groupMeetings(view?.meetings ?? [], new Date(), tz);
    const list: CachedMeeting[] = [
      ...g.today,
      ...g.upcoming.flatMap((d) => d.meetings),
    ];
    return { meetings: list.filter((m) => !m.isCancelled), nextUp: g.nextUp };
  }, [view, tz]);

  const [actionError, setActionError] = useState<string | null>(null);

  /** Async actions return an error message or null: close on success, else show it. */
  const runAsync = (fn: () => Promise<string | null>) => async () => {
    setActionError(null);
    try {
      const message = await fn();
      if (message === null) close();
      else setActionError(message);
    } catch (e) {
      setActionError(e instanceof Error ? e.message : String(e));
    }
  };

  const run = (fn: () => unknown) => () => {
    close();
    void fn();
  };
  const joinable = nextUp?.joinUrl ? nextUp : null;
  const otherTheme = resolved === "dark" ? "light" : "dark";

  return (
    <>
      <Command.Input
        placeholder="Search meetings or type a command"
        autoFocus
      />
      {actionError && (
        <div role="alert" className="cmdk-error">
          {actionError}
        </div>
      )}
      {/* Rendered once data settles so the first item is the initial selection. */}
      {!loading && (
        <Command.List>
          <Command.Empty>No results</Command.Empty>
          {meetings.length > 0 && (
            <Command.Group heading="Meetings">
              {meetings.map((m) => (
                <Command.Item
                  key={m.id}
                  value={`meeting ${m.id}`}
                  keywords={[m.title, m.organizer ?? ""]}
                  onSelect={run(() =>
                    navigate(`/?meeting=${encodeURIComponent(m.id)}`),
                  )}
                >
                  <span>{m.title}</span>
                  <span className="cmdk-time">
                    {m.isAllDay ? "All day" : formatTime(m.start, tz)}
                  </span>
                </Command.Item>
              ))}
            </Command.Group>
          )}
          <Command.Group heading="Commands">
            {NAV.map(([label, path]) => (
              <Command.Item
                key={path}
                value={label}
                onSelect={run(() => navigate(path))}
              >
                {label}
              </Command.Item>
            ))}
            {joinable && (
              <Command.Item
                value="Join next meeting"
                onSelect={runAsync(async () => {
                  const r = await commands.joinMeeting(joinable.id);
                  return r.status === "error" ? r.error.message : null;
                })}
              >
                Join next meeting
              </Command.Item>
            )}
            <Command.Item
              value="Refresh calendar"
              onSelect={runAsync(
                async () => (await refresh())?.message ?? null,
              )}
            >
              Refresh calendar
            </Command.Item>
            <Command.Item
              value={`Switch to ${otherTheme} theme`}
              onSelect={run(() => setPref(otherTheme))}
            >
              Switch to {otherTheme} theme
            </Command.Item>
            <Command.Item
              value="Open settings"
              onSelect={run(() => navigate("/settings"))}
            >
              Open settings
            </Command.Item>
          </Command.Group>
        </Command.List>
      )}
    </>
  );
}
