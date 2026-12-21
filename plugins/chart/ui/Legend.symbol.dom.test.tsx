// A new symbol's name and prices show in the commit that brings them, on the focused pane too, where they once flew in as particles.
import { expect, test } from "bun:test";
import { registerDom } from "@taji/kit/test/dom";

registerDom(undefined, { device: { prefersReducedMotion: "no-preference" } });
const { createElement: h } = await import("react");
const { flushSync } = await import("react-dom");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { EQUITY } = await import("@taji/kit/chart/instrument");
const { signal } = await import("./frames");
const { default: Legend } = await import("./Legend");
Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: false });

const CHART = "desk/d/chart/1";
const NONE: never[] = [];
const cursor = signal();

test("the focused pane's legend names the new symbol and its close at once", () => {
  const client = new QueryClient();
  client.setQueryData(["read", "ui"], { display_tz: "America/New_York", stage: "paper" });
  client.setQueryData(["read", `${CHART}/view`], { settings: {} });
  const host = document.body.appendChild(document.createElement("div"));
  host.className = "pane";
  host.dataset.active = "true";
  const root = createRoot(host);
  const show = (symbol: string, c: number) =>
    flushSync(() =>
      root.render(
        h(
          QueryClientProvider,
          { client },
          h(Legend, {
            chart: CHART, item: `equity:${symbol}`, symbol, timeframe: "5m", listing: { description: null, exchange: null }, liveness: "live", delay: null, source: "alpaca", lastTick: null,
            error: null, code: null, segments: NONE, gaps: NONE, draws: NONE, providers: NONE, pin: null, rows: [{ t: 1_790_709_900, o: 1, h: 900, l: 1, c, v: 1 }], ha: null, style: "candles", boxSize: null, boxMethod: "ATR(14)",
            onBox: () => {}, hover: () => null, cursor, indicators: NONE, colours: NONE, digits: 2, spec: EQUITY, strips: NONE, bands: NONE,
            compares: NONE, legs: NONE, zeroAt: 0, onUncompare: () => {}, hidden: new Set(), onHide: () => {}, moves: () => [], quoted: null, onTitle: () => {}, layers: NONE,
          } as never),
        ),
      ),
    );
  const named = () => document.querySelector('[data-eid="pane.legend.symbol"]')!;
  show("AAPL", 185.22);
  show("MSFT", 512.5);
  expect([named().getAttribute("data-symbol"), named().textContent]).toEqual(["MSFT", expect.stringContaining("MSFT")]);
  expect(document.querySelector('[data-eid="pane.legend.ohlc"]')!.textContent).toContain("C512.50");
  root.unmount();
});
