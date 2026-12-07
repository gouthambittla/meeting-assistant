import { useCallback, useEffect, useRef, useState } from "react";
import { Outlet, useNavigate } from "react-router";
import { useShortcuts } from "../app/useShortcuts";
import { commands, events } from "../lib/ipc";
import { safe } from "../lib/ipc/useMeetings";
import { CommandBar } from "./CommandBar";
import { Sidebar } from "./Sidebar";
import { TopBar } from "./TopBar";
import "./shell.css";

/**
 * Opens meetings asked for from outside the page (a toast's Open, a failed
 * Join): on mount it takes the id Rust stored before the UI was listening, then
 * follows `open-meeting`. Shell is always mounted, so this works on any page;
 * Home only reacts to `?meeting=`.
 */
function useOpenMeetingRequests() {
  const navigate = useNavigate();
  // `navigate` changes identity with the location; keep the subscriptions stable.
  const navigateRef = useRef(navigate);
  useEffect(() => {
    navigateRef.current = navigate;
  }, [navigate]);

  useEffect(() => {
    const open = (id: string) =>
      void navigateRef.current(`/?meeting=${encodeURIComponent(id)}`);
    let cancelled = false;
    let unlisten: (() => void) | null = null;
    // Taking the id consumes it, so act on it even if this effect was already
    // cleaned up (StrictMode runs it twice); otherwise it would be lost.
    void commands
      .takePendingOpenMeeting()
      .then((id) => {
        if (id) open(id);
      })
      .catch(() => {});
    void events.openMeeting
      .listen((e) => {
        open(e.payload.id);
        // Rust also stored the id for a cold start; clear it so it is not
        // taken again later.
        void commands.takePendingOpenMeeting().catch(() => {});
      })
      .then((u) => {
        if (cancelled) safe(u);
        else unlisten = u;
      });
    return () => {
      cancelled = true;
      if (unlisten) safe(unlisten);
    };
  }, []);
}

export function Shell() {
  const navigate = useNavigate();
  const [commandBarOpen, setCommandBarOpen] = useState(false);
  const openCommandBar = useCallback(() => setCommandBarOpen(true), []);
  useShortcuts({ onNavigate: (p) => void navigate(p), onOpenCommandBar: openCommandBar });
  useOpenMeetingRequests();

  return (
    <div className="shell">
      <Sidebar />
      <div className="main">
        <TopBar onOpenCommandBar={openCommandBar} />
        <main className="content">
          <Outlet />
        </main>
      </div>
      <CommandBar open={commandBarOpen} onOpenChange={setCommandBarOpen} />
    </div>
  );
}
