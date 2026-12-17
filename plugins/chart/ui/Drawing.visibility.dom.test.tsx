// A note's Visibility tab: the Seconds row is a live row on a chart that draws seconds.
import { afterAll, beforeAll, expect, test } from "bun:test";
import { registerDom } from "@taji/kit/test/dom";

registerDom();
const { act, createElement: h } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { loadSettings } = await import("@taji/plugin/test");
const { Properties } = await import("./Drawing");

const real = globalThis.fetch;
let unload = () => {};
beforeAll(async () => {
  globalThis.fetch = (async (input: RequestInfo | URL) => (String(input) === "/read/ui/settings" ? Response.json({}) : new Response("{}", { status: 404 }))) as typeof fetch;
  unload = await loadSettings();
});
afterAll(() => {
  globalThis.fetch = real;
  unload();
});

test("the Seconds visibility row is enabled and editable, Ticks and Ranges stay off with their reasons", async () => {
  const object = { id: "n1", label: null, kind: "drawing", tool: "note", points: [{ i: 1, price: 10 }], levels: [], fit: [], r: null, color: "#dbdbdb", opacity: 1, width: "thin", line_style: "solid" };
  const style = { color: "#dbdbdb", opacity: 1, width: "thin", line_style: "solid" };
  const node = h(QueryClientProvider, { client: new QueryClient() }, h(Properties, { open: true, onOpenChange: () => {}, onText: false, object: object as never, style: style as never, stroked: false, texted: false, digits: 2, tick: 0.01, onStyle: () => {}, onWords: () => {}, onCoords: () => {}, templates: {} }));
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  await act(async () => root.render(node));
  await act(async () => [...document.querySelectorAll<HTMLElement>('[role="tab"]')].find((one) => one.textContent === "Visibility")!.click());
  const box = (name: string) => [...document.querySelectorAll<HTMLElement>(".sh-check")].find((one) => one.textContent === name)!.querySelector("input")!;
  expect(box("Seconds").disabled).toBe(false);
  expect(box("Minutes").disabled).toBe(false);
  expect(box("Ticks").disabled).toBe(true);
  expect(box("Ranges").disabled).toBe(true);
  expect(document.querySelector('input[aria-label="Seconds from"]')!.closest(".sh-span")!.hasAttribute("inert")).toBe(false);
  await act(async () => root.unmount());
});
