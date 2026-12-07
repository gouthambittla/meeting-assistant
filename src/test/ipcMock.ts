import { mockIPC } from "@tauri-apps/api/mocks";

/* eslint-disable-next-line @typescript-eslint/no-explicit-any */
type Handler = (args: any) => unknown;

/** Mocks Tauri IPC: `handlers` maps command name to a function returning its result. */
export function mockIpc(
  handlers: Partial<Record<string, Handler>>,
  options?: { shouldMockEvents?: boolean },
): void {
  mockIPC((cmd, args) => {
    const handler = handlers[cmd];
    if (!handler) throw new Error(`No mock for command: ${cmd}`);
    return handler(args);
  }, options);
}
