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
  render(<DataLocked onReset={reload} />);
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

it("suggests a restart when Credential Manager could not be read", () => {
  mockIpc({});
  render(<DataLocked reason="keyUnavailable" />);
  expect(
    screen.getByText(
      "Windows Credential Manager couldn't be read. Restarting the app may fix this without a reset.",
    ),
  ).toHaveClass("locked-reason");
});

it("adds no extra line when the key is missing", () => {
  mockIpc({});
  const { container } = render(<DataLocked reason="keyMissing" />);
  expect(container.querySelector(".locked-reason")).toBeNull();
});
