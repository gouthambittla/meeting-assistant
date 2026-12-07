import { useEffect, useRef } from "react";

export interface ShortcutHandlers {
  onNavigate(path: string): void;
  onOpenCommandBar(): void;
}

const G_TARGETS: Record<string, string> = { h: "/", l: "/live", r: "/reports" };
const G_WINDOW_MS = 1000;

function isTyping(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  const tag = target.tagName;
  return (
    tag === "INPUT" ||
    tag === "TEXTAREA" ||
    tag === "SELECT" ||
    target.isContentEditable ||
    target.contentEditable === "true"
  );
}

/** Ctrl K, `/` (Ask Claude) and `g` then `h|l|r` (go to Home, Live, Reports). */
export function useShortcuts(handlers: ShortcutHandlers): void {
  const ref = useRef(handlers);
  useEffect(() => {
    ref.current = handlers;
  });

  useEffect(() => {
    let gAt: number | null = null;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.ctrlKey && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "k") {
        e.preventDefault();
        ref.current.onOpenCommandBar();
        return;
      }
      if (e.ctrlKey || e.metaKey || e.altKey || isTyping(e.target)) return;
      const key = e.key.toLowerCase();
      if (gAt !== null && Date.now() - gAt <= G_WINDOW_MS && G_TARGETS[key]) {
        gAt = null;
        e.preventDefault();
        ref.current.onNavigate(G_TARGETS[key]);
        return;
      }
      gAt = key === "g" ? Date.now() : null;
      if (e.key === "/") {
        e.preventDefault();
        ref.current.onNavigate("/ask");
      }
    };
    document.addEventListener("keydown", onKeyDown);
    return () => document.removeEventListener("keydown", onKeyDown);
  }, []);
}
