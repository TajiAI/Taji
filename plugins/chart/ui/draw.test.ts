import { expect, test } from "bun:test";
import { disposeRenderer } from "@taji/kit/chart/buffer";
import { segments } from "./marks";
import { BOX_TEXT_PAD, backing, bandOf, heedLoss, bandTop, baselineRuns, boxTextAnchor, boxTextAt, boxTextFit, boxTextFrame, rebakeDue, byColour, closedVolume, curveThrough, dashOf, dockEdge, dashRuns, passClip, extendedEnds, fitPx, footDraws, kagiWidth, labelFrame, lastTags, markPx, markShape, markWidths, objectsStand, overPrice, pace, packAtlas, parseColour, perPriceOf, quads, reachOf, rewrite, sceneOf, seriesTail, tailBands, tailPairs, volumeBand, type Series } from "./draw";

const line = (id: string, strip: number, band = false): Series => ({ id, values: [1, 2], strip, color: null, kind: "line", style: "line", width: 1, band });

test("the volume band draws a pane's histogram, and its binding's lines on the band's scale", () => {
  const bars: Series = { ...line("vol", -1, true), kind: "histogram" };
  const ma = line("vol", -1, true);
  const sma = line("sma", -1);
  const rsi = line("rsi", 0);
  expect(bandOf([sma, bars, ma, rsi])).toBe(bars);
  expect([bars, ma, sma, rsi].map(sceneOf)).toEqual(["volume", "volume", "price", 0]);
});

test("a pane bound to no histogram draws no volume band", () => {
  expect(bandOf([line("sma", -1), line("rsi", 0)])).toBeNull();
  expect(bandOf([])).toBeNull();
});

test("a hidden volume histogram still scales the band, so its MA stays on the volume scale", () => {
  const bars: Series = { ...line("vol", -1, true), kind: "histogram", values: [100, 400, 250] };
  const ma = { ...line("vol", -1, true), values: [null, 250, 325] };
  expect(bandTop([bars, ma])).toBe(400);
  expect(bandTop([{ ...bars, hidden: true }, ma])).toBe(400);
  expect(sceneOf(ma)).toBe("volume");
  expect(bandTop([line("sma", -1)])).toBe(1);
});

test("the band scales to the tallest visible column, the bottom 25 %, 10 % over a raster layer so a heatmap's lower rows show", () => {
  const bars: Series = { ...line("vol", -1, true), kind: "histogram", values: [900, 100, 400, 250] };
  expect(bandTop([bars], 1, 3)).toBe(400);
  expect(bandTop([bars], 1.4, 2.6)).toBe(400);
  expect(bandTop([bars], 2.6, 9)).toBe(250);
  expect(volumeBand(false)).toBe(0.25);
  expect(volumeBand(true)).toBe(0.1);
});

test("a main-slot or raster layer draws in the price area and shrinks the volume band; an above, behind or dock layer without a raster does not", () => {
  const raster = {} as NonNullable<Parameters<typeof overPrice>[0][number]["raster"]>;
  expect(overPrice([])).toBe(false);
  expect(overPrice([{ slot: "main" }])).toBe(true);
  expect(overPrice([{ slot: "behind", raster }])).toBe(true);
  expect(overPrice([{ slot: "behind" }, { slot: "above" }, { slot: "dock" }])).toBe(false);
  expect(volumeBand(overPrice([{ slot: "main" }]))).toBe(0.1);
  expect(volumeBand(overPrice([{ slot: "above" }]))).toBe(0.25);
});

test("a foot layer takes the volume band's strip, so the candles' volume columns yield it; no other slot does, and the band's share holds", () => {
  expect(footDraws([])).toBe(false);
  expect(footDraws([{ slot: "behind" }, { slot: "main" }, { slot: "above" }, { slot: "dock" }])).toBe(false);
  expect(footDraws([{ slot: "above" }, { slot: "foot" }])).toBe(true);
  expect(overPrice([{ slot: "foot" }])).toBe(false);
});

test("the docks reach in from the plot's right edge by their stacked bands: a raster's heat ends there", () => {
  expect(dockEdge([])).toBe(0);
  expect(dockEdge([{ band: null }])).toBe(0);
  expect(dockEdge([{ band: [0, 125] }])).toBe(125);
  expect(dockEdge([{ band: [0, 125] }, { band: null }, { band: [131, 125] }])).toBe(256);
});

test("every layer pass in the price area is cut where the docks begin", () => {
  expect(passClip(800, [{ band: [0, 125] }])).toBe(675);
  expect(passClip(800, [{ band: null }])).toBe(800);
});

test("each series shown carries a last-value tag, the indicator value label, an overlay's on the price scale (strip -1); the volume band, a hidden or untagged one, a null value do not", () => {
  const rsi = { ...line("rsi", 0), values: [40, 59.22], color: "#7e57c2" };
  const vol: Series = { ...line("vol", 1, true), kind: "histogram", values: [5, 6] };
  const sma = { ...line("sma", -1), values: [1, 2] };
  const off = { ...line("macd", 2), values: [1, 2], hidden: true };
  const gap = { ...line("gap", 3), values: [1, null] };
  const untagged = { ...line("zigzag", 4), tag: false as const };
  expect(lastTags([sma, rsi, vol, off, gap, untagged], 1)).toEqual([
    { n: 0, strip: -1, value: 2 },
    { n: 1, strip: 0, value: 59.22 },
  ]);
});

test("rows group by colour in first-seen order, a null colour's rows dropped", () => {
  expect(byColour(["#a", "#b", null, "#a", "#c", "#b"])).toEqual([
    { color: "#a", rows: [0, 3] },
    { color: "#b", rows: [1, 5] },
    { color: "#c", rows: [4] },
  ]);
  expect(byColour([null, null])).toEqual([]);
});

test("a fill's quad takes its second row's colour; one where the two cross splits there into two triangles", () => {
  // No crossing: the quad between rows 0 and 1 tiles as two triangles; row 2's null colour draws none.
  expect(quads([2, 3, 4], [1, 1, 1], [null, "#g", null])).toEqual([{ color: "#g", points: [0, 2, 0, 1, 1, 3, 1, 3, 0, 1, 1, 1] }]);
  // a − b goes 1 → −1 between rows 1 and 2: they meet at x 1.5, y 1.5, each side a triangle in row 2's colour.
  expect(quads([null, 2, 1], [null, 1, 2], ["#g", "#g", "#r"])).toEqual([{ color: "#r", points: [1, 2, 1, 1, 1.5, 1.5, 1.5, 1.5, 2, 1, 2, 2] }]);
  // A null end draws nothing.
  expect(quads([1, null], [0, 0], ["#g", "#g"])).toEqual([]);
});

test("a colour word reads its alpha off #rrggbbaa and its tokens off the palette", () => {
  const tokens = { accent: "#d8b46a", up: "#089981", down: "#f23645" };
  expect(parseColour("#26a69a", tokens)).toEqual({ rgb: "#26a69a", alpha: 1 });
  expect(parseColour("#26a69a80", tokens)).toEqual({ rgb: "#26a69a", alpha: 128 / 255 });
  expect(parseColour("#26a69a00", tokens).alpha).toBe(0);
  expect(parseColour("down", tokens)).toEqual({ rgb: "#f23645", alpha: 1 });
});

test("a cross is 5 CSS px and circles 4 at width 1, two more per width step, in device px at the dpr", () => {
  expect([1, 2, 3, 4].map((w) => markPx("cross", w, 1))).toEqual([5, 7, 9, 11]);
  expect([1, 2, 3, 4].map((w) => markPx("cross", w, 2))).toEqual([10, 14, 18, 22]);
  expect([1, 2, 3, 4].map((w) => markPx("circles", w, 1))).toEqual([4, 6, 8, 10]);
  expect([1, 2, 3, 4].map((w) => markPx("circles", w, 2))).toEqual([8, 12, 16, 20]);
});

test("Baseline's runs split where they cross the base, each side its own", () => {
  expect(baselineRuns([[0, 1, 1, 3], [1, 3, 2, 4]], 2)).toEqual({ above: [[0.5, 2, 1, 3], [1, 3, 2, 4]], under: [[0, 1, 0.5, 2]] });
});

test("Kagi's line widens with the bar spacing", () => {
  // Bar spacing to line width, CSS px, at 1x and 2x alike.
  const measured = [[5, 3], [8, 3], [12, 5], [16, 5], [20, 7], [25, 9], [30, 11], [37, 13], [45, 15], [50, 17], [60, 19], [80, 25]];
  for (const [spacing, width] of measured) expect(kagiWidth(spacing!)).toBe(width!);
});

test("bodies and volume columns are the share of the slot, in whole device pixels", () => {
  // Device px: a 12 px slot (6 CSS px at 2x) holds a 10 px body and a 10 px column; after the wheel, 13.2 holds 10 and 11-12.
  expect(markWidths(12, 2, false)).toMatchObject({ wick: 2, body: 10, gap: 2 });
  expect(markWidths(13.2, 2, false)).toMatchObject({ body: 10, gap: 2 });
  // The same CSS steps at 1x, and a body always shares the wick's parity, so it centres on it.
  expect(markWidths(6, 1, false)).toMatchObject({ wick: 1, body: 5, gap: 1 });
  // A bars-style tick: three tenths of the slot, half again, from the bar's middle (2 px at a 12 px slot, 2x).
  expect(markWidths(12, 2, false).tick).toBe(2);
  for (const dpr of [1, 1.5, 2, 3])
    for (let css = 1; css <= 60; css += 0.1) {
      const { wick, body, gap, tick } = markWidths(css * dpr, dpr, false);
      // A bar's open and close ticks, where they draw, stop short of the next bar's.
      if (tick > 0) expect(2 * (Math.ceil(wick / 2) + tick)).toBeLessThan(Math.floor(css * dpr));
      expect(body % 2).toBe(wick % 2);
      expect(body).toBeLessThanOrEqual(Math.max(Math.floor(css * dpr), wick));
      expect(body).toBeGreaterThanOrEqual(wick);
      expect(gap).toBe(Math.ceil(css * dpr) <= 1 ? 0 : Math.max(1, Math.floor(dpr)));
    }
  // 2.5 to 4 CSS px a slot holds a 3 CSS px body; wide, the body tends to 80 % of the slot.
  expect(markWidths(3 * 2, 2, false).body).toBe(6);
  expect(markWidths(200, 1, false).body).toBe(159);
});

test("a body cap narrows the body to that share of the slot, never under the wick, in the wick's parity", () => {
  // A 100 px slot's body is 80 px wide; 8 % of it is 8 px, one narrower beside a 1 px wick.
  expect(markWidths(100, 1, false, 0.08).body).toBe(7);
  expect(markWidths(100, 2, false, 0.08).body).toBe(8);
  // Under a cap too small for a wick the wick is the body.
  expect(markWidths(12, 2, false, 0.08).body).toBe(2);
  // A cap above the body's own share changes nothing.
  expect(markWidths(12, 2, false, 0.95)).toEqual(markWidths(12, 2, false));
  for (const dpr of [1, 2])
    for (let css = 1; css <= 80; css += 0.5) {
      const { wick, body } = markWidths(css * dpr, dpr, false, 0.08);
      expect(body).toBeGreaterThanOrEqual(wick);
      expect(body % 2).toBe(wick % 2);
      expect(body).toBeLessThanOrEqual(Math.max(wick, Math.floor(0.08 * css * dpr)));
    }
});

test("a hollow body's inside is one wick in from every side, and a doji is a flat bar one wick tall", () => {
  // The 10 px hollow body shows a 6 px inside; its doji is the body's width, the wick's height.
  expect(markWidths(12, 2, true)).toMatchObject({ body: 10, inner: 6, inset: 2, rows: 2 });
  expect(markWidths(12, 2, false)).toMatchObject({ inner: 10, inset: 0, rows: 2 });
  expect(markWidths(6, 1, true)).toMatchObject({ body: 5, inner: 3, inset: 1, rows: 1 });
  // Too narrow for an inside, the rim is the whole body.
  expect(markWidths(4, 2, true)).toMatchObject({ body: 4, inner: 4, inset: 0 });
});

test("a tick on 32,500 bars rewrites the series from the bar it moved, never the whole series; anything but values rebuilds", () => {
  const n = 32_500;
  const walk = (k: number) => Array.from({ length: n }, (_, i) => (i < 19 ? null : 7_830 + Math.sin(i / k)));
  const was: Series[] = [
    { ...line("vol", -1, true), kind: "histogram", values: walk(3) },
    { ...line("sma", -1), values: walk(5), levels: [{ value: 7_800, color: "#c0c0c0" }] },
    { ...line("vwap", -1), values: walk(7), fills: [{ color: "#9915ff", alpha: 0.1, between: [7_800, 7_900] }] },
  ];
  // The flush after a tick: new arrays, the forming bar's values moved.
  const ticked = was.map((one) => ({ ...one, values: one.values.map((v, i) => (i === n - 1 ? v! + 0.25 : v)), levels: one.levels?.map((level) => ({ ...level })) }));
  expect(seriesTail(was, ticked)).toEqual([n - 1, n - 1, n - 1]);
  expect(seriesTail(was, was.map((one) => ({ ...one, values: one.values.slice() })))).toEqual([n, n, n]);
  expect(seriesTail(was, [was[0]!, { ...ticked[1]!, values: ticked[1]!.values.map((v, i) => (i === n - 3 ? 1 : v)) }, ticked[2]!])).toEqual([n, n - 3, n - 1]);
  // A new bar, a colour, a pane, an eye, a level or a series more: rebuilt.
  expect(seriesTail(was, ticked.map((one) => ({ ...one, values: [...one.values, 1] })))).toBeNull();
  expect(seriesTail(was, [ticked[0]!, { ...ticked[1]!, color: "#ffff00" }, ticked[2]!])).toBeNull();
  expect(seriesTail(was, [ticked[0]!, { ...ticked[1]!, strip: 0 }, ticked[2]!])).toBeNull();
  expect(seriesTail(was, [ticked[0]!, { ...ticked[1]!, hidden: true }, ticked[2]!])).toBeNull();
  expect(seriesTail(was, [ticked[0]!, { ...ticked[1]!, levels: [{ value: 7_801, color: "#c0c0c0" }] }, ticked[2]!])).toBeNull();
  // A dash, a Price line or a level's dash: rebuilt.
  expect(seriesTail(was, [ticked[0]!, { ...ticked[1]!, line: "dotted" }, ticked[2]!])).toBeNull();
  expect(seriesTail(was, [ticked[0]!, { ...ticked[1]!, priceLine: true }, ticked[2]!])).toBeNull();
  expect(seriesTail(was, [ticked[0]!, { ...ticked[1]!, levels: [{ value: 7_800, color: "#c0c0c0", line: "dashed" }] }, ticked[2]!])).toBeNull();
  expect(seriesTail(was, ticked.slice(0, 2))).toBeNull();
  // Row colours move the tail as values do; a style, a width or row colours gained rebuild.
  const painted = was.map((one) => ({ ...one, colors: one.values.map(() => "#ff0000") }));
  expect(seriesTail(painted, painted.map((one) => ({ ...one, colors: one.colors.map((c, i) => (i === n - 2 ? "#00ff00" : c)) })))).toEqual([n - 2, n - 2, n - 2]);
  expect(seriesTail(was, painted)).toBeNull();
  expect(seriesTail(was, [ticked[0]!, { ...ticked[1]!, width: 2 }, ticked[2]!])).toBeNull();
  expect(seriesTail(was, [ticked[0]!, { ...ticked[1]!, style: "circles" }, ticked[2]!])).toBeNull();
});

test("a tail check compares a script's labels, boxes, polylines and mark by reference, never by walking them", () => {
  let walked = 0;
  const labels = Object.assign([{ i: 1, y: 2 }], { toJSON: () => walked++ }) as unknown as NonNullable<Series["labels"]>;
  const was = [{ ...line("z", -1), labels }];
  expect(seriesTail(was, [{ ...was[0]!, values: [1, 3] }])).toEqual([1]);
  expect(walked).toBe(0);
  expect(seriesTail(was, [{ ...was[0]!, labels: [...labels] }])).toBeNull();
  expect(seriesTail(was, [{ ...was[0]!, boxes: [] }])).toBeNull();
});

test("a closed bar rewritten in place keeps the band's column for it; the stream's volume only past the band", () => {
  const band = [100, null, 300];
  expect(closedVolume(band, { i: 0, v: 999 })).toBe(100);
  expect(closedVolume(band, { i: 1, v: 999 })).toBe(0);
  expect(closedVolume(band, { i: 3, v: 999 })).toBe(999);
  expect(closedVolume(null, { i: 0, v: 999 })).toBe(999);
});

test("a script line's extend: right a ray from its first end through its second, left the other way, both the whole line", () => {
  const line = { i1: 10, y1: 1, i2: 12, y2: 2 };
  const reach: [number, number] = [-50, 50];
  expect(extendedEnds(line, "none", 100, reach)).toEqual([10, 1, 12, 2]);
  const [a0, b0, a1, b1] = extendedEnds(line, "right", 100, reach);
  expect([a0, b0]).toEqual([10, 1]);
  expect(a1).toBeGreaterThan(200);
  expect(b1).toBeCloseTo(1 + (a1 - 10) / 2);
  const [l0, , l1, m1] = extendedEnds(line, "left", 100, reach);
  expect(l0).toBeLessThan(-100);
  expect([l1, m1]).toEqual([12, 2]);
});

test("an upright line's extend runs to the pane's value range with a view's height more either side, however short the line", () => {
  const reach = reachOf(10, 20);
  expect(reach).toEqual([0, 30]);
  expect(reachOf(20, 10)).toEqual([0, 30]);
  const up = { i1: 5, y1: 12, i2: 5, y2: 12.01 };
  expect(extendedEnds(up, "both", 100, reach)).toEqual([5, 0, 5, 30]);
  expect(extendedEnds(up, "right", 100, reach)).toEqual([5, 12, 5, 30]);
  expect(extendedEnds(up, "left", 100, reach)).toEqual([5, 0, 5, 12.01]);
  const down = { i1: 5, y1: 12.01, i2: 5, y2: 12 };
  expect(extendedEnds(down, "right", 100, reach)).toEqual([5, 12.01, 5, 0]);
});

test("a curved polyline passes through every point on a smooth path, a closed one wrapping", () => {
  const points: [number, number][] = [[0, 0], [10, 10], [20, 10], [30, 0]];
  const open = curveThrough(points, false);
  expect(open.length).toBe(3 * 12 + 1);
  for (const [k, point] of points.entries()) expect(open[k === 3 ? open.length - 1 : 12 * k]).toEqual(point);
  // Between the two level points it bows above them, not along the chord.
  expect(Math.max(...open.map(([, y]) => y))).toBeGreaterThan(10);
  const closed = curveThrough(points, true);
  expect(closed.length).toBe(4 * 12);
  expect(closed[0]).toEqual(points[0]);
  expect(closed[36]).toEqual(points[3]);
  // Two points are a line.
  expect(curveThrough([[0, 0], [1, 1]], false)).toEqual([[0, 0], [1, 1]]);
});

test("a layer's box texts print at one size, each in its longest form that fits, and none where one fits no form at 9 px", () => {
  // Widths at 12 px by places 2, 1, 0: three that read the same in every form, and `1.07K`, `1.1K`, `1K`.
  const widths = [[21, 21, 21], [21, 21, 21], [21, 21, 21], [33, 26, 14]];
  const wide = (table: number[][]) => (k: number, places: 0 | 1 | 2) => table[k]![2 - places]!;
  const boxes = (n: number, rowPx = 22, roomPx = 21) => Array.from({ length: n }, () => ({ rowPx, roomPx }));
  const fit = boxTextFit(boxes(4), wide(widths));
  expect([fit?.px, [...(fit?.places ?? [])]]).toEqual([9, [2, 2, 2, 0]]);
  expect(boxTextFit(boxes(2), wide([[10, 10, 10], [17, 17, 17]]))?.px).toBe(12);
  // 17 px of room: a 20 px text at 12 px takes 10 px, and so does every other text of the bake.
  const ten = boxTextFit(boxes(2), wide([[10, 10, 10], [20, 20, 20]]));
  expect([ten?.px, [...(ten?.places ?? [])]]).toEqual([10, [2, 2]]);
  expect(boxTextFit(boxes(2), wide([[10, 10, 10], [30, 30, 30]]))).toBeNull();
  expect(boxTextFit(boxes(1, 11), wide([[10, 10, 10]]))).toBeNull();
  expect(boxTextFit([], wide([]))).toBeNull();
});

test("a box text centres in its box, or keeps BOX_TEXT_PAD inside its left edge (start) or its right edge (end)", () => {
  // A 30 px text in a picture with a 4 px halo each side: its left edge is the picture's x 4, its right edge x 34.
  const [l, r, w, halo] = [10, 20, 30, 4];
  const centre = boxTextAnchor(undefined, l, r, w, halo);
  expect([centre.at, centre.ax, centre.paint]).toEqual([15, 19, "center"]);
  const start = boxTextAnchor("start", l, r, w, halo);
  expect([start.at, halo - start.ax, start.paint]).toEqual([l, BOX_TEXT_PAD, "left"]);
  const end = boxTextAnchor("end", l, r, w, halo);
  expect([end.at, halo + w - end.ax, end.paint]).toEqual([r, -BOX_TEXT_PAD, "right"]);
});

test("box texts bake again when never baked, when the view leaves the baked span, and when the plot is resized under them", () => {
  const baked = { span: { i0: -10, i1: 20, p0: 90, p1: 120 }, plot: [600, 400] as [number, number] };
  const view = { i0: 0, i1: 10, p0: 100, p1: 110 };
  expect(rebakeDue(baked, view, [600, 400])).toBe(false);
  expect(rebakeDue({ ...baked, span: null }, view, [600, 400])).toBe(true);
  expect(rebakeDue(baked, { ...view, i1: 21 }, [600, 400])).toBe(true);
  // The renderer's first bake can precede its first `resize`, on a plot 1 px wide where no text fits.
  expect(rebakeDue({ ...baked, plot: [1, 400] }, view, [600, 400])).toBe(true);
  expect(rebakeDue(baked, view, [600, 300])).toBe(true);
});

test("the label atlas drops no picture: it pages past 8192 px of height and widens a page for one wider than 2048", () => {
  const { pages, places } = packAtlas(Array.from({ length: 5 }, () => ({ w: 1000, h: 1000 })), 2);
  // Each 2002 px picture takes a shelf, four shelves a page.
  expect(pages.map((page) => page.height)).toEqual([8008, 2002]);
  expect(places.map((place) => place.page)).toEqual([0, 0, 0, 0, 1]);
  const wide = packAtlas([{ w: 10, h: 10 }, { w: 3000, h: 20 }, { w: 10, h: 10 }], 2);
  expect(wide.pages).toEqual([{ width: 2048, height: 22 }, { width: 6002, height: 42 }]);
  expect(wide.places.map((place) => place.page)).toEqual([0, 1, 0]);
  expect(wide.places[2]!.x).toBe(22);
  // One past a texture side is packed at the scale that fits it.
  const huge = packAtlas([{ w: 20000, h: 12 }, { w: 12, h: 20000 }], 2);
  expect(huge.pages.every((page) => page.width <= 8192 && page.height <= 8192)).toBe(true);
  expect(huge.places.every((place) => place.scale < 2)).toBe(true);
});

test("a label's anchor is its point: a bubble off it by its pointer on the side its style names, a shape centred under its text, none the text centred", () => {
  const text = { w: 40, h: 15 };
  const down = labelFrame("label_down", "normal", text);
  expect([down.ax, down.ay]).toEqual([down.w / 2, down.h]);
  const up = labelFrame("label_up", "normal", text);
  expect([up.ax, up.ay]).toEqual([up.w / 2, 0]);
  expect(up.bubble!.y).toBeGreaterThan(0);
  const left = labelFrame("label_left", "normal", text);
  expect([left.ax, left.ay]).toEqual([0, left.h / 2]);
  expect(labelFrame("label_center", "normal", text).pointer).toBeUndefined();
  const tri = labelFrame("triangleup", "normal", text);
  expect(tri.shape!.y).toBeGreaterThan(tri.text.y + text.h);
  expect([tri.ax, tri.ay]).toEqual([tri.w / 2, tri.shape!.y + tri.shape!.h / 2]);
  expect(labelFrame("triangleup", "huge", text).shape!.w).toBeGreaterThan(tri.shape!.w);
  const none = labelFrame("none", "normal", text);
  expect([none.w, none.h, none.ax, none.ay, none.shape, none.bubble]).toEqual([40, 15, 20, 7.5, undefined, undefined]);
});

test("a label's bubble and pointer at each size.* for 'Ag 123': 37×16, 57×25, 81×38, 107×51 and pointers 5, 8, 12, 16", () => {
  // The text block's width in the font and its height at 1.25 × the size, as render.ts's measure gives them.
  const measured = { tiny: [7, 23, 37, 16, 5], normal: [12, 38, 57, 25, 8], large: [18, 56, 81, 38, 12], huge: [24, 76, 107, 51, 16] } as const;
  for (const [size, [px, w, bw, bh, pointer]] of Object.entries(measured)) {
    const f = labelFrame("label_up", size as "tiny", { w, h: Math.ceil(px * 1.25) });
    expect([f.bubble!.w, f.bubble!.h, f.bubble!.y]).toEqual([bw, bh, pointer]);
    expect(f.h).toBe(bh + pointer);
  }
  // small is interpolated between tiny and normal; auto draws as normal.
  const [small, auto] = [labelFrame("label_up", "small", { w: 31, h: 12 }), labelFrame("label_up", "auto", { w: 38, h: 15 })];
  expect(small.bubble!.h).toBeGreaterThan(16);
  expect(small.bubble!.h).toBeLessThan(25);
  expect(auto).toEqual(labelFrame("label_up", "normal", { w: 38, h: 15 }));
});

test("a box's auto text is the largest that fits the box less 4 px a side, by its width or its height", () => {
  expect(fitPx(5, 1, 108, 100)).toBe(20);
  expect(fitPx(5, 2, 108, 28)).toBe(8);
  expect(fitPx(5, 1, 6, 6)).toBe(1);
});

test("a box's text anchors at the corner, edge or middle its alignment names, inside the box", () => {
  const box = { i1: 0, i2: 10, top: 5, bottom: 1 };
  expect(boxTextAt({ ...box, text_halign: "left", text_valign: "top" })).toEqual([0, 5]);
  expect(boxTextAt({ ...box, text_halign: "center", text_valign: "center" })).toEqual([5, 3]);
  expect(boxTextAt({ ...box, text_halign: "right", text_valign: "bottom" })).toEqual([10, 1]);
  const frame = boxTextFrame("right", "bottom", { w: 20, h: 10 });
  expect([frame.ax, frame.ay]).toEqual([frame.w, frame.h]);
});

test("a marker's shape sits off its bar on the side it names, a triangle pointing its way", () => {
  const ys = (mark: Parameters<typeof markShape>[0]) => markShape(mark).filter((_, k) => k % 3 === 1);
  expect(Math.min(...ys({ shape: "triangle-up", at: "below" }))).toBeLessThan(0);
  expect(Math.max(...ys({ shape: "triangle-up", at: "below" }))).toBeLessThan(0);
  expect(Math.min(...ys({ shape: "triangle-down", at: "above" }))).toBeGreaterThan(0);
  const up = markShape({ shape: "triangle-up", at: "below" });
  expect(up[1]).toBe(Math.max(...ys({ shape: "triangle-up", at: "below" })));
  const down = markShape({ shape: "triangle-down", at: "above" });
  expect(down[1]).toBe(Math.min(...ys({ shape: "triangle-down", at: "above" })));
  expect(Math.min(...ys({ shape: "circle", at: "above" }))).toBeGreaterThan(0);
});

test("a change to a script's labels, boxes, polylines or a marker's mark rebuilds", () => {
  const one = line("z", -1);
  const label = { i: 0, y: 1, text: "a", yloc: "price" as const, color: "#fff", style: "none", textcolor: "#fff", size: "normal" as const, textalign: "center" as const };
  const labels = [label];
  expect(seriesTail([{ ...one, labels }], [{ ...one, labels }])).toEqual([2]);
  expect(seriesTail([{ ...one, labels: [label] }], [{ ...one, labels: [{ ...label, text: "b" }] }])).toBeNull();
  expect(seriesTail([one], [{ ...one, mark: { shape: "circle", at: "above" } }])).toBeNull();
});

test("a dash is the style's: dashed 6 on 4 off, dotted 1.5 on 3 off, solid and an arrow's line none", () => {
  expect([dashOf("dashed"), dashOf("dotted"), dashOf("solid"), dashOf("arrow_right")]).toEqual([[6, 4], [1.5, 3], null, null]);
});

test("a dash's distance runs in screen px: a segment as long as its pixels, restarting unless chained to the one before", () => {
  // 1 index unit is 10 px (0.1 per px), 1 value 2 px: (3, 4) px legs make 5, (0, 4) px 4.
  const flat = [[0, 0, 0.3, 2]];
  expect(dashRuns(flat, 0.1, 2)).toEqual([0, 5]);
  const joined = [[0, 0, 0.3, 2], [0.3, 2, 0.3, 4]];
  expect(dashRuns(joined, 0.1, 2)).toEqual([0, 5, 0, 4]);
  expect(dashRuns(joined, 0.1, 2, true)).toEqual([0, 5, 5, 9]);
  expect(dashRuns([[0, 0, 0.3, 2], [1, 1, 1.3, 3]], 0.1, 2, true)).toEqual([0, 5, 0, 5]);
});

test("px per value is the scene's: the price's window, a strip's own, the volume band's camera over the price's height", () => {
  const view = { i0: 0, i1: 10, p0: 100, p1: 200, priceH: 400, priceTop: 0, strips: [{ top: 400, h: 100, p0: 0, p1: 50 }] };
  expect([perPriceOf(view, "price", [0, 1]), perPriceOf(view, 0, [0, 1]), perPriceOf(view, "volume", [0, 8e6])]).toEqual([4, 2, 400 / 8e6]);
});

test("under a wick and a pixel of ground a slot, wicks tile their slots, so no two bars fuse into a pair", () => {
  // NFLX daily over two years plus the next earnings: 1.5 px a bar drew two
  // lit columns and a dark one, each pair reading as one overlapping candle.
  for (const slot of [0.6, 1, 1.43, 1.5, 1.99]) expect(markWidths(slot, 1, false).tiled).toBe(true);
  for (const slot of [2, 2.5, 3, 8]) expect(markWidths(slot, 1, false).tiled).toBe(false);
  expect(markWidths(2.9, 2, false).tiled).toBe(true);
  expect(markWidths(3, 2, false).tiled).toBe(false);
});

test("hidden under a page, the renderer queues no frame however often it is marked; shown again it draws once, at once", () => {
  const asked: FrameRequestCallback[] = [];
  const { requestAnimationFrame: ask, cancelAnimationFrame: cancel } = globalThis;
  globalThis.requestAnimationFrame = (run) => asked.push(run);
  globalThis.cancelAnimationFrame = () => {};
  try {
    let drawn = 0;
    const frames = pace(() => drawn++);
    frames.hide(true);
    frames.touch();
    frames.touch();
    frames.draw();
    expect([asked.length, drawn]).toEqual([0, 0]);
    frames.hide(false);
    expect([asked.length, drawn]).toEqual([0, 1]);
    // Nothing marked while hidden, nothing drawn on the return.
    frames.hide(true);
    frames.hide(false);
    expect(drawn).toBe(1);
    frames.touch();
    expect(asked.length).toBe(1);
  } finally {
    Object.assign(globalThis, { requestAnimationFrame: ask, cancelAnimationFrame: cancel });
  }
});

test("a_drawing_buffer_is_the_canvas_box_in_device_px_whole", () => {
  // 681 CSS px at 2.5 (125% on a 2x screen) is 1702.5: Chromium's snapped box, not three's floor of it.
  expect(backing(681, 2.5, 1703)).toBe(1703);
  expect(backing(681, 2.5, 1702)).toBe(1702);
  expect(backing(969, 2, 1938)).toBe(1938);
  // No measure yet, or one of the box before this size or ratio: the product, rounded.
  expect(backing(681, 2.5, undefined)).toBe(1703);
  expect(backing(681, 2.5, 1938)).toBe(1703);
  expect(backing(571, 2.4, 1428)).toBe(1370);
});

test("a lost device calls onLost once per loss, after three's own; a dispose takes the hook back first, so never then", () => {
  const seen: string[] = [];
  const renderer = { onDeviceLost: (_: unknown) => void seen.push("three") };
  const release = heedLoss(renderer, () => seen.push("lost"));
  renderer.onDeviceLost({});
  expect(seen).toEqual(["three", "lost"]);
  release();
  // A dispose's own loss: three's WebGL `loseContext`.
  renderer.onDeviceLost({});
  expect(seen).toEqual(["three", "lost"]);
});

/** A WebGL renderer as three 0.188 leaves it: a dispose that, given a canvas, never loses the context. */
function webgl(order: string[]) {
  const lose = { loseContext: () => void order.push("lose") };
  const gl = { getExtension: (name: string) => (name === "WEBGL_lose_context" ? lose : null) };
  const renderer = { backend: { gl }, dispose: async () => void order.push("dispose") };
  return renderer as unknown as Parameters<typeof disposeRenderer>[0];
}

test("a dispose loses a removed canvas's WebGL context, after three's own dispose", async () => {
  const order: string[] = [];
  await disposeRenderer(webgl(order), { isConnected: false } as HTMLCanvasElement);
  expect(order).toEqual(["dispose", "lose"]);
});

test("a dispose keeps the context of a canvas still in the page, which React's double effect hands to the next renderer", async () => {
  const order: string[] = [];
  await disposeRenderer(webgl(order), { isConnected: true } as HTMLCanvasElement);
  expect(order).toEqual(["dispose"]);
});

test("a WebGPU renderer, which has no WebGL context, disposes without one", async () => {
  const order: string[] = [];
  const renderer = { backend: { isWebGPUBackend: true }, dispose: async () => void order.push("dispose") };
  await disposeRenderer(renderer as unknown as Parameters<typeof disposeRenderer>[0], { isConnected: false } as HTMLCanvasElement);
  expect(order).toEqual(["dispose"]);
});

test("a pan inside the margin the drawings were built with keeps them; a zoom, a reshaped price scale or a pan past the margin rebuilds", () => {
  const built = { i0: 100, i1: 200, p0: 50, p1: 60, priceH: 400 };
  expect(objectsStand(null, built)).toBe(false);
  expect(objectsStand(built, built)).toBe(true);
  expect(objectsStand(built, { ...built, i0: 100 + 30.1, i1: 200 + 30.1 })).toBe(true);
  expect(objectsStand(built, { ...built, i0: 0, i1: 100, p0: 41, p1: 51 })).toBe(true);
  expect(objectsStand(built, { ...built, i0: 99, i1: 201 })).toBe(false);
  expect(objectsStand(built, { ...built, p1: 61 })).toBe(false);
  expect(objectsStand(built, { ...built, priceH: 401 })).toBe(false);
  expect(objectsStand(built, { ...built, i0: 100.5, i1: 300.5 })).toBe(false);
  expect(objectsStand(built, { ...built, i0: 0 - 0.01, i1: 99.99 })).toBe(false);
  expect(objectsStand(built, { ...built, p0: 39.9, p1: 49.9 })).toBe(false);
});

test("a buffer is rewritten where it is when its length holds, never replaced", () => {
  const buffer = { array: new Float32Array([1, 2, 3, 4]), needsUpdate: false };
  const same = buffer.array;
  expect(rewrite(buffer, new Float32Array([5, 6, 7, 8]))).toBe(true);
  expect(buffer.array).toBe(same);
  expect([...buffer.array]).toEqual([5, 6, 7, 8]);
  expect(buffer.needsUpdate).toBe(true);
  buffer.needsUpdate = false;
  expect(rewrite(buffer, new Float32Array([1, 2, 3]))).toBe(false);
  expect([...buffer.array]).toEqual([5, 6, 7, 8]);
  expect(buffer.needsUpdate).toBe(false);
});

test("a tick rewrites the series' tail where it is: from the changed segment on, the rest of the buffer untouched", () => {
  const buffer = { array: new Float32Array([1, 2, 3, 4, 5, 6, 7, 8]), needsUpdate: false };
  const same = buffer.array;
  expect(rewrite(buffer, new Float32Array([9, 10]), 6)).toBe(true);
  expect(buffer.array).toBe(same);
  expect([...buffer.array]).toEqual([1, 2, 3, 4, 5, 6, 9, 10]);
  expect(buffer.needsUpdate).toBe(true);
  buffer.needsUpdate = false;
  // A tail that no longer reaches the buffer's end (a bar was added) is not written.
  expect(rewrite(buffer, new Float32Array([1, 2, 3]), 6)).toBe(false);
  expect(rewrite(buffer, new Float32Array([1]), 6)).toBe(false);
  expect([...buffer.array]).toEqual([1, 2, 3, 4, 5, 6, 9, 10]);
  expect(buffer.needsUpdate).toBe(false);
});

test("the tail's pairs and bands are the whole series' from the changed bar on", () => {
  const n = 500;
  const bars = Array.from({ length: n }, (_, i) => ({ i, h: 10 + Math.sin(i / 7) + 1, l: 10 + Math.sin(i / 7) - 1, c: 10 + Math.sin(i / 7) }));
  const closes = bars.map((bar) => bar.c);
  for (const from of [0, 1, n - 3, n - 2, n - 1]) {
    expect(tailPairs(closes.slice(from), from)).toEqual(segments(closes).slice(from));
    for (const [a, b] of [["h", "c"], ["c", "l"]] as const) expect(tailBands(bars, a, b, from)).toEqual(tailBands(bars, a, b, 0).slice(from));
  }
  expect(tailPairs(closes.slice(n - 1), n - 1)).toEqual([]);
  expect(tailBands(bars, "h", "c", 0)[7]).toEqual([7, bars[7]!.h, bars[7]!.c, 8, bars[8]!.h, bars[8]!.c]);
});
