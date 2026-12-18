// The price axis is as wide as the widest label or tag it draws, a layer's prefixed tag (`AS 5,000.50`) included, and marks the takeaway's levels on its pane.
import { afterAll, beforeAll, expect, test } from "bun:test";
import { quiet, registerDom, until } from "@taji/kit/test/dom";
import { turn } from "@taji/kit/test/until";
import { mockModule } from "@taji/kit/test/mockModule";

registerDom();
Object.assign(globalThis, { ResizeObserverEntry: class {}, ResizeObserver: class { observe() {} unobserve() {} disconnect() {} } });
Object.defineProperty(HTMLElement.prototype, "clientWidth", { get: () => 800 });
Object.defineProperty(HTMLElement.prototype, "clientHeight", { get: () => 500 });
// happy-dom has no 2d context: the axis measures its labels' ink on one.
HTMLCanvasElement.prototype.getContext = (() => ({ font: "", measureText: (text: string) => ({ width: text.length * 7 }) })) as never;
const { act, createElement: h } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { install, live, sent, barRows, dayQuotesArrow } = await import("@taji/plugin/test");
type Layers = typeof import("./PluginLayers");
let tagText: string | null = null;
await mockModule<Layers>(Bun.resolveSync("./PluginLayers", import.meta.dir), () => ({
  useLayers: () => [],
  layerTags: () => (tagText === null ? [] : [{ id: "a", at: 100, tagAt: 100, text: tagText, colour: undefined, levels: [] }]),
}));
const { default: Pane } = await import("./Pane");
const { levelsOf } = await import("./AgentPoint");
type TakeawayNode = import("./AgentPoint").TakeawayNode;

let takeaway: TakeawayNode = { desk: null, facts: [] };
let takeawayReads = 0;

const real = globalThis.fetch;
beforeAll(() => {
  install();
  globalThis.fetch = (async (input: RequestInfo | URL) => {
    const url = String(input);
    if (url === "/read/desk/d/chart/1/view") return Response.json({ symbol: "ESZ26", timeframe: "1m" });
    if (url === "/read/desk/d/takeaway") return takeawayReads++, Response.json(takeaway);
    return new Response("{}", { status: 404 });
  }) as typeof fetch;
});
afterAll(() => {
  globalThis.fetch = real;
});

const T0 = 1_791_878_400;
const bar = (i: number) => ({ symbol: "ESZ26", timeframe: "1m", t: T0 + 60 * i, o: 5000, h: 5001, l: 4999.5, c: 5000, v: 10, closed: true });

/** Renders a pane over flat bars whose layer draws a tag reading `text`, once its bars are drawn; resolves to its unmount. */
async function mount(text: string | null): Promise<() => Promise<void>> {
  tagText = text;
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  const from = sent.length;
  await act(async () => root.render(h(QueryClientProvider, { client: new QueryClient() }, h(Pane, { deskId: "d", paneId: 1, active: true, watched: true }))));
  const asked = () => sent.slice(from).findLast((ask) => ask.product === "bars" && ask.timeframe === "1m");
  await until(() => asked() !== undefined);
  const id = asked()!.id;
  await act(async () => live().frame({ type: "rows", id, history: true, load: true }, barRows(Array.from({ length: 8 }, (_, i) => bar(i)))));
  await until(() => document.querySelector("[data-last-x]") !== null);
  return async () => act(async () => root.unmount());
}

/** The price axis's width, in px, of a pane over flat bars whose layer draws a tag reading `text`. */
async function axisPx(text: string | null): Promise<number> {
  const unmount = await mount(text);
  const px = parseFloat(document.querySelector<HTMLElement>(".chart")!.style.getPropertyValue("--axis-price"));
  await unmount();
  return px;
}

/** The `pane.anchor` marks drawn for `served`, by price, and the drawn ticks' tops by price. */
async function anchors(served: TakeawayNode): Promise<{ marks: Map<string, string>; ticks: Map<number, string> }> {
  takeaway = served;
  const reads = takeawayReads;
  const unmount = await mount(null);
  await until(() => document.querySelector(".axis-p .tk") !== null);
  // The takeaway is read after the bars land, and its marks drawn once that read has answered.
  await until(() => takeawayReads > reads);
  await quiet(() => document.querySelector(".chart")!.innerHTML);
  const marks = new Map([...document.querySelectorAll<HTMLElement>('[data-eid="pane.anchor"]')].map((el) => [el.dataset.price!, el.style.top]));
  const ticks = new Map([...document.querySelectorAll<HTMLElement>(".axis-p .tk")].map((el) => [Number(el.textContent!.replace(/,/g, "")), el.style.top]));
  await unmount();
  takeaway = { desk: null, facts: [] };
  return { marks, ticks };
}

const level = (desk: string, pane: number, price: number): TakeawayNode => ({ desk, facts: [{ to: [{ pane, price }] }] });

test("a layer's prefixed tag widens the price axis to its own width", async () => {
  const bare = await axisPx(null);
  expect(bare).toBe(76);
  // 11 glyphs at 7 px and 18.75 px of room, rounded up to even.
  expect(await axisPx("AS 5,000.50")).toBe(96);
});

test("a takeaway level at a drawn tick's price marks the axis at that tick's top", async () => {
  const { marks, ticks } = await anchors({ desk: "d", facts: [{ to: [{ pane: 1, price: 5000.4 }, { pane: 1, price: 9000 }] }] });
  expect(ticks.get(5000.4)).toBeDefined();
  expect(marks.get("5000.4")).toBe(ticks.get(5000.4)!);
  // 9000 is far above the price pane's band.
  expect(marks.has("9000")).toBe(false);
});

test("another Desk's or pane's takeaway level draws no mark", async () => {
  expect((await anchors(level("e", 1, 5000.4))).marks.size).toBe(0);
  expect((await anchors(level("d", 2, 5000.4))).marks.size).toBe(0);
});

test("levelsOf gives each level of the desk's pane once, in fact order, price 0 included", () => {
  const t: TakeawayNode = {
    desk: "d",
    facts: [{ to: [{ pane: 1, price: 5 }, { pane: 1 }] }, { to: [{ pane: 1, price: 0 }, { pane: 1, price: 5 }, { pane: 2, price: 7 }] }, { to: [{ pane: 1, price: null }] }],
  };
  expect(levelsOf(t, "d", 1)).toEqual([5, 0]);
  expect(levelsOf(t, "e", 1)).toEqual([]);
  expect(levelsOf(undefined, "d", 1)).toEqual([]);
});

test("a delayed quote over bars not live, or delayed bars, put the D beside the last price, at its tag, named by who and how late; live, none", async () => {
  const unmount = await mount(null);
  const quotes = () => sent.findLast((ask) => ask.type === "stream" && ask.product === "quotes")?.id;
  await until(() => quotes() !== undefined);
  const mark = () => document.querySelector<HTMLElement>('[data-eid="pane.last.delayed"]');
  const at = () => mark()?.closest<HTMLElement>(".last-delayed")?.style.top;
  const day = dayQuotesArrow([{ symbol: "ESZ26", last: "5000", prev_close: "4990", change: "10", change_pct: "0.2", session: "regular", session_change: null, session_change_pct: null, next: null }]);
  await act(async () => live().frame({ type: "rows", id: quotes()!, history: false }, day));
  expect(mark()).toBeNull();
  await act(async () => live().frame({ type: "status", id: quotes()!, symbol: "future:ESZ26", provider: "yahoo", liveness: "delayed", delay_s: 600 }));
  await until(() => mark() !== null);
  expect([mark()!.textContent, at()]).toEqual(["D", document.querySelector<HTMLElement>('[data-eid="pane.last"]')!.style.top]);
  expect(mark()!.getAttribute("aria-label")).toMatch(/^Delayed data: .+ is 10 min delayed$/);
  await act(async () => live().frame({ type: "status", id: quotes()!, symbol: "future:ESZ26", provider: "yahoo", liveness: "live", delay_s: null }));
  await until(() => mark() === null);
  const bars = sent.findLast((ask) => ask.type === "stream" && ask.product === "bars" && ask.timeframe === "1m")!.id;
  // Live bars: the last price is the live bar's close, which a delayed quote does not make late.
  await act(async () => live().frame({ type: "status", id: bars, symbol: "future:ESZ26", provider: "alpaca", liveness: "live", delay_s: null, last_tick_utc: null, session: "extended", adjusted: true, error: null, code: null }));
  await act(async () => live().frame({ type: "status", id: quotes()!, symbol: "future:ESZ26", provider: "yahoo", liveness: "delayed", delay_s: 600 }));
  await turn();
  expect(mark()).toBeNull();
  await act(async () => live().frame({ type: "status", id: bars, symbol: "future:ESZ26", provider: "alpaca", liveness: "delayed", delay_s: 900, last_tick_utc: null, session: "extended", adjusted: true, error: null, code: null }));
  await until(() => mark() !== null);
  expect(mark()!.getAttribute("aria-label")).toMatch(/^Delayed data: .+ is 15 min delayed$/);
  await unmount();
});
