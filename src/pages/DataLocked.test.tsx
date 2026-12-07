import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, expect, it, vi } from "vitest";
import { mockIpc } from "../test/ipcMock";
import { DataLocked } from "./DataLocked";

afterEach(() => {
  cleanup();
  clearMocks();
});

it("data locked screen resets", async () => {
  const reset = vi.fn(() => null);
  const reload = vi.fn();
  mockIpc({ reset_local_data: reset });
  render(<DataLocked onUnlocked={reload} />);
  expect(
    screen.getByRole("heading", { name: "Local data can't be unlocked" }),
  ).toBeInTheDocument();
  expect(
    screen.getByText(
      "The key for this computer's encrypted data is missing. Resetting deletes local meeting data and settings; your calendar will reload.",
    ),
  ).toBeInTheDocument();
  await userEvent.click(screen.getByRole("button", { name: "Reset local data" }));
  await waitFor(() => expect(reset).toHaveBeenCalled());
  await waitFor(() => expect(reload).toHaveBeenCalled());
});

it("shows why it is locked in muted text when the file cannot be opened", () => {
  mockIpc({});
  render(<DataLocked reason="cannotUnlock" />);
  expect(
    screen.getByRole("heading", { name: "Local data can't be unlocked" }),
  ).toBeInTheDocument();
  expect(
    screen.getByText("The stored key doesn't open the database, or the file is damaged."),
  ).toHaveClass("locked-reason");
  expect(screen.getByRole("button", { name: "Reset local data" })).toBeInTheDocument();
});

const UNAVAILABLE =
  "Windows Credential Manager couldn't be read. Your local data hasn't been changed.";

it("offers Try again, not Reset, when Credential Manager could not be read", async () => {
  const retry = vi.fn(() => ({ locked: false, reason: null }));
  const unlocked = vi.fn();
  const reset = vi.fn(() => null);
  mockIpc({ retry_unlock: retry, reset_local_data: reset });
  render(<DataLocked reason="keyUnavailable" onUnlocked={unlocked} />);
  expect(screen.getByText(UNAVAILABLE)).toHaveClass("locked-reason");
  expect(screen.queryByRole("button", { name: "Reset local data" })).toBeNull();
  expect(screen.queryByText(/Resetting deletes/)).toBeNull();
  await userEvent.click(screen.getByRole("button", { name: "Try again" }));
  await waitFor(() => expect(unlocked).toHaveBeenCalled());
  expect(retry).toHaveBeenCalledTimes(1);
  expect(reset).not.toHaveBeenCalled();
});

it("stays on Try again while Credential Manager is still unavailable", async () => {
  const unlocked = vi.fn();
  mockIpc({ retry_unlock: () => ({ locked: true, reason: "keyUnavailable" }) });
  render(<DataLocked reason="keyUnavailable" onUnlocked={unlocked} />);
  await userEvent.click(screen.getByRole("button", { name: "Try again" }));
  expect(
    await screen.findByText("Still can't read Windows Credential Manager. Try again in a moment."),
  ).toHaveAttribute("role", "alert");
  expect(screen.getByRole("button", { name: "Try again" })).toBeEnabled();
  expect(screen.queryByRole("button", { name: "Reset local data" })).toBeNull();
  expect(unlocked).not.toHaveBeenCalled();
});

it("shows Reset when a retry finds the key is missing", async () => {
  mockIpc({ retry_unlock: () => ({ locked: true, reason: "keyMissing" }) });
  render(<DataLocked reason="keyUnavailable" />);
  await userEvent.click(screen.getByRole("button", { name: "Try again" }));
  expect(await screen.findByRole("button", { name: "Reset local data" })).toBeInTheDocument();
  expect(screen.queryByRole("button", { name: "Try again" })).toBeNull();
});

it("keeps Reset and no Try again when the file cannot be opened", () => {
  mockIpc({});
  render(<DataLocked reason="cannotUnlock" />);
  expect(screen.getByRole("button", { name: "Reset local data" })).toBeInTheDocument();
  expect(screen.queryByRole("button", { name: "Try again" })).toBeNull();
});

it("adds no extra line when the key is missing", () => {
  mockIpc({});
  const { container } = render(<DataLocked reason="keyMissing" />);
  expect(container.querySelector(".locked-reason")).toBeNull();
});
