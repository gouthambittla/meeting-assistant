import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { clearMocks } from "@tauri-apps/api/mocks";
import { MemoryRouter } from "react-router";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { AppRoutes } from "../app/routes";
import { mockIpc } from "../test/ipcMock";
import { sampleView } from "../test/fixtures";

const status = {
  hasApiKey: false,
  calendarSource: "sample",
  msSignedIn: false,
  msAccount: null,
};

function renderAt(path: string) {
  return render(
    <MemoryRouter initialEntries={[path]}>
      <AppRoutes />
    </MemoryRouter>,
  );
}

beforeEach(() =>
  mockIpc(
    {
      get_status: () => status,
      list_meetings: () => sampleView(),
      take_pending_open_meeting: () => null,
    },
    { shouldMockEvents: true },
  ),
);
afterEach(() => {
  cleanup();
  clearMocks();
});

describe("Sidebar", () => {
  it("shows all nav items with shortcuts", () => {
    renderAt("/");
    const nav = screen.getByRole("navigation", { name: "Main" });
    for (const name of [
      "Home",
      "Live meeting",
      "Reports",
      "Ask Claude",
      "Connectors",
      "Skills",
      "Memory",
      "Settings",
    ]) {
      expect(nav).toHaveTextContent(name);
    }
    expect(screen.getByText("WORKSPACE")).toBeInTheDocument();
    expect(screen.getByRole("link", { name: /Home/ })).toHaveTextContent("G H");
    expect(screen.getByRole("link", { name: /Live meeting/ })).toHaveTextContent("G L");
    expect(screen.getByRole("link", { name: /Reports/ })).toHaveTextContent("G R");
    expect(screen.getByRole("link", { name: /Ask Claude/ })).toHaveTextContent("/");
  });

  it("active item has aria-current=page", () => {
    renderAt("/reports");
    expect(screen.getByRole("link", { name: /Reports/ })).toHaveAttribute(
      "aria-current",
      "page",
    );
    expect(screen.getByRole("link", { name: /Home/ })).not.toHaveAttribute("aria-current");
  });
});

describe("shortcuts", () => {
  it("g then r navigates to reports, g then h home", async () => {
    const user = userEvent.setup();
    renderAt("/settings");
    await user.keyboard("gr");
    expect(await screen.findByText("Reports · coming in week 3")).toBeInTheDocument();
    await user.keyboard("gh");
    expect(await screen.findByRole("heading", { name: /^Good (morning|afternoon|evening), there$/ })).toBeInTheDocument();
  });
});

describe("TopBar", () => {
  it("has the search button with Ctrl K and a date", () => {
    renderAt("/");
    const btn = screen.getByRole("button", { name: /Search meetings or type a command/ });
    expect(btn).toHaveTextContent("Ctrl K");
    expect(screen.getByTestId("topbar-date").textContent).toMatch(/^\w{3}, \d{1,2} \w{3}$/);
  });
});

describe("placeholders", () => {
  it("shows the week text", () => {
    renderAt("/live");
    expect(screen.getByText("Live meeting · coming in week 2")).toBeInTheDocument();
  });
});

describe("StatusFooter", () => {
  it("shows sample calendar and no key", async () => {
    renderAt("/");
    expect(await screen.findByText("● calendar: sample")).toBeInTheDocument();
    expect(screen.getByText("claude: no key")).toBeInTheDocument();
  });

  it("shows the Microsoft account and claude ready", async () => {
    mockIpc(
      {
        get_status: () => ({
          hasApiKey: true,
          calendarSource: "microsoft",
          msSignedIn: true,
          msAccount: "ada@contoso.com",
        }),
      },
      { shouldMockEvents: true },
    );
    renderAt("/");
    await waitFor(() =>
      expect(screen.getByText("● m365 · ada@contoso.com")).toBeInTheDocument(),
    );
    expect(screen.getByText("claude ready")).toBeInTheDocument();
  });
});
