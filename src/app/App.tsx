import { useEffect, useState } from "react";
import { BrowserRouter } from "react-router";
import { commands } from "../lib/ipc";
import { DataLocked } from "../pages/DataLocked";
import { AppRoutes } from "./routes";

export default function App() {
  const [locked, setLocked] = useState<boolean | null>(null);

  useEffect(() => {
    void commands.getStartupState().then((s) => setLocked(s.locked));
  }, []);

  if (locked === null) return null;
  if (locked) return <DataLocked />;
  return (
    <BrowserRouter>
      <AppRoutes />
    </BrowserRouter>
  );
}
