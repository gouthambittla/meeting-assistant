import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { clearMocks } from "@tauri-apps/api/mocks";
import { emit } from "@tauri-apps/api/event";
import { MemoryRouter, useLocation } from "react-router";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { AppRoutes } from "../app/routes";
import { mockIpc } from "../test/ipcMock";
import { sampleView } from "../test/fixtures";
import { ThemeProvider } from "../theme/ThemeProvider";

const status = {
  hasApiKey: false,
  calendarSource: "sample",
  msSignedIn: false,
  msAccount: null,
};

function Loc() {
  const l = useLocation();
  return <div data-testid="loc">{l.pathname + l.search}</div>;
}

function renderAt(path: string) {
  return render(
    <MemoryRouter initialEntries={[path]}>
      <AppRoutes />
      <Loc />
    </MemoryRouter>,
  );
}

/** Settings needs the theme context. */
function renderWithTheme(path: string) {
  window.matchMedia = ((q: string) => ({
    matches: false,
    media: q,
    addEventListener() {},
    removeEventListener() {},
  })) as unknown as typeof window.matchMedia;
  return render(
    <ThemeProvider>
      <MemoryRouter initialEntries={[path]}>
        <AppRoutes />
        <Loc />
      </MemoryRouter>
    </ThemeProvider>,
  );
}

/** The id Rust holds for a toast "Open" that arrived before the UI listened. */
let pending: string | null;

beforeEach(() => {
  pending = null;
  mockIpc(
    {
      get_status: () => status,
      list_meetings: () => sampleView(),
      take_pending_open_meeting: () => {
        const p = pending;
        pending = null;
        return p;
      },
      get_settings: () => ({
        reminderMinutes: 10,
        startWithWindows: false,
        theme: "system",
        claudeModel: "claude-opus-5-5",
        msClientId: null,
        msTenant: "organizations",
      }),
    },
    { shouldMockEvents: true },
  );
});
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
    renderAt("/live");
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

describe("open meeting from a toast", () => {
  const highlighted = (id: string) =>
    document.getElementById(`meeting-${id}`)?.getAttribute("data-highlighted");

  it("open-meeting while on /settings navigates to Home with the meeting highlighted", async () => {
    renderWithTheme("/settings");
    await screen.findByRole("heading", { name: "Settings" });
    // Rust stores the id and emits the event.
    pending = "sample-retro";
    await act(async () => {
      await emit("open-meeting", { id: "sample-retro" });
    });
    await waitFor(() =>
      expect(screen.getByTestId("loc")).toHaveTextContent("/?meeting=sample-retro"),
    );
    await waitFor(() => expect(highlighted("sample-retro")).toBe("true"));
    // The stored id was consumed, so nothing can re-open it later.
    expect(pending).toBeNull();
  });

  it("a pending id at startup opens Home with that meeting highlighted", async () => {
    pending = "sample-auth";
    renderWithTheme("/settings");
    await waitFor(() =>
      expect(screen.getByTestId("loc")).toHaveTextContent("/?meeting=sample-auth"),
    );
    await waitFor(() => expect(highlighted("sample-auth")).toBe("true"));
  });

  it("does not re-open a stale meeting on later Home visits", async () => {
    const user = userEvent.setup();
    renderWithTheme("/settings");
    await screen.findByRole("heading", { name: "Settings" });
    pending = "sample-retro";
    await act(async () => {
      await emit("open-meeting", { id: "sample-retro" });
    });
    await waitFor(() => expect(highlighted("sample-retro")).toBe("true"));

    await user.click(screen.getByRole("link", { name: /Settings/ }));
    await screen.findByRole("heading", { name: "Settings" });
    await user.click(screen.getByRole("link", { name: /Home/ }));
    await screen.findByTestId("next-up");
    expect(screen.getByTestId("loc")).toHaveTextContent(/^\/$/);
    expect(highlighted("sample-retro")).toBeNull();
  });
});
