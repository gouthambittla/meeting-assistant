import { useEffect, useState } from "react";
import { BrowserRouter } from "react-router";
import { commands, type StartupState } from "../lib/ipc";
import { DataLocked } from "../pages/DataLocked";
import { AppRoutes } from "./routes";

export default function App() {
  const [startup, setStartup] = useState<StartupState | null>(null);

  useEffect(() => {
    void commands.getStartupState().then(setStartup);
  }, []);

  if (startup === null) return null;
  if (startup.locked) return <DataLocked reason={startup.reason} />;
  return (
    <BrowserRouter>
      <AppRoutes />
    </BrowserRouter>
  );
}
