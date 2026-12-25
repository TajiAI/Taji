// A range preset sets the interval, then the window: the view, the new series, its older bars and the kernel's range each
// land on their own. Whichever order they come in, the pane ends on the range the kernel holds.
import { afterAll, afterEach, beforeAll, expect, jest, test } from "bun:test";
import { fakeTimers } from "@taji/kit/test/clock";
import { quiet, registerDom, until } from "@taji/kit/test/dom";

registerDom();
Object.assign(globalThis, { ResizeObserverEntry: class {}, ResizeObserver: class { observe() {} unobserve() {} disconnect() {} } });
Object.defineProperty(HTMLElement.prototype, "clientWidth", { get: () => 1000 });
Object.defineProperty(HTMLElement.prototype, "clientHeight", { get: () => 500 });
// happy-dom has no 2d context: the axis measures its labels' ink on one.
HTMLCanvasElement.prototype.getContext = (() => ({ font: "", measureText: (text: string) => ({ width: text.length * 7 }) })) as never;
const { act, createElement: h } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { queryClient } = await import("@taji/plugin/window");
const { install, live, sent, barRows } = await import("@taji/plugin/test");
const { default: Pane } = await import("./Pane");
const { RIGHT_PAD } = await import("./timescale");
type PaneApi = import("./Pane").PaneApi;

const VIEW = ["read", "desk/d/chart/1/view"];
const real = globalThis.fetch;
/** The windows the pane posted. */
let posted = 0;
beforeAll(() => {
  install();
  globalThis.fetch = (async (input: RequestInfo | URL) => {
    if (String(input) === "/read/desk/d/chart/1/view") return Response.json(queryClient.getQueryData(VIEW) ?? { symbol: "SPY", timeframe: "M", visible_range: null });
    if (!String(input).endsWith("/set_visible_range")) return new Response("{}", { status: 404 });
    posted++;
    return Response.json({});
  }) as typeof fetch;
});
afterAll(() => {
  globalThis.fetch = real;
});

const END = 1_798_000_000;
const DAY = 86_400;
/** Each preset's interval, its bars' step, how many the kernel's range holds and how many the series has. */
const PRESETS = {
  All: { timeframe: "M", step: 30 * DAY, shown: 408, total: 408 },
  "3M": { timeframe: "1h", step: 3600, shown: 444, total: 747 },
  "6M": { timeframe: "2h", step: 7200, shown: 499, total: 1222 },
  "1Y": { timeframe: "D", step: DAY, shown: 250, total: 2313 },
  "5Y": { timeframe: "W", step: 7 * DAY, shown: 261, total: 1770 },
} as const;
type Name = keyof typeof PRESETS;
/** The time of the bar `back` before `name`'s last. */
const at = (name: Name, back: number) => END - PRESETS[name].step * back;
const rangeOf = (name: Name) => ({ start_utc: at(name, PRESETS[name].shown - 1), end_utc: END });

/** The kernel's answer to one step of a preset. `recent` is the series' first frame, its newest 53 bars; `older` the rest. */
type Step = "interval" | "range" | "both" | "recent" | "older";

let mounted: (() => Promise<void>) | null = null;
afterEach(async () => {
  await mounted?.();
  mounted = null;
  queryClient.clear();
  sent.length = 0;
});

async function mount() {
  let api: PaneApi | null = null;
  const box = document.body.appendChild(document.createElement("div"));
  const root = createRoot(box);
  queryClient.setQueryData(VIEW, { symbol: "SPY", timeframe: "M", visible_range: null });
  await act(async () => root.render(h(QueryClientProvider, { client: queryClient }, h(Pane, { deskId: "d", paneId: 1, active: true, watched: true, register: (_, one) => void (api = one) }))));
  mounted = () => act(async () => (root.unmount(), box.remove()));
  const view = (patch: object) => act(async () => void queryClient.setQueryData(VIEW, (was: object) => ({ ...was, ...patch })));
  const rows = async (name: Name, from: number, to: number, load: boolean) => {
    const { timeframe } = PRESETS[name];
    const asked = () => sent.findLast((ask) => ask.type === "stream" && ask.product === "bars" && ask.timeframe === timeframe);
    await until(() => asked() !== undefined);
    const bars = Array.from({ length: from - to }, (_, i) => ({ symbol: "SPY", timeframe, t: at(name, from - 1 - i), o: 100, h: 101, l: 99, c: 100, v: 10, closed: true }));
    const { id } = asked()!;
    await act(async () => {
      live().frame({ type: "rows", id, history: true, ...(load && { load: true }) }, barRows(bars));
      // The kernel says a load's status right after its rows (`drain`, wire/ws.rs).
      live().frame({ type: "status", id, provider: "alpaca", liveness: "live", delay_s: null, last_tick_utc: null, session: "regular", adjusted: true, error: null, code: null });
    });
  };
  const settled = async () => {
    await quiet(() => JSON.stringify([box.querySelector<HTMLElement>("[data-i0]")?.dataset.i0, box.querySelector<HTMLElement>("canvas[data-bars]")?.dataset.bars]));
  };
  const land = async (name: Name, step: Step) => {
    if (step === "interval") await view({ timeframe: PRESETS[name].timeframe, visible_range: null });
    if (step === "range") await view({ visible_range: rangeOf(name) });
    if (step === "both") await view({ timeframe: PRESETS[name].timeframe, visible_range: rangeOf(name) });
    if (step === "recent") await rows(name, 53, 0, true);
    if (step === "older") await rows(name, PRESETS[name].total, 53, false);
    await settled();
  };
  /** The window drawn, in bars from the last one: its left edge, then its right. */
  const drawn = () => {
    const { i0, i1 } = box.querySelector<HTMLElement>("[data-i0]")!.dataset;
    const last = Number(box.querySelector<HTMLElement>("canvas[data-bars]")!.dataset.bars) - 1;
    return [Number(i0) - last, Number(i1) - last];
  };
  return { box, api: () => api!, view, land, settled, drawn };
}

/** The window `name`'s range makes, as `drawn` says it. */
const wanted = (name: Name) => [0.5 - PRESETS[name].shown, RIGHT_PAD];

const ORDERS: Step[][] = [
  ["interval", "recent", "range", "older"],
  ["interval", "recent", "older", "range"],
  ["interval", "range", "recent", "older"],
  ["both", "recent", "older"],
];
for (const order of ORDERS)
  test(`All, then each preset, draws its range when what lands is ${order.join(", ")}`, async () => {
    const pane = await mount();
    for (const name of ["All", "3M", "All", "6M", "All", "1Y", "All", "5Y"] as const) {
      for (const step of order) await pane.land(name, step);
      expect([name, pane.drawn()]).toEqual([name, wanted(name)]);
    }
  });

test("a range landing with an interval the pane still draws the old bars of is not framed on them", async () => {
  const pane = await mount();
  for (const step of ["interval", "recent", "older", "range"] as const) await pane.land("5Y", step);
  // The daily range ends on the weekly series' own last bar.
  for (const step of ["both", "recent", "older"] as const) await pane.land("1Y", step);
  expect(pane.drawn()).toEqual(wanted("1Y"));
});

test("a reload, whose newest bars come before its older ones, leaves the window where it was", async () => {
  const pane = await mount();
  for (const step of ["interval", "recent", "older", "range"] as const) await pane.land("1Y", step);
  for (const step of ["recent", "older"] as const) await pane.land("1Y", step);
  expect(pane.drawn()).toEqual(wanted("1Y"));
});

test("a preset picked again after another interval draws its range again", async () => {
  const pane = await mount();
  for (const step of ["interval", "recent", "older", "range"] as const) await pane.land("1Y", step);
  for (const step of ["interval", "recent", "older"] as const) await pane.land("3M", step);
  for (const step of ["interval", "recent", "older", "range"] as const) await pane.land("1Y", step);
  expect(pane.drawn()).toEqual(wanted("1Y"));
});

test("a bar forming while a preset's older bars load leaves its range whole", async () => {
  const pane = await mount();
  for (const step of ["interval", "recent", "range"] as const) await pane.land("6M", step);
  const id = sent.findLast((ask) => ask.type === "stream" && ask.timeframe === "2h")!.id;
  await act(async () => live().frame({ type: "rows", id }, barRows([{ symbol: "SPY", timeframe: "2h", t: END + 7200, o: 100, h: 101, l: 99, c: 100, v: 1, closed: false }])));
  await pane.land("6M", "older");
  expect(pane.drawn()).toEqual([wanted("6M")[0]! - 1, RIGHT_PAD]);
});

test("a preset picked again after a zoom draws its range, though the kernel held it all along", async () => {
  const pane = await mount();
  for (const step of ["interval", "recent", "older", "range"] as const) await pane.land("1Y", step);
  const before = posted;
  const plot = pane.box.querySelector<HTMLElement>("[data-i0]")!;
  fakeTimers();
  try {
    await act(async () => void plot.dispatchEvent(new WheelEvent("wheel", { bubbles: true, cancelable: true, deltaY: 200, ctrlKey: true, clientX: 300, clientY: 100 })));
    // The zoom is posted once it has rested 250 ms.
    await act(async () => void jest.advanceTimersByTime(250));
  } finally {
    jest.useRealTimers();
  }
  await until(() => posted > before);
  expect(pane.drawn()).not.toEqual(wanted("1Y"));
  await act(async () => pane.api().onRange(200, rangeOf("1Y").start_utc));
  await pane.settled();
  expect(pane.drawn()).toEqual(wanted("1Y"));
});
