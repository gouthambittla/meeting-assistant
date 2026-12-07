import "@testing-library/jest-dom/vitest";

// jsdom lacks these; cmdk uses them for list scrolling and sizing.
if (typeof Element !== "undefined") {
  Element.prototype.scrollIntoView ??= () => {};
  globalThis.ResizeObserver ??= class {
    observe() {}
    unobserve() {}
    disconnect() {}
  };
}
