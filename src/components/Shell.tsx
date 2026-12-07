import { useCallback, useState } from "react";
import { Outlet, useNavigate } from "react-router";
import { useShortcuts } from "../app/useShortcuts";
import { CommandBar } from "./CommandBar";
import { Sidebar } from "./Sidebar";
import { TopBar } from "./TopBar";
import "./shell.css";

export function Shell() {
  const navigate = useNavigate();
  const [commandBarOpen, setCommandBarOpen] = useState(false);
  const openCommandBar = useCallback(() => setCommandBarOpen(true), []);
  useShortcuts({ onNavigate: (p) => void navigate(p), onOpenCommandBar: openCommandBar });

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
