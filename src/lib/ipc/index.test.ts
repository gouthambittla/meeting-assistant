import { clearMocks } from "@tauri-apps/api/mocks";
import { afterEach, describe, expect, it } from "vitest";
import { mockIpc } from "../../test/ipcMock";
import { commands } from "./index";

afterEach(() => clearMocks());

describe("ipc", () => {
  it("getSettings resolves to the backend value", async () => {
    const settings = {
      reminderMinutes: 10,
      startWithWindows: false,
      theme: "system",
      claudeModel: "claude-opus-5-5",
      msClientId: null,
      msTenant: "organizations",
    };
    mockIpc({ get_settings: () => settings });
    await expect(commands.getSettings()).resolves.toEqual({
      status: "ok",
      data: settings,
    });
  });
});
