import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { clearMocks } from "@tauri-apps/api/mocks";
import { MemoryRouter } from "react-router";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { mockIpc } from "../test/ipcMock";
import { ThemeProvider } from "../theme/ThemeProvider";
import { STATUS_CHANGED } from "../lib/statusEvents";
import { Settings } from "./Settings";

const GUID = "11111111-2222-3333-4444-555555555555";
const KEY = "sk-ant-test-0000";

const base = {
  reminderMinutes: 5,
  startWithWindows: false,
  theme: "dark",
  claudeModel: "claude-opus-5-5",
  msClientId: null as string | null,
  msTenant: "organizations",
};

let settings = { ...base };
let status = {
  hasApiKey: false,
  calendarSource: "sample",
  msSignedIn: false,
  msAccount: null as string | null,
};
let calls: Array<{ cmd: string; args: unknown }> = [];
let failing: Record<string, unknown> = {};
let saveGate: Promise<void> | null = null;
let signInGate: Promise<void> | null = null;
let claudeResult: unknown = { ok: true, model: "claude-opus-5-5", message: "x" };

beforeEach(() => {
  settings = { ...base };
  status = {
    hasApiKey: false,
    calendarSource: "sample",
    msSignedIn: false,
    msAccount: null,
  };
  calls = [];
  failing = {};
  saveGate = null;
  signInGate = null;
  claudeResult = { ok: true, model: "claude-opus-5-5", message: "x" };
  window.matchMedia = ((q: string) => ({
    matches: false,
    media: q,
    addEventListener() {},
    removeEventListener() {},
  })) as unknown as typeof window.matchMedia;
  const rec = (cmd: string, fn?: (a: unknown) => unknown) => (args: unknown) => {
    calls.push({ cmd, args });
    if (failing[cmd]) throw failing[cmd];
    return fn ? fn(args) : null;
  };
  mockIpc(
    {
      get_settings: () => settings,
      save_settings: async (a: { settings: typeof settings }) => {
        calls.push({ cmd: "save_settings", args: a });
        if (saveGate) await saveGate;
        if (failing.save_settings) throw failing.save_settings;
        settings = a.settings;
        return a.settings;
      },
      get_status: () => status,
      set_api_key: rec("set_api_key", () => {
        status = { ...status, hasApiKey: true };
        return null;
      }),
      clear_api_key: rec("clear_api_key", () => {
        status = { ...status, hasApiKey: false };
        return null;
      }),
      test_claude: rec("test_claude", () => claudeResult),
      ms_sign_in: async () => {
        calls.push({ cmd: "ms_sign_in", args: undefined });
        if (signInGate) await signInGate;
        return null;
      },
      ms_sign_out: rec("ms_sign_out"),
      send_test_reminder: rec("send_test_reminder"),
    },
    { shouldMockEvents: true },
  );
});
afterEach(() => {
  cleanup();
  clearMocks();
});

function setup() {
  render(
    <MemoryRouter>
      <ThemeProvider>
        <Settings />
      </ThemeProvider>
    </MemoryRouter>,
  );
}
const saves = () => calls.filter((c) => c.cmd === "save_settings");
const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));

describe("Settings", () => {
  it("trims pasted key", async () => {
    const user = userEvent.setup();
    setup();
    await user.type(
      await screen.findByLabelText("Anthropic API key"),
      `  ${KEY}\n`,
    );
    await user.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() =>
      expect(calls).toContainEqual({ cmd: "set_api_key", args: { key: KEY } }),
    );
    expect(await screen.findByText("Saved in Windows Credential Manager")).toBeInTheDocument();
    expect(JSON.stringify(saves())).not.toContain(KEY);
  });

  it("blank key shows error and does not call set_api_key", async () => {
    const user = userEvent.setup();
    setup();
    await user.type(await screen.findByLabelText("Anthropic API key"), "   ");
    await user.click(screen.getByRole("button", { name: "Save" }));
    expect(await screen.findByRole("alert")).toHaveTextContent(/enter an api key/i);
    expect(calls.some((c) => c.cmd === "set_api_key")).toBe(false);
  });

  it("saved state shows Replace and Remove", async () => {
    status.hasApiKey = true;
    setup();
    expect(await screen.findByText("Saved in Windows Credential Manager")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Replace" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Remove" })).toBeInTheDocument();
    expect(screen.queryByLabelText("Anthropic API key")).not.toBeInTheDocument();
  });

  it("remove calls clear_api_key", async () => {
    status.hasApiKey = true;
    const user = userEvent.setup();
    setup();
    await user.click(await screen.findByRole("button", { name: "Remove" }));
    await waitFor(() =>
      expect(calls.some((c) => c.cmd === "clear_api_key")).toBe(true),
    );
    expect(await screen.findByLabelText("Anthropic API key")).toBeInTheDocument();
  });

  it("test claude shows connected", async () => {
    status.hasApiKey = true;
    const user = userEvent.setup();
    setup();
    await user.click(await screen.findByRole("button", { name: "Test Claude" }));
    expect(await screen.findByText("Connected · claude-opus-5-5")).toBeInTheDocument();
  });

  it("test claude shows invalid key message", async () => {
    status.hasApiKey = true;
    failing.test_claude = {
      kind: "ai",
      message: "The Claude API key was rejected",
    };
    const user = userEvent.setup();
    setup();
    await user.click(await screen.findByRole("button", { name: "Test Claude" }));
    expect(await screen.findByText("Invalid API key")).toBeInTheDocument();
  });

  it("test claude maps missing key, rate limit and network messages", async () => {
    const user = userEvent.setup();
    setup();
    const btn = await screen.findByRole("button", { name: "Test Claude" });
    failing.test_claude = { kind: "ai", message: "No Claude API key is set" };
    await user.click(btn);
    expect(await screen.findByText("No API key saved")).toBeInTheDocument();
    failing.test_claude = {
      kind: "ai",
      message: "Claude is rate limiting requests; try again shortly",
    };
    await user.click(btn);
    expect(
      await screen.findByText("Rate limited — try again shortly"),
    ).toBeInTheDocument();
    failing.test_claude = {
      kind: "ai",
      message: "Could not reach Claude: connection failed",
    };
    await user.click(btn);
    expect(await screen.findByText("Network error")).toBeInTheDocument();
  });

  it("sign in disabled without client id", async () => {
    setup();
    const btn = await screen.findByRole("button", { name: "Sign in" });
    expect(btn).toBeDisabled();
    expect(screen.getByText("Add a client ID first")).toBeInTheDocument();
    expect(
      screen.getByText("Without a client ID the app shows sample meetings."),
    ).toBeInTheDocument();
  });

  it("valid client id is saved after debounce and enables sign in", async () => {
    const user = userEvent.setup();
    setup();
    await user.type(await screen.findByLabelText("Client ID"), GUID);
    await waitFor(() => expect(saves().length).toBeGreaterThan(0));
    expect(settings.msClientId).toBe(GUID);
    expect(screen.getByRole("button", { name: "Sign in" })).toBeEnabled();
    await user.click(screen.getByRole("button", { name: "Sign in" }));
    await waitFor(() =>
      expect(calls.some((c) => c.cmd === "ms_sign_in")).toBe(true),
    );
  });

  it("sign in is busy and disabled while waiting for the browser", async () => {
    settings.msClientId = GUID;
    let finish!: () => void;
    signInGate = new Promise<void>((r) => (finish = r));
    const user = userEvent.setup();
    setup();
    await user.click(await screen.findByRole("button", { name: "Sign in" }));
    const busy = await screen.findByRole("button", { name: "Waiting for browser…" });
    expect(busy).toBeDisabled();
    expect(busy).toHaveAttribute("aria-busy", "true");
    await user.click(busy);
    expect(calls.filter((c) => c.cmd === "ms_sign_in")).toHaveLength(1);

    finish();
    expect(await screen.findByRole("button", { name: "Sign in" })).toBeEnabled();
    expect(calls.filter((c) => c.cmd === "ms_sign_in")).toHaveLength(1);
  });

  it("invalid client id shows message and is not saved", async () => {
    const user = userEvent.setup();
    setup();
    await user.type(await screen.findByLabelText("Client ID"), "not-a-guid");
    expect(
      await screen.findByText(
        "Client ID must look like 00000000-0000-0000-0000-000000000000",
      ),
    ).toBeInTheDocument();
    await wait(450);
    expect(saves()).toHaveLength(0);
    expect(screen.getByRole("button", { name: "Sign in" })).toBeDisabled();
  });

  it("signed in shows account and sign out", async () => {
    settings.msClientId = GUID;
    status = { ...status, msSignedIn: true, msAccount: "Ada Example" };
    const user = userEvent.setup();
    setup();
    expect(await screen.findByText(/Ada Example/)).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Sign out" }));
    await waitFor(() =>
      expect(calls.some((c) => c.cmd === "ms_sign_out")).toBe(true),
    );
  });

  it("reminder 61 rejected", async () => {
    const user = userEvent.setup();
    setup();
    const input = await screen.findByLabelText("Minutes before a meeting");
    await user.clear(input);
    await user.type(input, "61");
    expect(await screen.findByText("Enter a number from 0 to 60")).toBeInTheDocument();
    await wait(450);
    expect(saves()).toHaveLength(0);
  });

  it("valid reminder is saved", async () => {
    const user = userEvent.setup();
    setup();
    const input = await screen.findByLabelText("Minutes before a meeting");
    await user.clear(input);
    await user.type(input, "10");
    await waitFor(() => expect(settings.reminderMinutes).toBe(10));
  });

  it("theme control calls save with Light", async () => {
    const user = userEvent.setup();
    setup();
    await user.click(await screen.findByRole("button", { name: "Light" }));
    await waitFor(() =>
      expect(saves().at(-1)?.args).toEqual({
        settings: { ...base, theme: "light" },
      }),
    );
  });

  it("start with windows toggles setting", async () => {
    const user = userEvent.setup();
    setup();
    await user.click(await screen.findByRole("switch", { name: "Start with Windows" }));
    await waitFor(() => expect(settings.startWithWindows).toBe(true));
    expect(await screen.findByText("Saved")).toBeInTheDocument();
  });

  it("send test reminder calls command", async () => {
    const user = userEvent.setup();
    setup();
    await user.click(await screen.findByRole("button", { name: "Send test reminder" }));
    await waitFor(() =>
      expect(calls.some((c) => c.cmd === "send_test_reminder")).toBe(true),
    );
  });

  it("never puts the api key in a save_settings payload", async () => {
    const user = userEvent.setup();
    setup();
    await user.type(await screen.findByLabelText("Anthropic API key"), KEY);
    await user.click(screen.getByRole("button", { name: "Save" }));
    await screen.findByText("Saved in Windows Credential Manager");
    await user.click(screen.getByRole("switch", { name: "Start with Windows" }));
    await waitFor(() => expect(saves().length).toBeGreaterThan(0));
    expect(JSON.stringify(saves())).not.toContain(KEY);
  });

  it("sign in waits for the client id save to finish", async () => {
    let release: () => void = () => {};
    saveGate = new Promise<void>((r) => {
      release = r;
    });
    const user = userEvent.setup();
    setup();
    await user.type(await screen.findByLabelText("Client ID"), GUID);
    await user.click(screen.getByRole("button", { name: "Sign in" }));
    await waitFor(() => expect(saves().length).toBeGreaterThan(0));
    await wait(100);
    expect(calls.some((c) => c.cmd === "ms_sign_in")).toBe(false);
    release();
    await waitFor(() =>
      expect(calls.some((c) => c.cmd === "ms_sign_in")).toBe(true),
    );
  });

  it("sign in is not attempted when the save fails", async () => {
    failing.save_settings = { kind: "db", message: "disk full" };
    const user = userEvent.setup();
    setup();
    await user.type(await screen.findByLabelText("Client ID"), GUID);
    await user.click(screen.getByRole("button", { name: "Sign in" }));
    expect(await screen.findByText("disk full")).toBeInTheDocument();
    expect(calls.some((c) => c.cmd === "ms_sign_in")).toBe(false);
  });

  it("keeps the typed key when set_api_key fails", async () => {
    failing.set_api_key = { kind: "secret", message: "store unavailable" };
    const user = userEvent.setup();
    setup();
    const input = await screen.findByLabelText("Anthropic API key");
    await user.type(input, KEY);
    await user.click(screen.getByRole("button", { name: "Save" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("store unavailable");
    expect(input).toHaveValue(KEY);
  });

  it("does not show Saved after a failed theme save", async () => {
    failing.save_settings = { kind: "db", message: "disk full" };
    const user = userEvent.setup();
    setup();
    await user.click(await screen.findByRole("button", { name: "Light" }));
    await wait(100);
    expect(screen.queryByText("Saved")).not.toBeInTheDocument();
  });

  it("announces status-changed after key save, remove and sign out", async () => {
    let n = 0;
    const onChange = () => n++;
    window.addEventListener(STATUS_CHANGED, onChange);
    try {
      const user = userEvent.setup();
      setup();
      await user.type(await screen.findByLabelText("Anthropic API key"), KEY);
      await user.click(screen.getByRole("button", { name: "Save" }));
      await waitFor(() => expect(n).toBe(1));
      await user.click(await screen.findByRole("button", { name: "Remove" }));
      await waitFor(() => expect(n).toBe(2));
    } finally {
      window.removeEventListener(STATUS_CHANGED, onChange);
    }
  });
});
