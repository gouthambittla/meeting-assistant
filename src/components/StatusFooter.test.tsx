import { cleanup, render, screen, waitFor } from "@testing-library/react";
import { clearMocks } from "@tauri-apps/api/mocks";
import { act } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { STATUS_CHANGED } from "../lib/statusEvents";
import { mockIpc } from "../test/ipcMock";
import { StatusFooter } from "./StatusFooter";

afterEach(() => {
  cleanup();
  clearMocks();
});

describe("StatusFooter", () => {
  it("refetches status on status-changed", async () => {
    let hasApiKey = false;
    mockIpc(
      {
        get_status: () => ({
          hasApiKey,
          calendarSource: "sample",
          msSignedIn: false,
          msAccount: null,
        }),
      },
      { shouldMockEvents: true },
    );
    render(<StatusFooter />);
    expect(await screen.findByText("claude: no key")).toBeInTheDocument();
    hasApiKey = true;
    act(() => {
      window.dispatchEvent(new Event(STATUS_CHANGED));
    });
    await waitFor(() =>
      expect(screen.getByText("claude ready")).toBeInTheDocument(),
    );
  });
});
