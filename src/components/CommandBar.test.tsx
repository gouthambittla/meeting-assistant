import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { clearMocks } from "@tauri-apps/api/mocks";
import { useState } from "react";
import { MemoryRouter, useLocation } from "react-router";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { mockIpc } from "../test/ipcMock";
import { NOW, sampleView } from "../test/fixtures";
import { ThemeProvider } from "../theme/ThemeProvider";
import { CommandBar } from "./CommandBar";

const failing: Record<string, unknown> = {};
const calls: Array<{ cmd: string; args: unknown }> = [];

function Where() {
  const l = useLocation();
  return <div data-testid="where">{l.pathname + l.search}</div>;
}

function Harness({ startOpen = true }: { startOpen?: boolean }) {
  const [open, setOpen] = useState(startOpen);
  return (
    <MemoryRouter>
      <ThemeProvider>
        <button type="button" onClick={() => setOpen(true)}>
          trigger
        </button>
        <CommandBar open={open} onOpenChange={setOpen} />
        <Where />
      </ThemeProvider>
    </MemoryRouter>
  );
}

const settings = { theme: "dark" };

beforeEach(() => {
  calls.length = 0;
  for (const k of Object.keys(failing)) delete failing[k];
  vi.useFakeTimers({ toFake: ["Date"] });
  vi.setSystemTime(NOW);
  window.matchMedia = ((q: string) => ({
    matches: false,
    media: q,
    addEventListener() {},
    removeEventListener() {},
  })) as unknown as typeof window.matchMedia;
  const rec = (cmd: string, v: unknown) => (args: unknown) => {
    calls.push({ cmd, args });
    if (failing[cmd]) throw failing[cmd];
    return v;
  };
  mockIpc(
    {
      list_meetings: () => sampleView(),
      get_settings: () => settings,
      save_settings: (a: { settings: unknown }) => {
        calls.push({ cmd: "save_settings", args: a });
        return a.settings;
      },
      join_meeting: rec("join_meeting", "teams"),
      refresh_calendar: rec("refresh_calendar", sampleView()),
    },
    { shouldMockEvents: true },
  );
});
afterEach(() => {
  cleanup();
  clearMocks();
  vi.useRealTimers();
});

describe("CommandBar", () => {
  it("opens and focuses input", async () => {
    render(<Harness />);
    const dialog = await screen.findByRole("dialog", { name: "Command bar" });
    expect(dialog).toBeInTheDocument();
    expect(
      screen.getByPlaceholderText("Search meetings or type a command"),
    ).toHaveFocus();
  });

  it("typing filters meetings", async () => {
    const user = userEvent.setup();
    render(<Harness />);
    await screen.findByText("Sprint Planning");
    await user.type(screen.getByRole("combobox"), "sprint");
    expect(screen.getByText("Sprint Planning")).toBeInTheDocument();
    expect(screen.getByText("Sprint Retro")).toBeInTheDocument();
    expect(screen.queryByText("Daily Standup")).not.toBeInTheDocument();
  });

  it("enter on meeting navigates to ?meeting=id", async () => {
    const user = userEvent.setup();
    render(<Harness />);
    await screen.findByText("Sprint Retro");
    await user.type(screen.getByRole("combobox"), "retro");
    await user.keyboard("{Enter}");
    expect(screen.getByTestId("where")).toHaveTextContent(
      "/?meeting=sample-retro",
    );
  });

  it("join next meeting calls join_meeting with sample-planning", async () => {
    const user = userEvent.setup();
    render(<Harness />);
    await screen.findByText("Sprint Planning");
    await user.click(screen.getByText("Join next meeting"));
    await waitFor(() =>
      expect(calls).toContainEqual({
        cmd: "join_meeting",
        args: { id: "sample-planning" },
      }),
    );
  });

  it("toggle theme calls setPref", async () => {
    const user = userEvent.setup();
    render(<Harness />);
    await user.click(await screen.findByText("Switch to light theme"));
    await waitFor(() =>
      expect(calls).toContainEqual({
        cmd: "save_settings",
        args: { settings: { theme: "light" } },
      }),
    );
  });

  it("refresh calls refresh_calendar", async () => {
    const user = userEvent.setup();
    render(<Harness />);
    await user.click(await screen.findByText("Refresh calendar"));
    await waitFor(() =>
      expect(calls.some((c) => c.cmd === "refresh_calendar")).toBe(true),
    );
  });

  it("join failure shows error and keeps bar open", async () => {
    const user = userEvent.setup();
    failing.join_meeting = { kind: "join", message: "No Teams link" };
    render(<Harness />);
    await user.click(await screen.findByText("Join next meeting"));
    expect(await screen.findByRole("alert")).toHaveTextContent("No Teams link");
    expect(
      screen.getByRole("dialog", { name: "Command bar" }),
    ).toBeInTheDocument();
  });

  it("refresh failure shows error", async () => {
    const user = userEvent.setup();
    failing.refresh_calendar = { kind: "calendar", message: "Graph is down" };
    render(<Harness />);
    await user.click(await screen.findByText("Refresh calendar"));
    expect(await screen.findByRole("alert")).toHaveTextContent("Graph is down");
    expect(
      screen.getByRole("dialog", { name: "Command bar" }),
    ).toBeInTheDocument();
  });

  it("escape closes and restores focus", async () => {
    const user = userEvent.setup();
    render(<Harness startOpen={false} />);
    const trigger = screen.getByRole("button", { name: "trigger" });
    await user.click(trigger);
    await screen.findByRole("dialog", { name: "Command bar" });
    await user.keyboard("{Escape}");
    await waitFor(() =>
      expect(screen.queryByRole("dialog")).not.toBeInTheDocument(),
    );
    expect(trigger).toHaveFocus();
  });

  it("arrow keys move selection", async () => {
    const user = userEvent.setup();
    render(<Harness />);
    await screen.findByText("Sprint Planning");
    const selected = () =>
      screen
        .getAllByRole("option")
        .findIndex((o) => o.getAttribute("aria-selected") === "true");
    expect(selected()).toBe(0);
    await user.keyboard("{ArrowDown}");
    expect(selected()).toBe(1);
    await user.keyboard("{ArrowUp}");
    expect(selected()).toBe(0);
  });
});
