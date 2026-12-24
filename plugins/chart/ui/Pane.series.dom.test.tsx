// What the plot shows while a series loads: a symbol's own rows at once where it was just left, never another's; an
// interval's old candles until the new land; and the words for a series with no rows once it has waited.
import { afterAll, beforeAll, expect, jest, test } from "bun:test";
import { registerDom, until } from "@taji/kit/test/dom";

registerDom();
Object.assign(globalThis, { ResizeObserverEntry: class {}, ResizeObserver: class { observe() {} unobserve() {} disconnect() {} } });
Object.defineProperty(HTMLElement.prototype, "clientWidth", { get: () => 800 });
Object.defineProperty(HTMLElement.prototype, "clientHeight", { get: () => 500 });
HTMLCanvasElement.prototype.getContext = (() => ({ font: "", measureText: (text: string) => ({ width: text.length * 7 }) })) as never;
const { act, createElement: h } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { useBarsPick } = await import("@taji/plugin");
const { install, live, sent, barRows } = await import("@taji/plugin/test");
const { default: Pane } = await import("./Pane");
const { LOADING_MS } = await import("./layers");

const real = globalThis.fetch;
beforeAll(() => {
  install();
  globalThis.fetch = (async () => new Response("{}", { status: 404 })) as unknown as typeof fetch;
});
afterAll(() => {
  globalThis.fetch = real;
});

const VIEW = ["read", "desk/d/chart/1/view"];
const T0 = 1_791_878_400;
const STEP: Record<string, number> = { "5m": 300, "1h": 3600 };
// The auto timeframe holds other rungs warm on streams of their own.
const settings = { auto_timeframe: false };
const view = (symbol: string, timeframe: string) => ({ symbol, timeframe, session: "regular", settings });
const drawn = () => Number(document.querySelector<HTMLElement>("[data-bars]")!.dataset.bars);
const words = () => document.querySelector('[data-eid="state.pane.loading"]')?.textContent ?? null;
const named = () => document.querySelector('[data-eid="pane.legend.symbol"]')!.getAttribute("data-symbol");

async function pane() {
  const client = new QueryClient();
  client.setQueryData(VIEW, view("equity:SPY", "5m"));
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root.render(h(QueryClientProvider, { client }, h(Pane, { deskId: "d", paneId: 1, active: true, watched: true }))));
  /** The view turned to `symbol` and `timeframe`, as a pick patches it; what the next commit draws. */
  const turnTo = async (symbol: string, timeframe: string) => {
    sent.length = 0;
    await act(async () => {
      client.setQueryData(VIEW, view(symbol, timeframe));
      await new Promise((wake) => setTimeout(wake, 0));
    });
  };
  /** `turnTo`, `then`, and the wait after which a chart says it is loading. */
  const slowly = async (symbol: string, timeframe: string, then: () => void) => {
    jest.useFakeTimers();
    try {
      sent.length = 0;
      // React Query tells a reader on a timer turn.
      await act(async () => (client.setQueryData(VIEW, view(symbol, timeframe)), void jest.advanceTimersByTime(0)));
      then();
      await act(async () => void jest.advanceTimersByTime(LOADING_MS));
    } finally {
      jest.useRealTimers();
    }
  };
  /** The asked series' whole load, `n` bars. */
  const load = async (symbol: string, timeframe: string, n: number) => {
    const asked = () => sent.findLast((ask) => ask.type === "stream" && ask.symbols?.[0] === symbol && ask.timeframe === timeframe);
    await until(() => asked() !== undefined);
    const { id } = asked()!;
    const rows = Array.from({ length: n }, (_, i) => ({ symbol, timeframe, t: T0 + STEP[timeframe]! * i, o: 100, h: 110, l: 90, c: 101, v: 10, closed: true }));
    await act(async () => {
      live().frame({ type: "rows", id, history: true, load: true }, barRows(rows));
      live().frame({ type: "status", id, provider: "alpaca", liveness: "live", delay_s: null, last_tick_utc: null, session: "regular", adjusted: true, error: null, code: null });
    });
    await until(() => drawn() === n);
  };
  return { turnTo, slowly, load, done: () => act(async () => root.unmount()) };
}

test("a symbol never seen draws no bar of the last one and says it is loading once it has waited; back on the last, its bars draw in the pick's own commit", async () => {
  const { turnTo, slowly, load, done } = await pane();
  await load("equity:SPY", "5m", 50);
  await slowly("equity:QQQ", "5m", () => expect([named(), drawn(), words()]).toEqual(["QQQ", 0, null]));
  expect([words(), drawn()]).toEqual(["Loading QQQ", 0]);
  await load("equity:QQQ", "5m", 30);
  expect(words()).toBeNull();
  await turnTo("equity:SPY", "5m");
  expect([named(), drawn(), words()]).toEqual(["SPY", 50, null]);
  await done();
});

test("an interval picked keeps the candles drawn until its own land, a slow one saying so over them", async () => {
  const { slowly, load, done } = await pane();
  await load("equity:SPY", "5m", 50);
  await slowly("equity:SPY", "1h", () => expect(drawn()).toBe(50));
  expect([words(), drawn()]).toEqual(["Loading SPY", 50]);
  await load("equity:SPY", "1h", 20);
  expect(words()).toBeNull();
  await done();
});

test("a chart opened again on a series it holds takes the default frame at once, not one of the pane's unmeasured width", async () => {
  const window = () => ["i0", "i1"].map((edge) => Number(document.querySelector<HTMLElement>("[data-i0]")!.dataset[edge]));
  const first = await pane();
  await first.load("equity:SPY", "5m", 500);
  await until(() => window()[1]! > 500);
  const whole = window();
  await first.done();
  const { done } = await pane();
  expect([drawn(), window()]).toEqual([500, whole]);
  await done();
});

test("a view still carrying the last symbol's instrument trades as nothing until its own arrives", async () => {
  const client = new QueryClient();
  const trades = (symbol: string) => ({ item: `equity:${symbol}`, class: "equity", price_format: "decimal", facts: {}, trades_as: { Equity: { symbol } } });
  let seen: unknown;
  const Reads = () => ((seen = useBarsPick("desk/d/chart/1", (_, wire) => wire?.trades_as)), null);
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  client.setQueryData(VIEW, { ...view("equity:AAPL", "5m"), instrument: trades("AAPL") });
  await act(async () => root.render(h(QueryClientProvider, { client }, h(Reads))));
  expect(seen).toEqual({ Equity: { symbol: "AAPL" } });
  await act(async () => {
    client.setQueryData(VIEW, { ...view("equity:MSFT", "5m"), instrument: trades("AAPL") });
    await new Promise((wake) => setTimeout(wake, 0));
  });
  expect(seen).toBeUndefined();
  await act(async () => {
    client.setQueryData(VIEW, { ...view("equity:MSFT", "5m"), instrument: trades("MSFT") });
    await new Promise((wake) => setTimeout(wake, 0));
  });
  expect(seen).toEqual({ Equity: { symbol: "MSFT" } });
  await act(async () => root.unmount());
});
