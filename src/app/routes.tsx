import { Route, Routes } from "react-router";
import { Shell } from "../components/Shell";
import { Home } from "../pages/Home";
import { Placeholder } from "../pages/Placeholder";

// Settings is replaced by its own task.
function Settings() {
  return <h1 className="page-title">Settings</h1>;
}

const PLACEHOLDERS: Array<[path: string, title: string]> = [
  ["live", "Live meeting · coming in week 2"],
  ["reports", "Reports · coming in week 3"],
  ["ask", "Ask Claude · coming in week 3"],
  ["connectors", "Connectors · coming in week 4"],
  ["skills", "Skills · coming in week 5"],
  ["memory", "Memory · coming in week 5"],
];

export function AppRoutes() {
  return (
    <Routes>
      <Route element={<Shell />}>
        <Route index element={<Home />} />
        {PLACEHOLDERS.map(([path, title]) => (
          <Route key={path} path={path} element={<Placeholder title={title} />} />
        ))}
        <Route path="settings" element={<Settings />} />
      </Route>
    </Routes>
  );
}
