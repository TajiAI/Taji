// A head's refusal is its own pane's: said under that head alone.
import { afterAll, beforeAll, expect, test } from "bun:test";
import { registerDom, until } from "@taji/kit/test/dom";

registerDom();
const { act, createElement: h } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { bindShell, loadSettings } = await import("@taji/plugin/test");
const { default: Head } = await import("./Head");

const REASON = "No 1m bars for AAPL";
const real = globalThis.fetch;
let unload = () => {};
beforeAll(async () => {
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    if (String(input) === "/read/ui/settings") return Response.json({ "taji.intervals": { favourites: ["1m"] } });
    if (init?.method === "POST" && String(input).endsWith("/set_timeframe")) return Response.json({ error: "no_bars", reason: REASON }, { status: 409 });
    return new Response("{}", { status: 404 });
  }) as typeof fetch;
  unload = await loadSettings();
});
afterAll(() => {
  globalThis.fetch = real;
  unload();
});

const pane = (paneId: number) => ({ deskId: "d", chart: `desk/d/chart/${paneId}`, place: `d/${paneId}`, paneId, active: paneId === 1, maximized: false, onMaximize: null, linked: false });
const saidOf = (id: number) => document.querySelector(`[data-eid="w.${id}.said"]`)?.textContent ?? null;

test("an interval refused on one chart says the kernel's sentence under that chart's head alone, never on the host's note too", async () => {
  const noted: string[] = [];
  const unbind = bindShell({ say: (note) => void noted.push(note) });
  const client = new QueryClient();
  for (const id of [1, 2]) client.setQueryData(["read", `desk/d/chart/${id}/view`], { symbol: "equity:AAPL", timeframe: "5m", style: "candles" });
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root.render(h(QueryClientProvider, { client }, h(Head, pane(1)), h(Head, pane(2)))));
  await act(async () => (document.querySelector('[data-eid="w.1.interval.favorite"]') as HTMLElement).click());
  await until(() => !!saidOf(1));
  expect([saidOf(1), saidOf(2), noted]).toEqual([REASON, "", []]);
  expect(document.querySelector('[data-eid="toolbar.said"]')).toBeNull();
  await act(async () => root.unmount());
  unbind();
});
