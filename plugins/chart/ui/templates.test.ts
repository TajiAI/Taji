import { expect, test } from "bun:test";
import { fixture } from "@taji/plugin/test";
import { placed, placeOf, toolStarsOf } from "./FavoriteDrawings";
import { starsOf, type CatalogRow } from "./Catalog";
import { applyChartPost, chartTemplateOf, chartTemplatesOf, droppedChart } from "./chartTemplates";
import { applyTemplate, availability, BUILT_INS, kept, namesOf, rawInterval, templateOf, templatesOf, UNMEASURED, wordsOf, type Bound } from "./templates";

const rows = fixture<{ rows: CatalogRow[] }>("wire/catalog.json").rows.filter((row) => row.kind === "indicator");
const definition = (name: string) => rows.find((row) => row.indicator.name === name)!.id;
const CHART = "desk/d1/chart/1";
const BOUND: Bound[] = [
  { id: "a", definition: { id: definition("volume"), params: { ma_length: 20 }, source: "Vol" } },
  { id: "b", definition: { id: definition("aroon"), params: { length: 21 }, source: "Aroon" } },
];

test("Save keeps the chart's indicators as bound, and the symbol and interval only when remembered", () => {
  const view = { symbol: "SPY", timeframe: "5m" };
  const plain = templateOf("Mine", BOUND, view, { symbol: false, interval: false });
  expect(plain).toEqual({ name: "Mine", indicators: [{ definition: definition("volume"), params: { ma_length: 20 } }, { definition: definition("aroon"), params: { length: 21 } }] });
  expect(templateOf("Mine", BOUND, view, { symbol: true, interval: true })).toMatchObject({ symbol: "SPY", interval: "5m" });
  expect(wordsOf(plain, rows)).toBe("Vol, Aroon");
  expect(kept([plain], { ...plain, indicators: [] })).toEqual([{ ...plain, indicators: [] }]);
});

/** A kernel that answers each post by `refuse` (a path to its status) else 200, and lists `listed` as the chart's indicators. */
const kernel = (refuse: Record<string, number> = {}, listed: string[] = []) => {
  const posted: { path: string; body: unknown }[] = [];
  return {
    posted,
    wire: {
      post: async ({ path, body }: { path: string; body: unknown }) => (posted.push({ path, body }), { status: refuse[path] ?? 200, body: { error: "bad_ask", reason: "refused" } }),
      ids: async () => listed,
    },
  };
};
const WAS = { symbol: "SPY", timeframe: "5m" };

test("Apply adds each of the template's indicators, sets the remembered symbol and interval, then removes the bound ones", async () => {
  const template = { name: "T", indicators: [{ definition: definition("rsi"), params: { length: 14 } }], symbol: "AAPL", interval: "1h" };
  const { posted, wire } = kernel();
  expect(await applyTemplate(CHART, BOUND, template, WAS, wire)).toBeNull();
  expect(posted).toEqual([
    { path: `${CHART}/add_indicator`, body: { definition: definition("rsi"), params: { length: 14 } } },
    { path: `${CHART}/set_symbol`, body: { symbol: "AAPL" } },
    { path: `${CHART}/set_timeframe`, body: { timeframe: "1h" } },
    { path: `${CHART}/remove_indicator`, body: { id: "a" } },
    { path: `${CHART}/remove_indicator`, body: { id: "b" } },
  ]);
  expect((await applyTemplate(CHART, [], { name: "T", indicators: [] }, WAS, kernel().wire))).toBeNull();
  expect([rawInterval("5m"), rawInterval("1h"), rawInterval("D")]).toEqual(["5", "60", "D"]);
});

test("a refused binding applies nothing: the ones added come off, the bound ones stay, the refusal is returned", async () => {
  const add = (name: string) => ({ definition: definition(name), params: {} });
  const template = { name: "T", indicators: [add("rsi"), add("cci"), add("aroon")], symbol: "AAPL" };
  const { posted, wire } = kernel({}, ["a", "b", "new1"]);
  // The second add is the one refused.
  let adds = 0;
  const refusing = { ...wire, post: async (post: { path: string; body: unknown }) => (post.path.endsWith("/add_indicator") && ++adds === 2 ? (posted.push(post), { status: 400, body: { error: "bad_ask", reason: "no cci" } }) : wire.post(post)) };
  expect(await applyTemplate(CHART, BOUND, template, WAS, refusing)).toEqual({ status: 400, body: { error: "bad_ask", reason: "no cci" } });
  expect(posted.map((one) => one.path.slice(CHART.length + 1))).toEqual(["add_indicator", "add_indicator", "remove_indicator"]);
  expect(posted.at(-1)!.body).toEqual({ id: "new1" });
});

test("a refused interval puts the symbol back and removes the added indicators, leaving the bound ones", async () => {
  const template = { name: "T", indicators: [{ definition: definition("rsi"), params: {} }], symbol: "AAPL", interval: "1h" };
  const { posted, wire } = kernel({ [`${CHART}/set_timeframe`]: 409 }, ["a", "b", "new1"]);
  expect((await applyTemplate(CHART, BOUND, template, WAS, wire))?.status).toBe(409);
  expect(posted.map((one) => [one.path.slice(CHART.length + 1), one.body])).toEqual([
    ["add_indicator", { definition: definition("rsi"), params: {} }],
    ["set_symbol", { symbol: "AAPL" }],
    ["set_timeframe", { timeframe: "1h" }],
    ["set_symbol", { symbol: "SPY" }],
    ["remove_indicator", { id: "new1" }],
  ]);
});

test("a bound indicator already gone is not a refusal; any other refusal of its removal is returned", async () => {
  const template = { name: "T", indicators: [] };
  expect(await applyTemplate(CHART, BOUND, template, WAS, kernel({ [`${CHART}/remove_indicator`]: 404 }).wire)).toBeNull();
  expect((await applyTemplate(CHART, BOUND, template, WAS, kernel({ [`${CHART}/remove_indicator`]: 409 }).wire))?.status).toBe(409);
});

test("a built-in applies when every indicator is in the catalog, at its defaults; else it says why not", () => {
  const named = (name: string) => availability(BUILT_INS.find((one) => one.name === name)!, rows);
  const oscillators = named("Oscillators");
  expect("template" in oscillators && oscillators.template.indicators).toEqual(
    ["volume", "stoch_rsi", "rsi", "cci"].map((name) => ({ definition: definition(name), params: rows.find((row) => row.indicator.name === name)!.indicator.defaults })),
  );
  for (const name of ["Bill Williams' 3 Lines", "Displaced EMA", "MA Exp Ribbon", "Volume Based"]) expect(named(name)).toEqual({ why: UNMEASURED });
  expect(BUILT_INS.find((one) => one.name === "Volume Based")!.words).not.toContain("Chaikin Money Flow");
  expect(named("Swing Trading")).toEqual({ why: "Needs Zig Zag, which Taji doesn't have" });
  expect(named("Dividends")).toEqual({ why: "Needs Dividend payout ratio % · FQ, which Taji doesn't have" });
  expect(availability(BUILT_INS.find((one) => one.name === "Oscillators")!, [])).toEqual({ why: "Needs Volume, which Taji doesn't have" });
});

test("storage of the wrong shape is dropped, never read as templates, stars or a place", () => {
  for (const held of [[null], {}, null, "x", [1, { name: 2 }]]) {
    expect([templatesOf(held), namesOf(held), starsOf(held), toolStarsOf(held), placeOf(held)]).toEqual([[], [], [], [], null]);
  }
  const good = { name: "T", indicators: [{ definition: "a", params: {} }] };
  expect(templatesOf([null, good, { name: "U", indicators: [null] }, {}])).toEqual([good]);
  expect([namesOf([null, "a"]), starsOf(["RSI", {}]), toolStarsOf([null, "ray"]), placeOf({ left: 1, top: 2 })]).toEqual([["a"], ["RSI"], ["ray"], { left: 1, top: 2 }]);
});

test("the favorites bar's kept place is held inside the window it renders in", () => {
  expect(placed({ left: 1200, top: 700 }, 100, 800, 600)).toEqual({ left: 700, top: 562 });
  expect(placed({ left: -5, top: -5 }, 100, 800, 600)).toEqual({ left: 0, top: 0 });
  expect(placed({ left: 300, top: 200 }, 100, 800, 600)).toEqual({ left: 300, top: 200 });
});

test("a chart template saves the pane's view, applies it in one set_view, and deletes by name", () => {
  const view = { style: "hollow_candles" as const, box: null, axis: "left" as const, settings: { background: "#131722", grid_v: false } };
  const saved = kept(kept([], chartTemplateOf("Dark", view)), chartTemplateOf("Plain", {}));
  expect(saved.map((one) => one.name)).toEqual(["Dark", "Plain"]);
  expect(saved[1]!.view).toEqual({ style: "candles", box: null, axis: "right", settings: {} });
  expect(chartTemplatesOf(JSON.parse(JSON.stringify(saved)))).toEqual(saved);
  const { path, body } = applyChartPost(CHART, saved[0]!);
  expect({ path, body }).toEqual({ path: `${CHART}/set_view`, body: view });
  expect(kept(saved, chartTemplateOf("Dark", {}))[0]!.view.style).toBe("candles");
  expect(droppedChart(saved, "Dark").map((one) => one.name)).toEqual(["Plain"]);
  expect(chartTemplatesOf([null, { name: "x", view: { style: "line", box: null, axis: "up", settings: {} } }, {}])).toEqual([]);
});

test("a chart template never carries the order, execution or alert lines: dropped on save and ignored on apply", () => {
  const hidden = { orders: false, executions: false, alert_lines: false, alert_active_only: false, background: "#131722" };
  const saved = chartTemplateOf("Quiet", { style: "candles", settings: hidden });
  expect(saved.view.settings).toEqual({ background: "#131722" });
  // A template kept before the rule still holds them: applying it posts none.
  const older = { name: "Old", view: { style: "candles" as const, box: null, axis: "right" as const, settings: hidden } };
  const body = applyChartPost(CHART, older).body as { settings: Record<string, unknown> };
  expect(body.settings).toEqual({ background: "#131722" });
});

test("a chart template keeps its box only for a box style, posted as kept on apply", () => {
  expect(chartTemplateOf("C", { style: "candles", box: 2 }).view.box).toBeNull();
  const renko = chartTemplateOf("R", { style: "renko", box: 2.5 });
  expect(renko.view.box).toBe(2.5);
  // The box as kept: the kernel snaps it to the tick (`view.box_size`), the window no longer does.
  expect((applyChartPost(CHART, { ...renko, view: { ...renko.view, box: 2.537 } }).body as { box: number }).box).toBe(2.537);
  expect((applyChartPost(CHART, { name: "L", view: { style: "line", box: 3, axis: "right", settings: {} } }).body as { box: unknown }).box).toBeNull();
});
