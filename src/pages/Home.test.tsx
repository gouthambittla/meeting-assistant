import { act, cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { clearMocks } from "@tauri-apps/api/mocks";
import { emit } from "@tauri-apps/api/event";
import { MemoryRouter, useLocation } from "react-router";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { mockIpc } from "../test/ipcMock";
import { NOW, TZ, sampleMeetings, sampleView } from "../test/fixtures";
import type { MeetingsView } from "../lib/ipc";
import { Home } from "./Home";

let view: MeetingsView;
let pending: string | null;
let joined: string[];
let taken: number;

function Loc() {
  return <div data-testid="loc">{useLocation().search}</div>;
}

function renderHome(path = "/") {
  return render(
    <MemoryRouter initialEntries={[path]}>
      <Home timeZone={TZ} />
      <Loc />
    </MemoryRouter>,
  );
}

beforeEach(() => {
  vi.useFakeTimers({ toFake: ["Date"] });
  vi.setSystemTime(NOW);
  view = sampleView({ userFirstName: "Ada" });
  pending = null;
  joined = [];
  taken = 0;
  window.HTMLElement.prototype.scrollIntoView = vi.fn();
  mockIpc(
    {
      list_meetings: () => view,
      refresh_calendar: () => view,
      join_meeting: (a: { id: string }) => {
        joined.push(a.id);
        return "teamsApp";
      },
      take_pending_open_meeting: () => {
        taken++;
        const p = pending;
        pending = null;
        return p;
      },
    },
    { shouldMockEvents: true },
  );
});
afterEach(() => {
  cleanup();
  clearMocks();
  vi.useRealTimers();
});

const ID: Record<string, string> = {
  "Auth migration sync": "sample-auth",
  "Sprint Retro": "sample-retro",
  "1:1 with Priya": "sample-1on1",
};
const head = (id: string) =>
  document.querySelector<HTMLElement>(`#meeting-${id} .meeting-head`)!;
const row = (title: string) => head(ID[title]);

describe("Home", () => {
  it("renders greeting, summary and sample badge", async () => {
    renderHome();
    expect(await screen.findByRole("heading", { name: "Good morning, Ada" })).toBeInTheDocument();
    expect(screen.getByText("3 meetings left today")).toBeInTheDocument();
    expect(screen.getByText("Sample data")).toBeInTheDocument();
    expect(screen.getByText("Next up · in 10 min")).toBeInTheDocument();
    expect(screen.getByText("Tomorrow")).toBeInTheDocument();
  });

  it("join button calls join_meeting with id", async () => {
    const user = userEvent.setup();
    renderHome();
    const card = await screen.findByTestId("next-up");
    await user.click(within(card).getByRole("button", { name: /Join/ }));
    await waitFor(() => expect(joined).toEqual(["sample-planning"]));
  });

  it("no join button for 1:1", async () => {
    const user = userEvent.setup();
    renderHome();
    await screen.findByTestId("next-up");
    await user.click(row("1:1 with Priya"));
    const li = document.getElementById("meeting-sample-1on1")!;
    expect(within(li).getByText(/Room 4B/)).toBeInTheDocument();
    expect(within(li).queryByRole("button", { name: /Join/ })).toBeNull();
  });

  it("clicking row expands and sets ?meeting", async () => {
    const user = userEvent.setup();
    renderHome();
    await screen.findByTestId("next-up");
    await user.click(row("Auth migration sync"));
    expect(screen.getByTestId("loc")).toHaveTextContent("?meeting=sample-auth");
    expect(row("Auth migration sync")).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByText(/Sam Rivera/)).toBeInTheDocument();
    await user.click(row("Auth migration sync"));
    expect(row("Auth migration sync")).toHaveAttribute("aria-expanded", "false");
    expect(screen.getByTestId("loc")).toHaveTextContent("");
  });

  it("?meeting=sample-auth highlights and expands that row", async () => {
    renderHome("/?meeting=sample-auth");
    await screen.findByTestId("next-up");
    const r = row("Auth migration sync");
    expect(r).toHaveAttribute("aria-expanded", "true");
    const li = document.getElementById("meeting-sample-auth")!;
    expect(li).toHaveAttribute("data-highlighted", "true");
    await waitFor(() =>
      expect(window.HTMLElement.prototype.scrollIntoView).toHaveBeenCalled(),
    );
  });

  it("does not scroll again when meetings-updated arrives", async () => {
    renderHome("/?meeting=sample-auth");
    await waitFor(() =>
      expect(window.HTMLElement.prototype.scrollIntoView).toHaveBeenCalled(),
    );
    vi.mocked(window.HTMLElement.prototype.scrollIntoView).mockClear();
    await act(async () => {
      await emit("meetings-updated", { ...view, fetchedAt: "2026-12-07T05:31:00Z" });
    });
    expect(window.HTMLElement.prototype.scrollIntoView).not.toHaveBeenCalled();
  });

  it("pending open meeting from a cold start opens that row", async () => {
    pending = "sample-auth";
    renderHome();
    await waitFor(() =>
      expect(row("Auth migration sync")).toHaveAttribute("aria-expanded", "true"),
    );
    expect(document.getElementById("meeting-sample-auth")).toHaveAttribute(
      "data-highlighted",
      "true",
    );
  });

  it("open-meeting event highlights row and clears pending", async () => {
    renderHome();
    await screen.findByTestId("next-up");
    const before = taken;
    await act(async () => {
      await emit("open-meeting", { id: "sample-retro" });
    });
    await waitFor(() =>
      expect(document.getElementById("meeting-sample-retro")).toHaveAttribute(
        "data-highlighted",
        "true",
      ),
    );
    expect(row("Sprint Retro")).toHaveAttribute("aria-expanded", "true");
    expect(taken).toBeGreaterThan(before);
  });

  it("meetings-updated event re-renders", async () => {
    renderHome();
    await screen.findByTestId("next-up");
    const next: MeetingsView = {
      ...view,
      meetings: sampleMeetings.map((m) =>
        m.id === "sample-auth" ? { ...m, title: "Auth sync moved" } : m,
      ),
    };
    await act(async () => {
      await emit("meetings-updated", next);
    });
    expect(await screen.findByRole("button", { name: /Auth sync moved/ })).toBeInTheDocument();
  });

  it("shows stale banner on refresh error", async () => {
    view = sampleView({
      fetchedAt: "2026-12-07T05:25:00Z",
      refreshError: { kind: "calendar", message: "offline" },
    });
    renderHome();
    expect(await screen.findByText("Couldn't refresh · showing 10:55")).toBeInTheDocument();
    expect(screen.queryByRole("link", { name: "Sign in again" })).toBeNull();
  });

  it("auth error shows Sign in again link", async () => {
    view = sampleView({ refreshError: { kind: "authRequired", message: "expired" } });
    renderHome();
    const link = await screen.findByRole("link", { name: "Sign in again" });
    expect(link).toHaveAttribute("href", "/settings");
  });

  it("empty state", async () => {
    view = sampleView({ meetings: [] });
    renderHome();
    expect(await screen.findByText("No meetings in the next 7 days")).toBeInTheDocument();
  });

  it("shows a loading skeleton first", () => {
    renderHome();
    expect(screen.getByLabelText("Loading meetings")).toBeInTheDocument();
  });
});
