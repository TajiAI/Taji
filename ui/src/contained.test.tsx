// `Contained` reports what it catches, and draws its `fallback` (nothing by default) in place of the failed tree.
import { registerDom } from "@taji/kit/test/dom";
import { afterEach, beforeEach, expect, test } from "bun:test";

registerDom("http://localhost/app/");
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { Contained } = await import("@taji/plugin/host");

const Throws = () => {
  throw new Error("a pane's own");
};

const real = console.error;
let logged: unknown[][] = [];
let root: ReturnType<typeof createRoot> | null = null;
let host: HTMLElement | null = null;
beforeEach(() => {
  logged = [];
  console.error = (...args: unknown[]) => void logged.push(args);
  host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
});
afterEach(() => {
  console.error = real;
  act(() => root!.unmount());
  host?.remove();
});

test("a body that throws is reported with its error and component stack, and draws nothing", () => {
  act(() => root!.render(<Contained><b>kept</b><Throws /></Contained>));
  expect(host!.innerHTML).toBe("");
  const report = logged.find((args) => args[0] === "taji ui: a body threw");
  expect((report?.[1] as Error).message).toBe("a pane's own");
  expect(String(report?.[2])).toContain("Throws");
});

test("a fallback is drawn with the error in place of the failed tree", () => {
  act(() => root!.render(<Contained fallback={(error) => <p>failed: {error.message}</p>}><Throws /></Contained>));
  expect(host!.textContent).toBe("failed: a pane's own");
});
