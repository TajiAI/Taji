import { expect, test } from "bun:test";
import type { DrawingValue } from "./figures";
import type { Row } from "@taji/plugin";
import { pressAct } from "./gesture";
import { annotations, barTime, drawnObjects, grabAt, handlesOf, hitObject, indexAt, moved, onBody, overObject, paintedObjects, reorder, reshaped, strokeOf, type DrawnObject, type ObjectBody, type ObjectRow } from "./objects";

const rows: Row[] = [0, 1, 2, 3].map((i) => ({
  t: 1_700_000_000 + i * 60,
  o: 10,
  h: 12,
  l: 9,
  c: 11,
  v: 1,
}));

const line = { hline: "#dad2c4", stroke: 1.5 };
const row = (id: string, kind: string): ObjectRow => ({ id, kind, node: `x/${id}` });
const at = (time: number, price: number) => ({ kind: "time_price", time, price });

test("the kernel's packed colour and pixel width become what the page strokes", () => {
  // 0xFFE2B063 — the alpha byte multiplies `opacity`, the kernel's own rule.
  expect(strokeOf({ color: 4_293_046_371, width: 2, line_style: "solid", opacity: 1 }, line)).toEqual({
    color: "#e2b063",
    opacity: 1,
    dashed: false,
    width: 2,
  });
  const half = strokeOf({ color: 0x80_5f_b8_d9, width: 1, line_style: "dashed", opacity: 0.5 }, line);
  expect(half.color).toBe("#5fb8d9");
  expect(half.dashed).toBe(true);
  expect(half.opacity).toBeCloseTo((128 / 255) * 0.5, 5);
  // A kernel that answers in words maps to the same pixels.
  expect(strokeOf({ color: "#fff", width: "thick" }, line).width).toBe(2.5);
  expect(strokeOf(undefined, line).width).toBe(1.5);
});

test("a time between two bars lands between their indices, and past the ends extrapolates", () => {
  expect(indexAt(rows, rows[2]!.t)).toBe(2);
  expect(indexAt(rows, rows[1]!.t + 30)).toBeCloseTo(1.5, 6);
  expect(indexAt(rows, rows[0]!.t - 120)).toBeCloseTo(-2, 6);
  expect(indexAt(rows, rows[3]!.t + 60)).toBeCloseTo(4, 6);
  expect(indexAt([], 1)).toBe(0);
});

test("each kind draws in its own shape, and an unknown one is counted rather than guessed", () => {
  const bodies: ObjectBody[] = [
    { primitive: { kind: "horizontal", payload: { anchor: { kind: "price_only", price: 240 } } }, label: "walk level" },
    {
      primitive: {
        kind: "trendline",
        payload: { a: at(rows[0]!.t, 237), b: at(rows[3]!.t, 250), extend_right: true },
      },
    },
    { primitive: { kind: "rectangle", payload: { a: at(rows[1]!.t, 230), b: at(rows[2]!.t, 260) } } },
    { primitive: { kind: "fibonacci", payload: {} } },
  ];
  const drawn = drawnObjects(
    rows,
    [row("a", "horizontal"), row("b", "trendline"), row("c", "rectangle"), row("d", "fibonacci")],
    bodies,
    line,
  );
  expect(drawn.unknown).toBe(1);
  expect(drawn.objects.map((o) => o.kind)).toEqual(["horizontal", "trendline", "rectangle"]);
  expect(drawn.objects[0]).toMatchObject({ kind: "horizontal", price: 240, label: "walk level" });
  expect(drawn.objects[1]).toMatchObject({
    kind: "trendline",
    a: { i: 0, price: 237 },
    b: { i: 3, price: 250 },
    extendLeft: false,
    extendRight: true,
  });
  expect(drawn.objects[2]).toMatchObject({ kind: "rectangle", a: { i: 1, price: 230 }, b: { i: 2, price: 260 } });
});

test("an object whose body has not been read yet is neither drawn nor unknown", () => {
  expect(drawnObjects(rows, [row("a", "horizontal")], [undefined], line)).toEqual({ objects: [], unknown: 0 });
});

test("only annotations are read as object bodies; a trading line's node is the trading tree's", () => {
  const listed: ObjectRow[] = [
    { id: "7", kind: "horizontal", node: "desk/d1/chart/1/objects/7" },
    { id: "8", kind: "trendline", node: "desk/d1/chart/2/objects/8" },
    { id: "o1", kind: "order", node: "trading/alpaca_paper_999000002/orders/o1" },
  ];
  expect(annotations(listed).map((o) => o.node)).toEqual(["desk/d1/chart/1/objects/7", "desk/d1/chart/2/objects/8"]);
});

const stroke = { color: "#fff", opacity: 1, dashed: false, width: 1, label: null };
// 10 px a bar, 10 px a dollar, price 0 at y 100.
const scales = { x: (i: number) => i * 10, y: (p: number) => 100 - p * 10, i0: 0, i1: 20 };
const trend: DrawnObject = { ...stroke, id: "t", kind: "trendline", a: { i: 0, price: 0 }, b: { i: 10, price: 5 }, extendLeft: false, extendRight: false };
const box: DrawnObject = { ...stroke, id: "r", kind: "rectangle", a: { i: 2, price: 2 }, b: { i: 6, price: 6 } };

test("a click within 5 px of a stroke picks its drawing; the inside of a rectangle and past a segment's end pick nothing", () => {
  expect(hitObject([trend], 50, 100 - 25 - 4, scales)).toBe("t");
  expect(hitObject([trend], 150, 100 - 75, scales)).toBeNull();
  expect(hitObject([{ ...trend, extendRight: true }], 150, 100 - 75, scales)).toBe("t");
  expect(hitObject([box], 40, 100 - 60 + 3, scales)).toBe("r");
  expect(hitObject([box], 40, 100 - 40, scales)).toBeNull();
  expect(hitObject([{ ...stroke, id: "h", kind: "horizontal", price: 3 }], 999, 72, scales)).toBe("h");
});

test("a rectangle reshapes by any corner, its opposite one fixed", () => {
  expect(handlesOf(box)).toHaveLength(4);
  expect(handlesOf(trend)).toEqual([trend.a, trend.b]);
  const moved = reshaped(box, 2, { i: 1, price: 8 });
  expect(moved.kind === "rectangle" && [moved.a, moved.b]).toEqual([{ i: 1, price: 2 }, { i: 6, price: 8 }]);
  const end = reshaped(trend, 1, { i: 12, price: 4 });
  expect(end.kind === "trendline" && end.b).toEqual({ i: 12, price: 4 });
});

test("a whole bar's time round-trips through indexAt, inside the bars and past either end", () => {
  for (const i of [-2, 0, 1.5, 2, 3, 5]) expect(indexAt(rows, barTime(rows, i))).toBeCloseTo(i, 6);
});

test("a pick past the last bar takes the projected future bar's time, not the last bar's", () => {
  expect(barTime(rows, Math.round(5.4))).toBe(1_700_000_000 + 5 * 60);
  expect(barTime(rows, Math.round(-1.2))).toBe(1_700_000_000 - 60);
});

test("past the last bar a time steps on the bars' usual gap, not a weekend's", () => {
  const day = 86_400;
  const thu = 1_700_000_000;
  const daily: Row[] = [0, 1, 2, 3, 4, 7].map((d) => ({ t: thu + d * day, o: 10, h: 12, l: 9, c: 11, v: 1 }));
  const monday = daily.at(-1)!.t;
  expect(barTime(daily, daily.length - 1 + 5)).toBe(monday + 5 * day);
  expect(indexAt(daily, monday + 5 * day)).toBeCloseTo(daily.length - 1 + 5, 6);
});

test("a selected drawing is grabbed by its stroke, a rectangle anywhere inside too", () => {
  expect(onBody(trend, 50, 100 - 25 - 4, scales)).toBe(true);
  expect(onBody(trend, 50, 40, scales)).toBe(false);
  expect(onBody(box, 40, 100 - 40, scales)).toBe(true);
  expect(onBody(box, 90, 100 - 40, scales)).toBe(false);
});

test("a reshape paints the drawing once, where it is dragged: in place of the original for a handle drag and a whole move, beside it for a clone", () => {
  const objects = [trend, box];
  for (const shape of [reshaped(trend, 1, { i: 12, price: 4 }), moved(trend, 3, (p) => p + 1)]) expect(paintedObjects(objects, { base: trend, shape, clone: false })).toEqual([shape, box]);
  const clone = moved(trend, 3, (p) => p + 1);
  expect(paintedObjects(objects, { base: trend, shape: clone, clone: true })).toEqual([trend, box, clone]);
  expect(paintedObjects(objects, { base: trend, shape: trend, clone: true })).toEqual(objects);
  expect(paintedObjects(objects, null)).toEqual(objects);
});

test("a move shifts every anchor by the same bars and the same price step", () => {
  const up = (p: number) => p + 1.5;
  const t = moved(trend, 3, up);
  expect(t.kind === "trendline" && [t.a, t.b]).toEqual([{ i: 3, price: 1.5 }, { i: 13, price: 6.5 }]);
  const r = moved(box, -2, up);
  expect(r.kind === "rectangle" && [r.a, r.b]).toEqual([{ i: 0, price: 3.5 }, { i: 4, price: 7.5 }]);
});

test("a vertical line is drawn at its time's index, picked by its stroke, and moves by bars", () => {
  const body: ObjectBody = { primitive: { kind: "vertical", payload: { anchor: { kind: "time_only", time: rows[2]!.t } } } };
  const [v] = drawnObjects(rows, [row("v", "vertical")], [body], line).objects;
  expect(v).toMatchObject({ kind: "vertical", i: 2 });
  expect(hitObject([v!], 22, 0, scales)).toBe("v");
  expect(hitObject([v!], 30, 0, scales)).toBeNull();
  const m = moved(v!, 3, (p) => p);
  expect(m.kind === "vertical" && m.i).toBe(5);
  expect(handlesOf(v!)).toEqual([]);
});

test("a fib reads its levels and is picked by any level, past its later end only when extended", () => {
  const body: ObjectBody = {
    primitive: { kind: "fib_retracement", payload: { a: at(rows[0]!.t, 10), b: at(rows[3]!.t, 0), levels: [0, 0.5, 1], extend_right: false } },
  };
  const [f] = drawnObjects(rows, [row("f", "fib_retracement")], [body], line).objects;
  expect(f).toMatchObject({ kind: "fib", a: { i: 0, price: 10 }, b: { i: 3, price: 0 }, levels: [0, 0.5, 1], extendRight: false });
  // The 0.5 level is price 5, y 50; it runs x 0–30.
  expect(hitObject([f!], 20, 52, scales)).toBe("f");
  expect(hitObject([f!], 20, 70, scales)).toBeNull();
  expect(hitObject([f!], 100, 50, scales)).toBeNull();
  expect(hitObject([{ ...f!, extendRight: true } as DrawnObject], 100, 50, scales)).toBe("f");
  expect(handlesOf(f!)).toEqual([{ i: 0, price: 10 }, { i: 3, price: 0 }]);
  const m = moved(f!, 2, (p) => p + 1);
  expect(m.kind === "fib" && [m.a, m.b, m.levels]).toEqual([{ i: 2, price: 11 }, { i: 5, price: 1 }, [0, 0.5, 1]]);
});

test("a text sits at its point, is picked near it, and moves by bars and price", () => {
  const body: ObjectBody = { label: "Breakout?", primitive: { kind: "text", payload: { anchor: at(rows[1]!.t, 4) } } };
  const [t] = drawnObjects(rows, [row("x", "text")], [body], line).objects;
  expect(t).toMatchObject({ kind: "text", at: { i: 1, price: 4 }, label: "Breakout?" });
  expect(hitObject([t!], 13, 60, scales)).toBe("x");
  expect(hitObject([t!], 30, 60, scales)).toBeNull();
  expect(handlesOf(t!)).toEqual([]);
  const m = moved(t!, 1, (p) => p - 1);
  expect(m.kind === "text" && m.at).toEqual({ i: 2, price: 3 });
});

test("a position reads its side and prices, is picked in either zone, and keeps its side's order under each handle", () => {
  const body: ObjectBody = {
    primitive: {
      kind: "position",
      payload: { side: "long", entry: at(rows[0]!.t, 5), end: { kind: "time_only", time: rows[3]!.t }, stop: 4, target: 7 },
    },
  };
  const [p] = drawnObjects(rows, [row("p", "position")], [body], line).objects;
  expect(p).toMatchObject({ kind: "position", side: "long", entry: { i: 0, price: 5 }, end: 3, stop: 4, target: 7 });
  // The box runs x 0–30; the target zone y 30–50, the stop zone 50–60.
  expect(hitObject([p!], 15, 40, scales)).toBe("p");
  expect(hitObject([p!], 15, 55, scales)).toBe("p");
  expect(hitObject([p!], 15, 25, scales)).toBeNull();
  expect(hitObject([p!], 40, 40, scales)).toBeNull();
  expect(handlesOf(p!)).toEqual([{ i: 0, price: 5 }, { i: 0, price: 4 }, { i: 0, price: 7 }, { i: 3, price: 5 }]);
  const long = p as Extract<DrawnObject, { kind: "position" }>;
  // The entry stays a tick inside the stop and target, and a bar before the end.
  expect(reshaped(long, 0, { i: 5, price: 9 }, 0.5)).toMatchObject({ entry: { i: 2, price: 6.5 } });
  expect(reshaped(long, 1, { i: 0, price: 6 }, 0.5)).toMatchObject({ stop: 4.5, target: 7 });
  expect(reshaped(long, 2, { i: 0, price: 3 }, 0.5)).toMatchObject({ stop: 4, target: 5.5 });
  expect(reshaped(long, 3, { i: -1, price: 0 }, 0.5)).toMatchObject({ end: 1, entry: { i: 0, price: 5 } });
  const short = { ...long, side: "short" as const, stop: 7, target: 4 };
  expect(reshaped(short, 1, { i: 0, price: 3 }, 0.5)).toMatchObject({ stop: 5.5 });
  expect(reshaped(short, 2, { i: 0, price: 6 }, 0.5)).toMatchObject({ target: 4.5 });
  expect(moved(long, 2, (price) => price + 1)).toMatchObject({ entry: { i: 2, price: 6 }, end: 5, stop: 5, target: 8, side: "long" });
});

test("a drawing reads its tool and points, is refused off its tool's count, picked by any line, and moves every point", () => {
  const channel: ObjectBody = {
    primitive: { kind: "drawing", payload: { tool: "parallel_channel", points: [at(rows[0]!.t, 0), at(rows[2]!.t, 2), at(rows[1]!.t, 5)] } },
  };
  const short: ObjectBody = { primitive: { kind: "drawing", payload: { tool: "parallel_channel", points: [at(rows[0]!.t, 0)] } } };
  const unknown: ObjectBody = { primitive: { kind: "drawing", payload: { tool: "pitchfork", points: [] } } };
  const drawn = drawnObjects(rows, [row("c", "drawing"), row("s", "drawing"), row("u", "drawing")], [channel, short, unknown], line);
  expect(drawn.unknown).toBe(2);
  const [c] = drawn.objects;
  expect(c).toMatchObject({ kind: "drawing", tool: "parallel_channel", points: [{ i: 0, price: 0 }, { i: 2, price: 2 }, { i: 1, price: 5 }] });
  // The upper line runs 4 above the first: price 4 at bar 0, y 60.
  expect(hitObject([c!], 1, 60, scales)).toBe("c");
  expect(hitObject([c!], 1, 20, scales)).toBeNull();
  expect(handlesOf(c!)).toHaveLength(3);
  const m = moved(c!, 1, (p) => p + 1);
  expect(m.kind === "drawing" && m.points).toEqual([{ i: 1, price: 1 }, { i: 3, price: 3 }, { i: 2, price: 6 }]);
  const regression: ObjectBody = { primitive: { kind: "drawing", payload: { tool: "regression_trend", points: [at(rows[0]!.t, 0), at(rows[3]!.t, 0)] } } };
  // Its lines are the kernel's (`drawings/values`): none drawn until its row lands, then at its prices, its span's bars.
  const [bare] = drawnObjects(rows, [row("r", "drawing")], [regression], line).objects;
  expect(bare!.kind === "drawing" && bare!.fit).toEqual([]);
  const value: DrawingValue = { id: "r", tool: "regression_trend", from: rows[0]!.t, to: rows[3]!.t, base: [1, 4], upper: [2, 5], lower: [0, 3], pearson_r: 0.9 };
  const [r] = drawnObjects(rows, [row("r", "drawing")], [regression], line, indexAt, new Map([["r", value]])).objects;
  expect(r!.kind === "drawing" && r!.fit).toEqual([
    { i: 0, price: 1 },
    { i: 3, price: 4 },
    { i: 0, price: 2 },
    { i: 3, price: 5 },
    { i: 0, price: 0 },
    { i: 3, price: 3 },
  ]);
  expect(r!.kind === "drawing" && r!.r).toBe(0.9);
});

test("the hover's hand is on what a press grabs: a line's body, a rectangle's border, a fib's level, a position's edge; never inside a box or on a locked drawing", () => {
  const free = () => false;
  const hline: DrawnObject = { ...stroke, id: "h", kind: "horizontal", price: 3 };
  const fib: DrawnObject = { ...stroke, id: "f", kind: "fib", a: { i: 0, price: 10 }, b: { i: 3, price: 0 }, levels: [0, 0.5, 1], extendRight: false };
  const position: DrawnObject = { ...stroke, id: "p", kind: "position", side: "long", entry: { i: 0, price: 5 }, end: 3, stop: 4, target: 7 };
  expect(overObject([trend], 50, 100 - 25 - 4, scales, free)).toBe("t");
  expect(overObject([hline], 999, 72, scales, free)).toBe("h");
  expect(overObject([box], 40, 100 - 60 + 3, scales, free)).toBe("r");
  expect(overObject([fib], 20, 52, scales, free)).toBe("f");
  expect(overObject([position], 15, 100 - 70 + 2, scales, free)).toBe("p");
  expect(overObject([box], 40, 100 - 40, scales, free)).toBeNull();
  expect(overObject([fib], 20, 70, scales, free)).toBeNull();
  expect(overObject([position], 15, 40, scales, free)).toBeNull();
  expect(overObject([trend], 50, 100 - 25 - 4, scales, (id) => id === "t")).toBeNull();
});

test("a press grabs what the hand shows: an unselected line's body moves rather than pans, the selected one anywhere on its body, Cmd/Ctrl clones even a locked one", () => {
  const free = () => false;
  const locked = (id: string) => id === "t";
  const onLine: [number, number] = [50, 100 - 25 - 4];
  expect(grabAt([trend, box], undefined, null, ...onLine, scales, false, free)).toBe(trend);
  expect(pressAct(false, false, grabAt([trend, box], undefined, null, ...onLine, scales, false, free) !== undefined)).toBe("move");
  expect(grabAt([trend, box], undefined, null, 40, 100 - 40, scales, false, free)).toBeUndefined();
  expect(grabAt([trend, box], box, null, 40, 100 - 40, scales, false, free)).toBe(box);
  expect(grabAt([trend], undefined, null, ...onLine, scales, false, locked)).toBeUndefined();
  expect(grabAt([trend], undefined, null, ...onLine, scales, true, locked)).toBe(trend);
  expect(grabAt([trend], undefined, null, 50, 40, scales, false, free)).toBeUndefined();
});

test("drawings paint by z_index, a tie in the list's order", () => {
  const level = (price: number, z?: number): ObjectBody => ({ primitive: { kind: "horizontal", payload: { anchor: { kind: "price_only", price } } }, ...(z === undefined ? {} : { z_index: z }) });
  const drawn = drawnObjects(rows, [row("a", "horizontal"), row("b", "horizontal"), row("c", "horizontal")], [level(1, 2), level(2), level(3)], line);
  expect(drawn.objects.map((o) => o.id)).toEqual(["b", "c", "a"]);
});

test("Visual order: one z_index post where one does, renumbered where ties block it, null at the end it is at", () => {
  const flat = [{ id: "a", z: 0 }, { id: "b", z: 0 }, { id: "c", z: 0 }];
  expect(reorder(flat, "a", "front")).toEqual([{ id: "a", z: 1 }]);
  expect(reorder(flat, "c", "back")).toEqual([{ id: "c", z: -1 }]);
  expect(reorder(flat, "c", "front")).toBeNull();
  expect(reorder(flat, "a", "back")).toBeNull();
  expect(reorder(flat, "a", "backward")).toBeNull();
  // Over b alone: a tie with c above it blocks one post, so all three are renumbered.
  expect(reorder(flat, "a", "forward")).toEqual([{ id: "b", z: 0 }, { id: "a", z: 1 }, { id: "c", z: 2 }].filter((one) => one.id !== "b"));
  const spread = [{ id: "a", z: 0 }, { id: "b", z: 2 }, { id: "c", z: 4 }];
  expect(reorder(spread, "a", "forward")).toEqual([{ id: "a", z: 3 }]);
  expect(reorder(spread, "c", "backward")).toEqual([{ id: "c", z: 1 }]);
});
