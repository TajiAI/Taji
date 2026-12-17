import { expect, test } from "bun:test";
import { drawnView, dragScale, fitted, panned, lockedWindow, loggedStrips, priceScale, ratioOf, scaleFormat, scaleTicks, spaced, spacedCandle, spacedSeries, stripFitted, toSpace } from "./scale";
import { EDGE } from "./axes";
import { priceStep } from "@taji/kit/chart/steps";
import type { Marks } from "./draw";

const H = 600;

test.each(["linear", "log", "percent"] as const)("%s: invert undoes the scale, and the fit holds the bars inside the axis", (mode) => {
  const y = priceScale(mode, fitted(mode, 40, 230), H);
  for (const price of [40, 57.5, 100, 230]) expect(y.invert(y(price))).toBeCloseTo(price, 9);
  expect(y(40)).toBeLessThan(H);
  expect(y(230)).toBeGreaterThan(0);
});

test("a foot layer's share of the axis is added under the bars: the low sits above the strip", () => {
  const y = priceScale("linear", fitted("linear", 40, 230, false, { foot: 0.1 }), H);
  expect(y(40)).toBeCloseTo(H * (1 - 0.18), 6);
  expect(y(230)).toBeCloseTo(H * 0.1, 6);
});

test("the bars keep 0.4 of the axis under a half-axis legend over a full foot: the legend's reserve yields", () => {
  const y = priceScale("linear", fitted("linear", 40, 230, false, { top: 0.5, foot: 0.4 }), H);
  expect(y(40) - y(230)).toBeCloseTo(H * 0.4, 6);
  expect(y(40)).toBeCloseTo(H * (1 - 0.48), 6);
});

test("inverted, the fit's margins keep to the screen: 10% over the low at the top, 8% under the high at the foot (chart-polish P5)", () => {
  const y = priceScale("linear", fitted("linear", 40, 230, true), 350, 0, true);
  expect(y(40)).toBeCloseTo(35, 9);
  expect(350 - y(230)).toBeCloseTo(28, 9);
  const upright = priceScale("linear", fitted("linear", 40, 230), 350);
  expect(upright(230)).toBeCloseTo(35, 9);
  // A foot share sits under the bars on screen whichever way the axis runs.
  const footed = priceScale("linear", fitted("linear", 40, 230, true, { foot: 0.1 }), 350, 0, true);
  expect(350 - footed(230)).toBeCloseTo(350 * 0.18, 9);
});

test("a top share puts that share of the axis over the high, upright and inverted", () => {
  const upright = priceScale("linear", fitted("linear", 40, 230, false, { top: 0.3 }), 350);
  expect(upright(230)).toBeCloseTo(105, 9);
  expect(350 - upright(40)).toBeCloseTo(28, 9);
  const inverted = priceScale("linear", fitted("linear", 40, 230, true, { top: 0.3 }), 350, 0, true);
  expect(inverted(40)).toBeCloseTo(105, 9);
});

test("log: equal ratios are equal distances, linear: equal differences", () => {
  const log = priceScale("log", fitted("log", 10, 1000), H);
  expect(log(10) - log(100)).toBeCloseTo(log(100) - log(1000), 9);
  const lin = priceScale("linear", fitted("linear", 10, 1000), H);
  expect(lin(10) - lin(100)).toBeLessThan(lin(100) - lin(1000));
});

// The axes: the plot runs y 30 to 630.
const SPY_TOP = 30;
const SPY_H = 600;

test("percent ticks step as the price step does over the rebased value; ticks read unsigned, tags signed", () => {
  // 0% at y 564, 1% every 43.25 px, against a base of 700.
  const base = 700;
  const at = (py: number) => base * (1 + (564 - py) / 43.25 / 100);
  const y = priceScale("percent", [at(SPY_TOP + SPY_H), at(SPY_TOP)], SPY_H, SPY_TOP);
  const ticks = scaleTicks(y, base);
  const tick = scaleFormat(y, ticks, 2, base, false);
  expect(ticks.map(tick).slice(0, 4)).toEqual(["−1.00%", "0.00%", "1.00%", "2.00%"]);
  expect(scaleFormat(y, ticks, 2, base)(base * 1.1)).toBe("+10.00%");
});

test("indexed ticks read 100 at the base on the same step", () => {
  const base = 700;
  const at = (py: number) => (base * (100 + (573 - py) / 41.1)) / 100;
  const y = priceScale("indexed", [at(SPY_TOP + SPY_H), at(SPY_TOP)], SPY_H, SPY_TOP);
  const ticks = scaleTicks(y, base);
  expect(ticks.map(scaleFormat(y, ticks, 2, base, false)).slice(0, 3)).toEqual(["99.00", "100.00", "101.00"]);
});

/** Each tick's gap to the one above, in px. */
const gaps = (y: ReturnType<typeof priceScale>, ticks: number[]) => ticks.slice(1).map((t, n) => Math.abs(y(t) - y(ticks[n]!)));

test.each([
  [1, 5000],
  [40, 230],
  [0.5, 70_000],
  [691.6, 796.4],
  [180, 186],
])("log %p to %p: every power of ten in range is a tick, gaps 30 to 60 px", (lo, hi) => {
  const y = priceScale("log", fitted("log", lo, hi), H);
  const ticks = scaleTicks(y, lo);
  for (let power = 10 ** Math.ceil(Math.log10(lo)); power <= hi; power *= 10) expect(ticks).toContain(power);
  for (const gap of gaps(y, ticks)) {
    expect(gap).toBeGreaterThanOrEqual(30 - 1e-6);
    expect(gap).toBeLessThanOrEqual(60 + 1e-6);
  }
});

test("log 1 to 5000 reads a decade ladder, not one decade's steps", () => {
  const y = priceScale("log", fitted("log", 1, 5000), H);
  expect(scaleTicks(y, 1)).toEqual([10000, 5000, 2500, 1000, 500, 250, 100, 50, 25, 10, 5, 2.5, 1, 0.5].filter((t) => y(t) >= EDGE && y(t) <= H - EDGE));
});

test("log over a narrow range falls back to even, readable ticks", () => {
  const y = priceScale("log", fitted("log", 180, 186), H);
  const ticks = scaleTicks(y, 180);
  expect(ticks.length).toBeGreaterThan(3);
  expect(scaleFormat(y, ticks, 2, 180)(ticks[0]!)).toMatch(/^\d+\.\d\d$/);
});

test("an axis drag down widens about the centre, up narrows, and back again is where it began", () => {
  const start: [number, number] = [100, 120];
  const wide = dragScale(start, 200, 320, H);
  const narrow = dragScale(start, 200, 80, H);
  expect(wide[1] - wide[0]).toBeGreaterThan(20);
  expect(narrow[1] - narrow[0]).toBeLessThan(20);
  expect((wide[0] + wide[1]) / 2).toBeCloseTo(110, 9);
  expect(dragScale(start, 200, 200, H)).toEqual(start);
  const back = dragScale(wide, 320, 200, H);
  expect(back[0]).toBeCloseTo(100, 9);
  expect(back[1]).toBeCloseTo(120, 9);
});

test.each([
  ["linear", false],
  ["log", false],
  ["percent", false],
  ["linear", true],
  ["log", true],
] as const)("%s (inverted %s): a pan with auto off moves the prices with the pointer, every price the same px", (mode, flip) => {
  const window: [number, number] = [40, 230];
  const y = priceScale(mode, [toSpace(mode, 40), toSpace(mode, 230)], H, 0, flip);
  const moved = panned(mode, window, 37, H, flip);
  const after = priceScale(mode, [toSpace(mode, moved[0]), toSpace(mode, moved[1])], H, 0, flip);
  for (const price of [40, 57.5, 100, 230]) expect(after(price)).toBeCloseTo(y(price) + 37, 6);
  expect(panned(mode, window, 0, H, flip)).toEqual(window);
  const back = panned(mode, moved, -37, H, flip);
  expect(back[0]).toBeCloseTo(40, 6);
  expect(back[1]).toBeCloseTo(230, 6);
});

test("a pan down raises the window: the bars follow the pointer down; a degenerate pane changes nothing", () => {
  const [p0, p1] = panned("linear", [100, 120], 60, H);
  expect(p0).toBeCloseTo(102, 9);
  expect(p1).toBeCloseTo(122, 9);
  expect(panned("linear", [100, 120], 60, 1)).toEqual([100, 120]);
});

test("an axis drag scales by the pointer's height over the foot, plus a fifth of the axis", () => {
  // 80 px down from y 300 on a ~500 px price pane leaves the labels 0.766 as far apart.
  const h = 500;
  const [v0, v1] = dragScale([0, 100], 257, 337, h);
  expect(100 / (v1 - v0)).toBeCloseTo(0.766, 2);
  // Dragged past the foot it holds there; from the foot to the top it narrows by a fifth of the axis over itself and one.
  expect(dragScale([0, 100], 257, 900, h)).toEqual(dragScale([0, 100], 257, h, h));
  const [n0, n1] = dragScale([0, 100], h, -5000, h);
  expect(n1 - n0).toBeCloseTo((100 * (0.2 * (h - 1))) / (h + 0.2 * (h - 1)), 6);
});

test("an axis drag holds its pointer inside the axis, and a degenerate one changes nothing", () => {
  const start: [number, number] = [100, 120];
  // A start below the foot is the foot: a pixel of jitter there moves nothing, and down past it never narrows.
  expect(dragScale(start, 650, 651, 500)).toEqual(start);
  expect(dragScale(start, 650, 900, 500)).toEqual(start);
  expect(dragScale(start, 650, 300, 500)).toEqual(dragScale(start, 500, 300, 500));
  // Past the axis's top it holds there.
  expect(dragScale(start, 250, -400, 500)).toEqual(dragScale(start, 250, 0, 500));
  expect(dragScale(start, 250, 250, 500)).toEqual(start);
  expect(dragScale(start, 1, 1, 1)).toEqual(start);
  expect(dragScale(start, 0, 5, 0)).toEqual(start);
  expect(dragScale(start, Number.NaN, 5, 500)).toEqual(start);
  // Log (ln price), percent and an inverted range scale without NaN.
  for (const range of [[Math.log(100), Math.log(120)], [-3, 4], [120, 100]] as [number, number][])
    for (const [a, b] of [[0, 500], [500, 0], [250, 251], [499, 500]]) expect(dragScale(range, a!, b!, 500).every(Number.isFinite)).toBe(true);
});

test("log marks are drawn in ln(price); the strips and volume keep theirs", () => {
  const marks: Marks = {
    candles: [{ i: 0, o: 10, h: 20, l: 5, c: 15, v: 7 }],
    series: [
      { id: "a", values: [10, null], strip: -1, color: null, kind: "line", style: "line", width: 1, band: false },
      { id: "b", values: [50, null], strip: 0, color: null, kind: "line", style: "line", width: 1, band: false },
      { id: "v", values: [7, null], strip: -1, color: null, kind: "histogram", style: "columns", width: 1, band: true },
    ],
    objects: [{ kind: "horizontal", price: 100, id: "h", label: null, color: "#fff", opacity: 1, dashed: false, width: 1 }],
    style: "candles",
    last: 15,
  };
  const out = spaced(marks, "log");
  expect(out.candles[0]!.h).toBeCloseTo(Math.log(20), 12);
  expect(out.candles[0]!.v).toBe(7);
  expect(out.last).toBeCloseTo(Math.log(15), 12);
  expect(out.series[0]!.values).toEqual([Math.log(10), null]);
  expect(out.series[1]!.values).toEqual([50, null]);
  expect(out.series[2]!.values).toEqual([7, null]);
  expect(out.objects[0]!.kind === "horizontal" && out.objects[0]!.price).toBeCloseTo(toSpace("log", 100), 12);
  expect(spaced(marks, "percent")).toBe(marks);
});

test("a flat window fits a span its price can show, not a 1e-6 one", () => {
  for (const mode of ["linear", "log"] as const) {
    const y = priceScale(mode, fitted(mode, 100, 100), H);
    const ticks = scaleTicks(y, 100);
    expect(scaleFormat(y, ticks, 2, 100)(ticks[0]!)).toMatch(/^\d+\.\d{2,3}$/);
    expect(y(100)).toBeGreaterThan(0);
    expect(y(100)).toBeLessThan(H);
  }
});

test("indexed: the first visible bar's close reads 100 and the ticks land on round index values", () => {
  const y = priceScale("indexed", fitted("indexed", 180, 200), H);
  const ticks = scaleTicks(y, 190);
  const label = scaleFormat(y, ticks, 2, 190);
  expect(label(190)).toBe("100.00");
  expect(label(199.5)).toBe("105.00");
  expect(ticks.length).toBeGreaterThan(3);
  for (const t of ticks) expect(Math.abs(((t / 190) * 100) % 1)).toBeLessThan(1e-9);
});

test.each(["linear", "log", "percent", "indexed"] as const)("%s inverted: each price lands mirrored, and back", (mode) => {
  const window = fitted(mode, 40, 230);
  const [up, down] = [priceScale(mode, window, H, 20), priceScale(mode, window, H, 20, true)];
  for (const price of [40, 100, 230]) {
    expect(down(price)).toBeCloseTo(2 * 20 + H - up(price), 9);
    expect(down.invert(down(price))).toBeCloseTo(price, 9);
  }
  expect(down(230)).toBeGreaterThan(down(40));
  expect(scaleTicks(down, 100)).toEqual(scaleTicks(up, 100));
});

test("inverted, the renderer's space is negated and a candle keeps its own direction", () => {
  const candle = { i: 0, o: 10, h: 12, l: 9, c: 11, v: 1 };
  expect(spacedCandle(candle, "linear", true)).toEqual({ ...candle, o: -10, h: -9, l: -12, c: -11, up: true });
  expect(spacedCandle(candle, "linear")).toBe(candle);
  expect(drawnView({ i0: 0, i1: 9, p0: 9, p1: 12, priceTop: 0, priceH: H, strips: [] }, true)).toMatchObject({ p0: -12, p1: -9 });
});

test("a locked ratio keeps its price per bar through a horizontal zoom", () => {
  const ratio = ratioOf(0, 100, 90, 110, 800, 400);
  expect(ratio).toBeCloseTo(0.4, 9);
  const [p0, p1] = lockedWindow(ratio, 100, 50, 100, 800, 400);
  expect([p0, p1]).toEqual([95, 105]);
  expect(ratioOf(50, 100, p0, p1, 800, 400)).toBeCloseTo(ratio, 9);
});

test("an indicator pane's log scale takes ln of its series, levels and fills, floored as the price's; others keep theirs", () => {
  const one = { id: "a", values: [1, Math.E, 0, null], strip: 0, color: null, kind: "line" as const, style: "line" as const, width: 1, band: false, levels: [{ value: Math.E, color: "#fff" }, { value: 0, color: "#fff" }] };
  const other = { ...one, id: "b", strip: 1 };
  const [a, b] = loggedStrips([one, other], [true, false]);
  expect(a!.values).toEqual([0, 1, toSpace("log", 0), null]);
  expect(a!.levels).toEqual([{ value: 1, color: "#fff" }, { value: toSpace("log", 0), color: "#fff" }]);
  expect(b).toBe(other);
});

test("an overlay's script lines go through the price's space with its values; a log strip's through ln", () => {
  const line = { i1: 0, y1: Math.E, i2: 1, y2: 1, color: "#2962ff", width: 1, style: "solid" as const, extend: "none" as const };
  const one = { id: "z", values: [null], strip: -1, color: null, kind: "line" as const, style: "line" as const, width: 1, band: false, lines: [line] };
  expect(spacedSeries([one], "linear", true)[0]!.lines).toEqual([{ ...line, y1: -Math.E, y2: -1 }]);
  expect(loggedStrips([{ ...one, strip: 0 }], [true])[0]!.lines).toEqual([{ ...line, y1: 1, y2: 0 }]);
});

test("labels spaced twice for one mode are the same array, so a tick on a log or inverted chart still reads as a tail", () => {
  const label = { i: 0, y: Math.E, text: "a", yloc: "price" as const, color: "#fff", style: "none", textcolor: "#fff", size: "normal" as const, textalign: "center" as const };
  const one = { id: "z", values: [null], strip: -1, color: null, kind: "line" as const, style: "line" as const, width: 1, band: false, labels: [label] };
  const [a] = spacedSeries([one], "log");
  expect(a!.labels![0]!.y).toBe(1);
  expect(spacedSeries([{ ...one }], "log")[0]!.labels).toBe(a!.labels);
  expect(spacedSeries([one], "log", true)[0]!.labels).not.toBe(a!.labels);
});

test("the fit leaves the margins, 10% of the axis over the high and 8% under the low, and so its step", () => {
  // A chart after the wheel: bars 690 to 785, the 671px axis reading 680.73 to 796.59, labelled every 10.
  const [p0, p1] = fitted("linear", 690, 785);
  expect(p0).toBeCloseTo(680.73, 0);
  expect(p1).toBeCloseTo(796.59, 0);
  const ticks = scaleTicks(priceScale("linear", [p0, p1], 671), 785);
  expect(Math.abs(ticks[1]! - ticks[0]!)).toBe(10);
});

// AAPL: RSI 14 between 32.1 and 79.8 on a 175 px pane (207 frame
// px) drew 80, 60 and 40, 30 at 9% over the foot: the pane holds its 30 and 70 levels under the price axis's 10% and 8%
// margins, which stands RSI's 10 at under 30 px, so its step is 20.
test("an indicator pane fits its levels under the price axis's margins", () => {
  const h = 175;
  const [p0, p1] = stripFitted(32.1, 79.8, [70, 30], false, false);
  const per = h / (p1 - p0);
  expect((30 - p0) * per).toBeCloseTo(h * 0.08, 6);
  expect((p1 - 79.8) * per).toBeCloseTo(h * 0.1, 6);
  expect(priceStep(p0, p1, h)).toBe(20);
  // Columns stand on zero; a log pane takes only positive levels.
  expect(stripFitted(2, 9, [], false, true)[0]).toBe(0);
  expect(stripFitted(2, 9, [-1], true, false)).toEqual(fitted("log", 2, 9));
});

test("an overlay's script labels, boxes and polylines go through the price's space", () => {
  const label = { i: 0, y: 2, text: "", yloc: "price" as const, color: "#fff", style: "none", textcolor: "#fff", size: "normal" as const, textalign: "center" as const };
  const box = { i1: 0, top: 3, i2: 1, bottom: 1, border_color: null, border_width: 1, border_style: "solid" as const, extend: "none" as const, bg: null, text: "", text_color: "#000", text_size: "auto" as const, text_halign: "center" as const, text_valign: "center" as const };
  const poly = { points: [[0, 1], [1, 4]] as [number, number][], curved: false, closed: false, line_color: "#fff", fill_color: null, line_style: "solid" as const, line_width: 1 };
  const one = { id: "z", values: [null], strip: -1, color: null, kind: "line" as const, style: "line" as const, width: 1, band: false, labels: [label], boxes: [box], polylines: [poly] };
  const [flipped] = spacedSeries([one], "linear", true);
  expect([flipped!.labels![0]!.y, flipped!.boxes![0]!.top, flipped!.boxes![0]!.bottom, flipped!.polylines![0]!.points]).toEqual([-2, -3, -1, [[0, -1], [1, -4]]]);
});
