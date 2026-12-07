import { NavLink } from "react-router";
import { StatusFooter } from "./StatusFooter";

interface Item {
  to: string;
  label: string;
  keys?: string;
}

const MAIN: Item[] = [
  { to: "/", label: "Home", keys: "G H" },
  { to: "/live", label: "Live meeting", keys: "G L" },
  { to: "/reports", label: "Reports", keys: "G R" },
  { to: "/ask", label: "Ask Claude", keys: "/" },
];
const WORKSPACE: Item[] = [
  { to: "/connectors", label: "Connectors" },
  { to: "/skills", label: "Skills" },
  { to: "/memory", label: "Memory" },
  { to: "/settings", label: "Settings" },
];

function NavItem({ to, label, keys }: Item) {
  return (
    <NavLink to={to} end={to === "/"} className="nav-item">
      <span>{label}</span>
      {keys && <kbd>{keys}</kbd>}
    </NavLink>
  );
}

export function Sidebar() {
  return (
    <aside className="sidebar">
      <div className="brand">
        <span className="logo" aria-hidden="true">
          M
        </span>
        <span className="brand-name">Meeting Assistant</span>
      </div>
      <nav aria-label="Main">
        {MAIN.map((i) => (
          <NavItem key={i.to} {...i} />
        ))}
        <h2 className="nav-heading">WORKSPACE</h2>
        {WORKSPACE.map((i) => (
          <NavItem key={i.to} {...i} />
        ))}
      </nav>
      <StatusFooter />
    </aside>
  );
}
