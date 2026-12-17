import { afterAll, afterEach, beforeAll, expect, test } from "bun:test";
import type { CatalogRow } from "./Catalog";
import { setFocused, type Focused } from "./focus";
import { cancelPick, clickedOf, pickAt, promptOf, startPick, stepsOf, type Picking } from "./pick";

// The keydown target `pick.ts` listens on; this file's alone, so no other test sees a `window`.
const scope = globalThis as { window?: EventTarget };
beforeAll(() => void (scope.window = new EventTarget()));
afterAll(() => void delete scope.window);
const press = (key: string) => scope.window!.dispatchEvent(Object.assign(new Event("keydown"), { key }));

const CHART = "desk/d/chart/1";
/** A custom whose schema carries `input.time` and `input.price` with `confirm` (`custom_schema`), `x-order` as served. */
const rowOf = (properties: Record<string, object>): CatalogRow =>
  ({
    id: "av@1",
    kind: "indicator",
    title: "AV",
    about: "",
    origin: "yours",
    schema: { properties, "x-order": [...Object.keys(properties), "offset", "calc"] },
    indicator: { name: "av", short: "AV", category: "My scripts", defaults: { length: 9 } },
  }) as unknown as CatalogRow;
const time = (more: object = {}) => ({ type: "integer", format: "timestamp", "x-confirm": true, ...more });
const price = (more: object = {}) => ({ type: "number", format: "price", "x-confirm": true, ...more });

afterEach(() => {
  cancelPick();
  setFocused(null);
});

test("a lone time and a lone price are one click each, in x-order; an inline time and price pair is one click", () => {
  const alone = rowOf({ start: time({ title: "Anchor" }), level: price() });
  expect(stepsOf(alone)).toEqual([[{ key: "start", kind: "time", title: "Anchor" }], [{ key: "level", kind: "price", title: "Level" }]]);
  const paired = rowOf({ t: time({ title: "Time", "x-inline": "pt" }), p: price({ title: "Price", "x-inline": "pt" }) });
  expect(stepsOf(paired)).toEqual([[{ key: "t", kind: "time", title: "Time" }, { key: "p", kind: "price", title: "Price" }]]);
  // Two times on one inline id are not a point: each its own click.
  expect(stepsOf(rowOf({ a: time({ "x-inline": "r" }), b: time({ "x-inline": "r" }) })).length).toBe(2);
  // Not confirm, or not a time or price: nothing to pick.
  expect(stepsOf(rowOf({ a: { type: "integer", format: "timestamp" }, n: { type: "integer", "x-confirm": true } }))).toEqual([]);
});

test("clicks fill the time as the bar's open in UTC ms and the price as clicked, then add the binding with the defaults", () => {
  const row = rowOf({ start: time({ title: "Anchor" }), level: price() });
  const picking: Picking = { chart: CHART, row, steps: stepsOf(row), at: 0, values: {} };
  expect(promptOf(picking)).toBe("Click the chart to set Anchor");
  const first = clickedOf(picking, 1_705_680_000, 480.5);
  expect(first.add).toBeNull();
  expect(promptOf(first.picking!)).toBe("Click the chart to set Level");
  const second = clickedOf(first.picking!, 1_705_683_600, 481.25);
  expect(second.picking).toBeNull();
  expect(second.add).toEqual({ path: `${CHART}/add_indicator`, body: { definition: "av@1", params: { length: 9, start: 1_705_680_000_000, level: 481.25 } } });
});

test("an inline pair fills both inputs from one click", () => {
  const row = rowOf({ t: time({ title: "Time", "x-inline": "pt" }), p: price({ title: "Price", "x-inline": "pt" }) });
  const picking: Picking = { chart: CHART, row, steps: stepsOf(row), at: 0, values: {} };
  expect(promptOf(picking)).toBe("Click the chart to set Time and Price");
  expect(clickedOf(picking, 1_705_680_000, 480.5).add?.body).toEqual({ definition: "av@1", params: { length: 9, t: 1_705_680_000_000, p: 480.5 } });
});

test("a definition with no confirm input is not picked; Escape posts nothing and a later click adds nothing", () => {
  const posted: string[] = [];
  const fetched = globalThis.fetch;
  globalThis.fetch = (async (url: string) => (posted.push(String(url)), new Response("{}"))) as typeof fetch;
  try {
    expect(startPick(CHART, rowOf({ n: { type: "integer", default: 1 } }))).toBe(false);
    expect(startPick(CHART, rowOf({ start: time() }))).toBe(true);
    press("Enter");
    press("Escape");
    pickAt(1_705_680_000, 480.5);
    expect(posted).toEqual([]);
    expect(startPick(CHART, rowOf({ start: time() }))).toBe(true);
    pickAt(1_705_680_000, 480.5);
    expect(posted).toEqual([`/verb/${CHART}/add_indicator`]);
  } finally {
    globalThis.fetch = fetched;
  }
});

test("a pick ends when another chart takes focus or the focused pane goes (a chart or Desk switch), not when its own chart publishes again", () => {
  const posted: string[] = [];
  const fetched = globalThis.fetch;
  globalThis.fetch = (async (url: string) => (posted.push(String(url)), new Response("{}"))) as typeof fetch;
  const focus = (chart: string | null) => setFocused(chart === null ? null : ({ chart } as Focused));
  try {
    for (const away of ["desk/d/chart/2", "desk/e/chart/1", null]) {
      posted.length = 0;
      focus(CHART);
      expect(startPick(CHART, rowOf({ start: time() }))).toBe(true);
      focus(CHART);
      focus(away);
      pickAt(1_705_680_000, 480.5);
      expect(posted).toEqual([]);
    }
    focus(CHART);
    expect(startPick(CHART, rowOf({ start: time() }))).toBe(true);
    focus(CHART);
    pickAt(1_705_680_000, 480.5);
    expect(posted).toEqual([`/verb/${CHART}/add_indicator`]);
  } finally {
    globalThis.fetch = fetched;
  }
});
