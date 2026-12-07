/// <reference types="node" />
import { readFileSync } from "node:fs";
import { cleanup, render, screen, waitFor, act } from "@testing-library/react";
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { mockIpc } from "../test/ipcMock";
import type { Settings, ThemePref } from "../lib/ipc";
import { ThemeProvider, useTheme } from "./ThemeProvider";

type Listener = (e: { matches: boolean }) => void;
let systemDark = true;
let listeners: Listener[] = [];

function installMatchMedia() {
  vi.stubGlobal("matchMedia", (query: string) => ({
    get matches() {
      return query.includes("dark") && systemDark;
    },
    media: query,
    addEventListener: (_: string, l: Listener) => listeners.push(l),
    removeEventListener: (_: string, l: Listener) => {
      listeners = listeners.filter((x) => x !== l);
    },
  }));
}

const base: Settings = {
  reminderMinutes: 5,
  startWithWindows: false,
  theme: "system",
  claudeModel: "claude-opus-5-5",
  msClientId: null,
  msTenant: "common",
};

let saved: Settings[] = [];
function mockSettings(theme: ThemePref) {
  saved = [];
  mockIpc({
    get_settings: () => ({ ...base, theme }),
    save_settings: (a: { settings: Settings }) => {
      saved.push(a.settings);
      return a.settings;
    },
  }, { shouldMockEvents: true });
}

function Probe() {
  const { pref, resolved, setPref } = useTheme();
  return (
    <div>
      <span data-testid="pref">{pref}</span>
      <span data-testid="resolved">{resolved}</span>
      <button onClick={() => setPref("light")}>light</button>
    </div>
  );
}

const theme = () => document.documentElement.dataset.theme;

beforeEach(() => {
  systemDark = true;
  listeners = [];
  installMatchMedia();
});
afterEach(() => {
  cleanup();
  clearMocks();
  vi.unstubAllGlobals();
  delete document.documentElement.dataset.theme;
});

describe("ThemeProvider", () => {
  it("uses system dark", async () => {
    mockSettings("system");
    render(<ThemeProvider><Probe /></ThemeProvider>);
    await waitFor(() => expect(screen.getByTestId("pref")).toHaveTextContent("system"));
    expect(theme()).toBe("dark");
  });

  it("uses system light", async () => {
    systemDark = false;
    mockSettings("system");
    render(<ThemeProvider><Probe /></ThemeProvider>);
    await waitFor(() => expect(theme()).toBe("light"));
  });

  it("override wins", async () => {
    mockSettings("light");
    render(<ThemeProvider><Probe /></ThemeProvider>);
    // The attribute is set in a separate effect: wait for both together.
    await waitFor(() => {
      expect(screen.getByTestId("pref")).toHaveTextContent("light");
      expect(theme()).toBe("light");
    });
  });

  it("follows system change", async () => {
    mockSettings("system");
    render(<ThemeProvider><Probe /></ThemeProvider>);
    await waitFor(() => expect(theme()).toBe("dark"));
    act(() => {
      systemDark = false;
      listeners.forEach((l) => l({ matches: false }));
    });
    await waitFor(() => expect(theme()).toBe("light"));
  });

  it("setPref saves the whole settings with the new theme", async () => {
    mockSettings("system");
    render(<ThemeProvider><Probe /></ThemeProvider>);
    await waitFor(() => expect(screen.getByTestId("pref")).toHaveTextContent("system"));
    await act(async () => screen.getByText("light").click());
    await waitFor(() => {
      expect(saved).toEqual([{ ...base, theme: "light" }]);
      expect(theme()).toBe("light");
    });
  });
});

describe("tokens.css", () => {
  it("contains exact dark and light accent", () => {
    const css = readFileSync("src/theme/tokens.css", "utf8");
    const dark = css.slice(css.indexOf(':root[data-theme="dark"]'), css.indexOf(':root[data-theme="light"]'));
    const light = css.slice(css.indexOf(':root[data-theme="light"]'));
    expect(dark).toContain("--accent: #8B93FF");
    expect(light).toContain("--accent: #4F46E5");
  });
});
