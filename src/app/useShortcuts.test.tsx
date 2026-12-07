import { fireEvent, render } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useShortcuts } from "./useShortcuts";

function Harness(props: Parameters<typeof useShortcuts>[0]) {
  useShortcuts(props);
  return <input aria-label="field" />;
}

describe("useShortcuts", () => {
  const onNavigate = vi.fn();
  const onOpenCommandBar = vi.fn();
  beforeEach(() => {
    vi.useFakeTimers();
    onNavigate.mockClear();
    onOpenCommandBar.mockClear();
  });
  afterEach(() => vi.useRealTimers());

  it("g then h|l|r navigates", () => {
    render(<Harness onNavigate={onNavigate} onOpenCommandBar={onOpenCommandBar} />);
    fireEvent.keyDown(document.body, { key: "g" });
    fireEvent.keyDown(document.body, { key: "h" });
    fireEvent.keyDown(document.body, { key: "g" });
    fireEvent.keyDown(document.body, { key: "l" });
    fireEvent.keyDown(document.body, { key: "g" });
    fireEvent.keyDown(document.body, { key: "r" });
    expect(onNavigate.mock.calls.map((c) => c[0])).toEqual(["/", "/live", "/reports"]);
  });

  it("slash goes to Ask Claude", () => {
    render(<Harness onNavigate={onNavigate} onOpenCommandBar={onOpenCommandBar} />);
    fireEvent.keyDown(document.body, { key: "/" });
    expect(onNavigate).toHaveBeenCalledWith("/ask");
  });

  it("g expires after one second", () => {
    render(<Harness onNavigate={onNavigate} onOpenCommandBar={onOpenCommandBar} />);
    fireEvent.keyDown(document.body, { key: "g" });
    vi.advanceTimersByTime(1100);
    fireEvent.keyDown(document.body, { key: "h" });
    expect(onNavigate).not.toHaveBeenCalled();
  });

  it("is ignored while typing in an input", () => {
    const { getByLabelText } = render(
      <Harness onNavigate={onNavigate} onOpenCommandBar={onOpenCommandBar} />,
    );
    const input = getByLabelText("field");
    fireEvent.keyDown(input, { key: "g" });
    fireEvent.keyDown(input, { key: "h" });
    fireEvent.keyDown(input, { key: "/" });
    expect(onNavigate).not.toHaveBeenCalled();
  });

  it("ctrl+k opens the command bar even in an input", () => {
    const { getByLabelText } = render(
      <Harness onNavigate={onNavigate} onOpenCommandBar={onOpenCommandBar} />,
    );
    fireEvent.keyDown(getByLabelText("field"), { key: "k", ctrlKey: true });
    expect(onOpenCommandBar).toHaveBeenCalledTimes(1);
  });
});
