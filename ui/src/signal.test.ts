import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { sources } from "./sources";

// A read a newer one replaced, or a pane unmounted, is aborted only if its query passes TanStack's signal on to the wire.
test("every query the window opens hands its abort signal to its read", () => {
  const deaf: string[] = [];
  for (const [root, file] of sources()) {
    if (!/\.tsx?$/.test(file) || /\.test\.tsx?$/.test(file)) continue;
    const lines = readFileSync(join(root, file), "utf8").split("\n");
    lines.forEach((line, at) => /queryFn:\s*(\(\s*\)|[\w$]+\s*[,}]|[\w$]+\s*$)/.test(line) && deaf.push(`${file}:${at + 1}`));
  }
  expect(deaf).toEqual([]);
});

const { signalOf } = await import("./agent/Chat");

const layoutOf = (...ids: number[]) =>
  ({
    layout: { kind: "tree", value: { root: { stack: { panes: ids, active: ids[0] } }, focused: ids[0] } },
    popup: null,
    chart_pane_id: 1,
    sync: { symbol: false, interval: false, crosshair: false },
    panes: ids.map((paneId) => (paneId === 1 ? { paneId, kind: "taji.table", title: "Movers", props: { source: { product: "taji.movers", words: { symbols: "equity:SPY" } } } } : { paneId, kind: "chart", symbol: "equity:SPY", timeframe: "D" })),
  }) as never;
const view = { symbol: "equity:SPY", timeframe: "D", session: "regular" } as never;

test("a chip whose pane has closed does not hide the focused pane's offer", () => {
  const chip = { uri: "taji://desk/d/layout/panes/9", path: "desk/d/layout/panes/9", name: "gone", text: "{}" };
  expect(signalOf("d", layoutOf(1), [chip], "equity:SPY", view)?.word).toBe("Movers");
});

test("a dragged line's label prints its price at the symbol's tick, the price sent unchanged", () => {
  const drawn = [{ id: "a", kind: "horizontal", body: { primitive: { payload: { anchor: { price: 512.3400000001 } } } } }];
  const chip = { uri: "taji://desk/d/chart/1/selection", path: "desk/d/chart/1/selection", name: "line", text: JSON.stringify(drawn) };
  const signal = signalOf("d", layoutOf(1), [chip], "equity:SPY", view)!;
  expect(signal.word).toBe("SPY 512.34");
  expect((signal.when as { trigger: { price: number } }).trigger.price).toBe(512.3400000001);
});

test("a line on a symbol with no tick prints its price at the chart's precision, a ladder's at its rung", () => {
  const line = (price: number) => ({ uri: "taji://desk/d/chart/1/selection", path: "desk/d/chart/1/selection", name: "line", text: JSON.stringify([{ id: "a", kind: "horizontal", body: { primitive: { payload: { anchor: { price } } } } }]) });
  const coin = { symbol: "crypto:PEPE-USD", timeframe: "D", session: "24h", instrument: { item: "crypto:PEPE-USD", class: "crypto", price_format: "decimal", facts: {} } } as never;
  expect(signalOf("d", layoutOf(1), [line(0.00001234)], null, coin)?.word).toBe("PEPE-USD 0.00001234");
  const ladder = [{ from: "0", increment: "0.05" }, { from: "3", increment: "0.1" }];
  const spx = { symbol: "option:SPXW", timeframe: "D", session: "regular", instrument: { item: "option:SPXW", class: "option", price_format: "decimal", facts: { ticks: ladder } } } as never;
  expect(signalOf("d", layoutOf(1), [line(2.95)], null, spx)?.word).toMatch(/ 2\.95$/);
});

test("a chart-selection chip whose chart has closed does not hide the focused pane's offer", () => {
  const chip = { uri: "taji://desk/d/chart/9/selection", path: "desk/d/chart/9/selection", name: "line", text: "[]" };
  expect(signalOf("d", layoutOf(1), [chip], "equity:SPY", view)?.word).toBe("Movers");
});
