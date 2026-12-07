import { cleanup, render, screen } from "@testing-library/react";
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, expect, it, vi } from "vitest";
import { mockIpc } from "../test/ipcMock";
import App from "./App";

const status = {
  hasApiKey: false,
  calendarSource: "sample",
  msSignedIn: false,
  msAccount: null,
};

afterEach(() => {
  cleanup();
  clearMocks();
});

it("renders the shell when unlocked", async () => {
  mockIpc(
    { get_startup_state: () => ({ locked: false, reason: null }), get_status: () => status },
    { shouldMockEvents: true },
  );
  render(<App />);
  expect(await screen.findByRole("navigation", { name: "Main" })).toBeInTheDocument();
});

it("shows DataLocked instead of the shell when locked", async () => {
  const reset = vi.fn(() => null);
  mockIpc({
    get_startup_state: () => ({ locked: true, reason: "cannotUnlock" }),
    reset_local_data: reset,
  });
  render(<App />);
  const button = await screen.findByRole("button", { name: "Reset local data" });
  expect(screen.queryByRole("navigation", { name: "Main" })).not.toBeInTheDocument();
  expect(button).toBeInTheDocument();
  expect(
    screen.getByText("The stored key doesn't open the database, or the file is damaged."),
  ).toBeInTheDocument();
});
