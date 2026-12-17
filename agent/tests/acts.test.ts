import { expect, test } from "bun:test";
import dataProducts from "../../engine/crates/taji/tests/fixtures/wire/data-products.json";
import { searchQuery, setSymbol, setView, type Post } from "../../packages/plugin/index";
import { undo } from "../../packages/plugin/ui/acts";
import * as acts from "../../plugins/chart/ui/acts";
import { alertShape, levelWords, noDrawingAlert } from "../../plugins/chart/ui/alerts";
import { defaultMessage, drawingMessage, phrase, WHENS } from "../../packages/kit/chart/alerts";
import type { DrawnObject } from "../../plugins/chart/ui/objects";
import { presetPosts } from "../../plugins/chart/ui/RangeBar";

const DESK = "01994f5c-8f00-7000-8000-00000000cafe";
const CHART = `desk/${DESK}/chart/1`;
const ID = "01994f5c-8f00-7000-8000-0000000e0001";
const STYLE: acts.Style = { color: "#538ae6", opacity: 1, width: "medium", line_style: "dashed" };

/** What a post puts on the wire: its patches are the window's alone. */
const wire = ({ path, body }: Post): Post => ({ path, body });

/** A post to the desk's watches verb, as an agent's `call` sends it. */
const watch = (verb: string, body: unknown): Post => ({ path: `desk/${DESK}/watches/${verb}`, body });
/** A post to pane 1's chart verb, as an agent's `call` sends it. */
const chart = (verb: string, body: unknown): Post => ({ path: `${CHART}/${verb}`, body });
/** A new drawing: desk-scoped unless the body names its scope. */
const draw = (body: Record<string, unknown>): Post => chart("add_annotation", { scope: { kind: "desk" }, ...body });
const patch = (patch: Record<string, unknown>): Post => chart("update_annotation", { id: ID, patch });

test("the alert dialog's Create, Save and line drag post the watches verbs' bodies", () => {
  const form: acts.AlertForm = {
    symbol: "SPY",
    when: "crosses",
    price: 700.0,
    upper: 700.0,
    trigger: "every",
    expires_utc: null,
    message: "",
    name: "",
    notify: { toast: true, sound: true, sound_secs: 0, schedule: "24/7" },
  };
  // The body `watches::adding` takes in its test `the_dialogs_body_is_taken`.
  const body = { symbol: "SPY", when: "crosses", price: 700.0, trigger: "every", expires_utc: null, message: "", name: "", notify: { toast: true, sound: true, sound_secs: 0, schedule: "24/7" } };
  expect(acts.addAlert(DESK, form)).toEqual({ path: `desk/${DESK}/watches/add`, body });
  expect(acts.addAlert(DESK, form)).toEqual(watch("add", body));
  const channel = { ...form, when: "entering_channel" as const, upper: 790 };
  expect(acts.addAlert(DESK, channel).body).toEqual({ ...body, when: "entering_channel", upper: 790 });
  // An edit names the price source, so one that was an indicator's becomes the price's.
  expect(acts.editAlert(DESK, ID, channel)).toEqual(watch("edit", { id: ID, ...body, when: "entering_channel", upper: 790, of: "price" }));
  expect(wire(acts.moveAlert(DESK, ID, "upper", 791))).toEqual(watch("edit", { id: ID, upper: 791 }));
  expect(wire(acts.pauseAlert(DESK, ID))).toEqual(watch("pause", { id: ID }));
  expect(wire(acts.restartAlert(DESK, ID, channel))).toEqual(acts.editAlert(DESK, ID, channel));
  expect(wire(acts.removeAlert(DESK, ID))).toEqual(watch("remove", { id: ID }));
  expect(acts.readAlerts(DESK)).toEqual(watch("read", {}));
  expect(acts.readAlerts(DESK, [ID])).toEqual(watch("read", { ids: [ID] }));
  expect(acts.readAlerts(DESK, [ID], 1_790_000_000)).toEqual(watch("read", { ids: [ID], at_utc: 1_790_000_000 }));
  expect(acts.clearAlertLog(DESK)).toEqual(watch("clear_log", {}));
  expect(WHENS.map(phrase)).toEqual(["Crossing", "Crossing Up", "Crossing Down", "Greater Than", "Less Than", "Entering Channel", "Exiting Channel", "Inside Channel", "Outside Channel", "Moving Up", "Moving Down", "Moving Up %", "Moving Down %"]);
  expect(defaultMessage("SPY", "crosses", 700.0, null)).toBe("SPY Crossing 700.00");
  expect(defaultMessage("SPY", "outside_channel", 710, 700.125)).toBe("SPY Outside Channel (Upper Bound: 710.00, Lower Bound: 700.125)");
  // A move and a second condition: the bodies the kernel's `an_and_fires_only_when_both_hold` takes, the messages it writes.
  const move = { ...form, when: "moving_up_pct" as const, value: 1, bars: 1, interval: "D", and: [] };
  const { price: _level, ...unpriced } = body;
  const moveBody = { ...unpriced, when: "moving_up_pct", value: 1, bars: 1, interval: "D" };
  expect(acts.addAlert(DESK, move)).toEqual(watch("add", moveBody));
  expect(acts.editAlert(DESK, ID, move)).toEqual(watch("edit", { id: ID, ...moveBody, of: "price", and: [] }));
  const both = { ...move, and: [{ when: "above" as const, price: 101, upper: 101 }] };
  expect(acts.addAlert(DESK, both).body).toEqual({ ...moveBody, and: [{ when: "above", price: 101 }] });
  expect(acts.addAlert(DESK, { ...form, interval: "D" }).body).toEqual(body);
  expect(defaultMessage("SPY", "moving_up_pct", null, null, { value: 1, bars: 1, interval: "D" })).toBe("SPY, 1D Moving Up 1% in 1 bar");
  expect(defaultMessage("SPY", "moving_up", null, null, { value: 1, bars: 3, interval: "D" })).toBe("SPY, 1D Moving Up 1.0000 in 3 bars");
  expect(defaultMessage("SPY", "moving_up_pct", null, null, { value: 1, bars: 1, interval: "D", and: [{ when: "above", price: 101 }] })).toBe(
    "SPY, 1D Moving Up 1% in 1 bar and Greater Than 101.00",
  );
});

test("an indicator condition posts its operands and the chart's interval, its words the kernel's", () => {
  const form: acts.AlertForm = {
    symbol: "SPY",
    when: "above",
    price: 70,
    upper: 70,
    interval: "D",
    trigger: "every",
    expires_utc: null,
    message: "",
    name: "",
    notify: acts.NOTIFY,
  };
  const rsi = { indicator: { name: "rsi", params: { length: 14 }, plot: "rsi" } };
  const ema = (period: number) => ({ indicator: { name: "ema", params: { period }, plot: "ema" } });
  const head = { symbol: "SPY", trigger: "every", expires_utc: null, message: "", name: "", notify: acts.NOTIFY };
  // The bodies `watches::tests::indicators` binds, the messages it writes.
  expect(acts.addAlert(DESK, { ...form, of: rsi })).toEqual(watch("add", { ...head, when: "above", of: rsi, price: 70, interval: "D" }));
  expect(acts.addAlert(DESK, { ...form, when: "crosses", kinds: { price: ema(20) } }).body).toEqual({ ...head, when: "crosses", price: ema(20), interval: "D" });
  expect(acts.editAlert(DESK, ID, { ...form, when: "crosses_up", of: ema(9), kinds: { price: ema(21) } })).toEqual(
    watch("edit", { id: ID, ...head, when: "crosses_up", of: ema(9), price: ema(21), interval: "D" }),
  );
  expect(acts.addAlert(DESK, { ...form, when: "inside_channel", of: rsi, upper: 80, kinds: { price: "price" } }).body).toEqual({
    ...head,
    when: "inside_channel",
    of: rsi,
    price: "price",
    upper: 80,
    interval: "D",
  });
  expect(defaultMessage("SPY", "above", 70, null, { of: rsi, interval: "D" })).toBe("rsi (14) Greater Than 70.00 on SPY, 1D");
  expect(defaultMessage("SPY", "crosses", ema(20), null, { interval: "D" })).toBe("SPY, 1D Crossing ema (20)");
  expect(defaultMessage("SPY", "crosses_up", ema(21), null, { of: ema(9), interval: "D" })).toBe("ema (9) Crossing Up ema (21) on SPY, 1D");
  expect(defaultMessage("SPY", "moving_up_pct", null, null, { of: ema(5), value: 1, bars: 3, interval: "D" })).toBe("ema (5) Moving Up 1% in 3 bars on SPY, 1D");
  // The window names a plot by its legend's words; the kernel's fallback sorts the params by key.
  const titled = { indicator: { ...rsi.indicator, title: "RSI (14, close)" } };
  expect(defaultMessage("SPY", "crosses", "price", null, { of: titled, interval: "5" })).toBe("RSI (14, close) Crossing Price on SPY, 5");
  expect(defaultMessage("SPY", "above", 0, null, { of: { indicator: { name: "macd", params: { fast: 12, slow: 26, signal: 9 }, plot: "macd" } }, interval: "D" })).toBe(
    "macd (12, 9, 26) Greater Than 0.00 on SPY, 1D",
  );
});

test("a drawing's alert posts its id and the chart's interval, its kind's words the kernel's", () => {
  const form: acts.AlertForm = {
    symbol: "SPY",
    drawing: ID,
    when: "crosses",
    price: 700.0,
    upper: 700.0,
    interval: "D",
    trigger: "every",
    expires_utc: null,
    message: "",
    name: "",
    notify: { toast: true, sound: true, sound_secs: 0, schedule: "24/7" },
  };
  // The body `watches::tests::drawings` binds.
  const body = { symbol: "SPY", drawing: ID, when: "crosses", interval: "D", trigger: "every", expires_utc: null, message: "", name: "", notify: { toast: true, sound: true, sound_secs: 0, schedule: "24/7" } };
  expect(acts.addAlert(DESK, form)).toEqual(watch("add", body));
  expect(acts.editAlert(DESK, ID, { ...form, and: [] })).toEqual(watch("edit", { id: ID, ...body, and: [] }));
  // `Condition::words`, as the kernel's tests pin them.
  expect(drawingMessage("SPY", "D", "crosses", "trend_line")).toBe("SPY, 1D Crossing trendline");
  expect(drawingMessage("SPY", "D", "entering_channel", "parallel_channel")).toBe("SPY, 1D Entering Channel (Upper Bound: parallel channel, Lower Bound: parallel channel)");
  expect(drawingMessage("SPY", "1m", "exiting_channel", "rectangle")).toBe("SPY, 1m Exiting rectangle");
  expect(drawingMessage("SPY", "1m", "below", "rectangle")).toBe("SPY, 1m Less Than rectangle");
  expect(drawingMessage("SPY", "1m", "crosses", "vertical_line")).toBe("SPY, 1m Crossing vertical line");
  const stroke = { id: ID, label: null, color: "#fff", opacity: 1, dashed: false, dotted: false, width: 1 } as unknown as DrawnObject;
  const point = { i: 0, price: 1 };
  const shapes = [
    { kind: "trendline", a: point, b: point, extendLeft: false, extendRight: false },
    { kind: "trendline", a: point, b: point, extendLeft: true, extendRight: false },
    { kind: "trendline", a: point, b: point, extendLeft: true, extendRight: true },
    { kind: "horizontal", price: 1 },
    { kind: "drawing", tool: "horizontal_ray", points: [point], levels: [], fit: [], r: null },
    { kind: "drawing", tool: "parallel_channel", points: [point, point, point], levels: [], fit: [], r: null },
    { kind: "rectangle", a: point, b: point },
    { kind: "vertical", i: 0 },
    { kind: "drawing", tool: "arrow", points: [point, point], levels: [], fit: [], r: null },
    { kind: "fib", a: point, b: point, levels: [0, 1], extendRight: false },
  ].map((one) => alertShape({ ...stroke, ...one } as DrawnObject));
  // A vertical line's level is its time in the display zone's words, a band its bounds.
  expect(levelWords({ time: 1_709_307_000 }, String, (utc) => `zoned ${utc}`)).toBe("zoned 1709307000");
  expect(levelWords({ upper: 2, lower: 1 }, (price) => price.toFixed(2), String)).toBe("2.00 – 1.00");
  const trend = { ...stroke, kind: "trendline", a: point, b: point, extendLeft: false, extendRight: false } as DrawnObject;
  expect(noDrawingAlert(trend, false)).toBeNull();
  expect(noDrawingAlert(trend, true)).toBe("Alerts on drawings need a time-based chart");
  expect(shapes).toEqual(["trend_line", "ray", "extended_line", "horizontal_line", "horizontal_ray", "parallel_channel", "rectangle", "vertical_line", null, null]);
});

test("each chart act posts its chart verb's body", () => {
  expect(acts.addIndicator(CHART, "ema@1", { period: 20 })).toEqual(
    chart("add_indicator", { definition: "ema@1", params: { period: 20 } }),
  );
  expect(acts.updateIndicator(CHART, ID, { params: { period: 50 } })).toEqual(chart("update_indicator", { id: ID, params: { period: 50 } }));
  const style = { plots: { rsi: { color: "#cd568b80", width: 2 } } };
  expect(acts.updateIndicator(CHART, ID, { params: { period: 50, style } })).toEqual(chart("update_indicator", { id: ID, params: { period: 50, style } }));
  // The settings dialog's preview and Ok: the update with the window's own `preview` and `was` beside it.
  expect(acts.updateIndicator(CHART, ID, { params: { period: 50 }, preview: true })).toEqual({ ...chart("update_indicator", { id: ID, params: { period: 50 } }), body: { id: ID, params: { period: 50 }, preview: true } });
  expect(acts.updateIndicator(CHART, ID, { params: { period: 50 }, was: { period: 9 } }).body).toEqual({ id: ID, params: { period: 50 }, was: { period: 9 } });
  expect(wire(acts.removeIndicator(CHART, ID))).toEqual(chart("remove_indicator", { id: ID }));
  const primitive = { kind: "horizontal", payload: { anchor: { kind: "price_only", price: 184 } } };
  expect(acts.addHorizontal(CHART, 184, STYLE, "Range high")).toEqual(
    draw({ primitive, style: STYLE, label: "Range high" }),
  );
  expect(acts.addHorizontal(CHART, 184, STYLE)).toEqual(draw({ primitive, style: STYLE }));
  expect(acts.restyle(CHART, ID, STYLE)).toEqual(patch({ style: STYLE }));
  const a: acts.TimePrice = { kind: "time_price", time: 1_790_000_000, price: 182.1 };
  const b: acts.TimePrice = { kind: "time_price", time: 1_790_003_000, price: 184.4 };
  expect(acts.addTrendline(CHART, a, b, STYLE)).toEqual(
    draw({
      primitive: { kind: "trendline", payload: { a, b, extend_left: false, extend_right: false } },
      style: STYLE,
    }),
  );
  expect(acts.addRectangle(CHART, a, b, STYLE)).toEqual(
    draw({ primitive: { kind: "rectangle", payload: { a, b } }, style: STYLE }),
  );
  const anchors: acts.Anchors = { kind: "rectangle", payload: { a, b } };
  expect(acts.setAnchors(CHART, ID, anchors)).toEqual(chart("set_anchors", { id: ID, anchors }));
  const level: acts.Anchors = { kind: "horizontal", payload: { anchor: { kind: "price_only", price: 183 } } };
  expect(acts.setAnchors(CHART, ID, level)).toEqual(chart("set_anchors", { id: ID, anchors: level }));
  const vertical: acts.Anchors = { kind: "vertical", payload: { anchor: { kind: "time_only", time: 1_790_000_000 } } };
  expect(acts.addDrawing(CHART, vertical, STYLE)).toEqual(draw({ primitive: vertical, style: STYLE }));
  expect(acts.addDrawing(CHART, { kind: "trendline", payload: { a, b } }, STYLE, { extend: { left: true, right: false } })).toEqual(
    draw({
      primitive: { kind: "trendline", payload: { a, b, extend_left: true, extend_right: false } },
      style: STYLE,
    }),
  );
  const levels = [0, 0.236, 0.382, 0.5, 0.618, 0.786, 1, 1.618, 2.618, 3.618, 4.236];
  expect(acts.addFib(CHART, a, b, STYLE)).toEqual(
    draw({ primitive: { kind: "fib_retracement", payload: { a, b, levels, extend_right: true } }, style: STYLE }),
  );
  expect(acts.addText(CHART, a, "Breakout?", STYLE)).toEqual(
    draw({ primitive: { kind: "text", payload: { anchor: a } }, style: STYLE, label: "Breakout?" }),
  );
  expect(acts.relabel(CHART, ID, "Breakout")).toEqual(patch({ label: { set: "Breakout" } }));
  expect(wire(acts.regroup(CHART, ID, "Group 1"))).toEqual(patch({ group: { set: "Group 1" } }));
  expect(wire(acts.regroup(CHART, ID, null))).toEqual(patch({ group: "clear" }));
  expect(wire(acts.restack(CHART, ID, 2))).toEqual(patch({ z_index: 2 }));
  const pinned = acts.addDrawing(CHART, vertical, STYLE, { scope: "pane", group: "Group 1" });
  expect(pinned.body).toEqual({ primitive: vertical, style: STYLE, scope: { kind: "pane", pane_id: 1 } });
  const note: acts.Anchors = { kind: "text", payload: { anchor: a } };
  expect(acts.addDrawing(CHART, note, STYLE, { label: "Breakout?" })).toEqual(acts.addText(CHART, a, "Breakout?", STYLE));
  expect(acts.addDrawing(CHART, { kind: "fib_retracement", payload: { a, b } }, STYLE)).toEqual(acts.addFib(CHART, a, b, STYLE));
  const c = { kind: "time_price" as const, time: 1_790_003_600, price: 186 };
  const channel: acts.Anchors = { kind: "drawing", payload: { points: [a, b, c] } };
  expect(acts.addDrawing(CHART, channel, STYLE, { tool: "parallel_channel" })).toEqual(
    draw({ primitive: { kind: "drawing", payload: { tool: "parallel_channel", points: [a, b, c] } }, style: STYLE }),
  );
  expect(acts.addDrawing(CHART, channel, STYLE, { tool: "fib_channel" })).toEqual(
    draw({ primitive: { kind: "drawing", payload: { tool: "fib_channel", points: [a, b, c], levels } }, style: STYLE }),
  );
  expect(acts.setAnchors(CHART, ID, channel)).toEqual(chart("set_anchors", { id: ID, anchors: channel }));
  expect(acts.setAnchors(CHART, ID, vertical)).toEqual(chart("set_anchors", { id: ID, anchors: vertical }));
  expect(acts.deleteObject(CHART, ID)).toEqual(chart("delete_object", { id: ID }));
  expect(undo(DESK, false)).toEqual({ path: `desk/${DESK}/chart/undo`, body: {} });
  expect(undo(DESK, true)).toEqual({ path: `desk/${DESK}/chart/redo`, body: {} });
  expect(wire(setSymbol(CHART, "MSFT"))).toEqual(chart("set_symbol", { symbol: "MSFT" }));
  expect(wire(setView(CHART, { scale: "log", box: null, compare: ["SPY"] }))).toEqual(
    chart("set_view", { scale: "log", box: null, compare: ["SPY"] }),
  );
  expect(wire(setView(CHART, { link: "leaf" }))).toEqual(chart("set_view", { link: "leaf" }));
  expect(wire(setView(CHART, { link: null }))).toEqual(chart("set_view", { link: null }));
  const panes = [{ main: true, indicators: [], share: 2, collapsed: false, maximized: false }, { main: false, indicators: [ID], share: 1, collapsed: true, maximized: false }];
  expect(wire(setView(CHART, { panes }))).toEqual(chart("set_view", { panes }));
});

test("a position adds with its side, copies with it, and stages as a limit at its entry with one bracket pair, in one post", () => {
  const entry: acts.TimePrice = { kind: "time_price", time: 1_790_000_000, price: 184.8 };
  const payload = { entry, end: { kind: "time_only" as const, time: 1_790_006_000 }, stop: 183.9, target: 186.2 };
  const added = acts.addPosition(CHART, "short", entry, 1_790_006_000, 183.9, 186.2, STYLE);
  expect(added).toEqual(draw({ primitive: { kind: "position", payload: { side: "short", ...payload } }, style: STYLE }));
  expect(acts.addDrawing(CHART, { kind: "position", payload }, STYLE, { side: "short" })).toEqual(added);
  const anchors: acts.Anchors = { kind: "position", payload };
  expect(acts.setAnchors(CHART, ID, anchors)).toEqual(chart("set_anchors", { id: ID, anchors }));
  const ACCT = "alpaca_paper_1";
  const pairs = [{ take: "186.20", stop: "183.90" }];
  expect(acts.stagePosition(ACCT, { id: ID, symbol: "AAPL", side: "long", entry: 184.8, stop: 183.9, target: 186.2 }, 185.034, 2, false)).toEqual({
    path: `trading/${ACCT}/draft/stage`,
    body: { symbol: "AAPL", object: ID, price: "184.80", spot: "185.03", side: "buy", order_type: "limit", live: false, pairs },
  });
  expect((acts.stagePosition(ACCT, { id: ID, symbol: "AAPL", side: "short", entry: 184.8, stop: 186.2, target: 183.9 }, 185, 2, true, { unit: "$", text: "250" }).body as object)).toMatchObject({
    side: "sell",
    live: true,
    risk_budget: "250",
  });
  expect(acts.repricePosition(ACCT, "r1", { entry: 184.8, stop: 183.9, target: 186.2 }, 2)).toEqual({ path: `trading/${ACCT}/draft/edit`, body: { rev: "r1", price: "184.80", pairs } });
});

test("the symbol search is a get/search read, every class or one, in a word it takes", () => {
  const search = dataProducts.find((row) => row.product === "search")!;
  expect(search.takes).toContain("search");
  expect(searchQuery("AA B")).toBe("search=AA%20B");
  expect(searchQuery("SPX", "index")).toBe("class=index&search=SPX");
});

test("a range preset posts its timeframe, then its window", () => {
  const posts = (timeframe: string, from: number, to: number) => [chart("set_timeframe", { timeframe }), chart("set_visible_range", { from, to })];
  // Wed 2026-09-30 19:45 UTC: 1D from that day's start, 5D four weekdays before it, YTD from New Year, All from the earliest.
  const last = Date.UTC(2026, 8, 30, 19, 45) / 1000;
  const day = (m: number, d: number, y = 2026) => Date.UTC(y, m - 1, d) / 1000;
  expect(presetPosts(CHART, "1D", last).map(wire)).toEqual(posts("1m", day(9, 30), last));
  expect(presetPosts(CHART, "5D", last).map(wire)).toEqual(posts("5m", day(9, 24), last));
  expect(presetPosts(CHART, "3M", last)[1]!.body).toEqual({ from: Date.UTC(2026, 5, 30, 19, 45) / 1000, to: last });
  expect(presetPosts(CHART, "YTD", last).map(wire)).toEqual(posts("D", day(1, 1), last));
  expect(presetPosts(CHART, "5Y", last)[1]!.body).toEqual({ from: Date.UTC(2021, 8, 30, 19, 45) / 1000, to: last });
  expect(presetPosts(CHART, "All", last).map(wire)).toEqual(posts("M", 0, last));
  expect(presetPosts(CHART, "1D", last).map((post) => post.path)).toEqual([`${CHART}/set_timeframe`, `${CHART}/set_visible_range`]);
  expect(wire(acts.setTimeframe(CHART, "W"))).toEqual(chart("set_timeframe", { timeframe: "W" }));
  expect(acts.setVisibleRange(CHART, 1, 2)).toEqual(chart("set_visible_range", { from: 1, to: 2 }));
});
