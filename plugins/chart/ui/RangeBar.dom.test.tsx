// A preset on another interval asks for its window once that interval's bars are all in: a load's frames land oldest first,
// so the first can end long before the newest bar. All starts on the first bar there is, whenever it lands.
import { afterAll, afterEach, beforeAll, expect, test } from "bun:test";
import { mountIn, press, quiet, registerDom, until } from "@taji/kit/test/dom";

registerDom();
const { act, createElement: h } = await import("react");
const { Toolbar } = await import("@base-ui/react/toolbar");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { queryClient } = await import("@taji/plugin/window");
const { useBarsPick, useNode } = await import("@taji/plugin");
const { barRows, bindShell, heard, install, live, sent } = await import("@taji/plugin/test");
const { default: RangeBar } = await import("./RangeBar");

const CHART = "desk/d/chart/1";
const END = 1_798_000_000;
const windows: { from: number; to: number }[] = [];
/** Why the kernel refuses the next interval, null where it takes it. */
let refused: string | null = null;
const real = globalThis.fetch;
beforeAll(() => {
  install();
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input);
    if (url.endsWith("/set_visible_range")) {
      windows.push(JSON.parse(String(init!.body)));
      return Response.json({}, { status: windows.at(-1)!.from === 0 ? 202 : 200 });
    }
    if (refused && url.endsWith("/set_timeframe")) return Response.json({ error: "held", reason: refused }, { status: 409 });
    return url.startsWith("/verb/") ? Response.json({}) : new Response("{}", { status: 404 });
  }) as typeof fetch;
});
afterEach(() => {
  windows.length = 0;
  sent.length = 0;
});
afterAll(() => {
  globalThis.fetch = real;
});

function Bar() {
  const view = useNode<{ symbol: string; timeframe: string }>(`${CHART}/view`).data;
  const rows = useBarsPick(CHART, (node) => node?.rows);
  return h(Toolbar.Root, null, h(RangeBar, { chart: CHART, symbol: view?.symbol ?? null, timeframe: view?.timeframe ?? null, range: null, rows, onRange: () => {} }));
}

async function mount(on: string) {
  queryClient.setQueryData(["read", `${CHART}/view`], { symbol: "SPY", timeframe: on, visible_range: null });
  const host = await mountIn(h(QueryClientProvider, { client: queryClient }, h(Bar)));
  const asked = (timeframe: string) => sent.findLast((ask) => ask.type === "stream" && ask.product === "bars" && ask.timeframe === timeframe);
  /** The bars `from` to `to` before the newest, `step` apart, in one history frame. */
  const land = async (timeframe: string, step: number, from: number, to: number, load: boolean) => {
    await until(() => asked(timeframe) !== undefined);
    const bars = Array.from({ length: from - to }, (_, i) => ({ symbol: "SPY", timeframe, t: END - step * (from - 1 - i), o: 1, h: 1, l: 1, c: 1, v: 1, closed: true }));
    await act(async () => live().frame({ type: "rows", id: asked(timeframe)!.id, history: true, ...(load && { load: true }) }, barRows(bars)));
    await until(() => true);
  };
  const whole = (timeframe: string) => act(async () => live().frame({ type: "status", id: asked(timeframe)!.id, symbol: "SPY", provider: "yahoo", liveness: "historical", delay_s: null, last_tick_utc: null }));
  return { land, whole, pick: (preset: string) => press(host.querySelector(`[data-eid="bottom.range.${preset}"]`)!) };
}

test("a preset's window ends on the newest bar, not on the last bar of a load's first frame", async () => {
  const bar = await mount("D");
  await bar.land("D", 86_400, 100, 0, true);
  await bar.pick("3M");
  await bar.land("1h", 3600, 900, 400, true);
  await bar.land("1h", 3600, 400, 0, false);
  await bar.whole("1h");
  await until(() => windows.length > 0);
  expect(windows.map((one) => one.to)).toEqual([END]);
});

test("All starts on the first bar of the whole history, though its older bars land after the kernel says it ended", async () => {
  const MONTH = 30 * 86_400;
  const bar = await mount("M");
  await bar.land("M", MONTH, 13, 0, true);
  await bar.whole("M");
  await bar.pick("All");
  await until(() => windows.length > 0);
  await act(async () => heard("failed", { path: `${CHART}/view`, err: "range_unavailable" }));
  await bar.land("M", MONTH, 408, 13, false);
  await until(() => true);
  expect(windows.at(-1)).toEqual(expect.objectContaining({ from: END - MONTH * 407, to: END }));
});

test("a preset whose interval the kernel refuses says why and asks for no window", async () => {
  const said: string[] = [];
  const unbind = bindShell({ say: (note) => void said.push(note) });
  refused = "No 1h bars for SPY";
  try {
    const bar = await mount("D");
    await bar.land("D", 86_400, 100, 0, true);
    await bar.pick("3M");
    await quiet(() => said.join());
    expect([said, windows]).toEqual([["held: No 1h bars for SPY"], []]);
  } finally {
    refused = null;
    unbind();
  }
});
