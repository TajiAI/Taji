import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { renderToStaticMarkup } from "react-dom/server";
import type { Indicator, Meta, ScriptCard, ScriptCell, ScriptTable } from "./marks";
import { layoutPanes, SEPARATOR, stripsOf } from "./panes";
import type { StackPane } from "@taji/kit/chart/view";
import ScriptTables from "./ScriptTables";

const SHOWN: Meta["show"] = { values: true, inputs: true, scale_labels: true, lines: true, boxes: true, labels: true, tables: true, interval: true };
const cell = (row: number, column: number, text: string, more: Partial<ScriptCell> = {}): ScriptCell => ({ column, row, text, color: "#ff9800", bg: null, halign: "left", size: "normal", ...more });
const table = (position: ScriptTable["position"], more: Partial<ScriptTable> = {}): ScriptTable => ({ position, columns: 2, rows: 3, bg: null, frame: null, frame_width: 0, border: null, cells: [], ...more });
/** A zero-output binding `id` on `pane` holding `tables`. */
const dashboard = (id: string, tables: ScriptTable[], o: { pane?: "overlay" | "subplot"; show?: Partial<Meta["show"]> } = {}): Indicator => ({
  id,
  name: "",
  valueless: true,
  pane: o.pane ?? "overlay",
  meta: { name: "Dashboard", definition: "dashboard@1", legend: [], levels: [], fills: [], show: { ...SHOWN, ...o.show }, drawings: { lines: [], tables } },
  v: [null],
});
const BANDS = [
  { top: 300, h: 100, p0: 0, p1: 1 },
  { top: 400, h: 120, p0: 0, p1: 1 },
];
const draw = (indicators: Indicator[], strips: number[], hidden: string[] = [], bands = BANDS) =>
  renderToStaticMarkup(<ScriptTables indicators={indicators} strips={strips} bands={bands} hidden={new Set(hidden)} price={(v) => v.toFixed(2)} />);

test("each table sits in its binding's region: an overlay's the price region, a subplot's its strip", () => {
  const html = draw([dashboard("a", [table("top_right")]), dashboard("b", [table("bottom_left")], { pane: "subplot" })], [-1, 1]);
  expect(html).toContain('<div class="st-region" data-price="true" data-binding="a"><div class="st-table" data-pos="top_right"');
  expect(html).toContain('<div class="st-region" style="top:400px;height:120px" data-binding="b"><div class="st-table" data-pos="bottom_left"');
  // A strip with no height draws nothing.
  expect(draw([dashboard("b", [table("top_left")], { pane: "subplot" })], [0], [], [{ top: 300, h: 0, p0: 0, p1: 1 }])).toBe("");
});

test("the price region is the pane's View.priceTop and priceH .chart carries them; a 0-tall price region (a strip maximized) draws no overlay table", () => {
  const css = readFileSync(new URL("./tables.css", import.meta.url), "utf8");
  expect(css).toContain(".st-region[data-price]{top:var(--main-top,0px);bottom:var(--main-below,0px)}");
  expect(css).toContain('.chart[data-main-hidden="true"] .st-region[data-price]{display:none}');
});

test("an overlay's table keeps the price region with the price pane reordered under a strip, a strip's table its strip", () => {
  const pane = (main: boolean, id: string, share: number): StackPane => ({ main, indicators: [id], share, collapsed: false, maximized: false });
  const stack = [pane(false, "m", 1), pane(true, "a", 2)];
  const indicators = [dashboard("a", [table("top_right")]), dashboard("m", [table("top_left")], { pane: "subplot" })];
  const plotH = 601;
  const [strip, price] = layoutPanes(stack, plotH) as [{ top: number; h: number }, { top: number; h: number }];
  expect(price).toEqual({ top: strip.h + SEPARATOR, h: plotH - strip.h - SEPARATOR });
  // Pane.tsx's `--main-top` and `--main-below` over the plot-tall `.script-tables` bound the price pane's band.
  const source = readFileSync(new URL("./Pane.tsx", import.meta.url), "utf8");
  expect(source).toContain('"--main-top": `${layout.price.top}px`');
  expect(source).toContain('"--main-below": `${plot.h - layout.price.top - layout.price.h}px`');
  const strips = stripsOf(stack, indicators);
  expect(strips).toEqual([-1, 0]);
  const html = draw(indicators, strips, [], [{ ...strip, p0: 0, p1: 1 }]);
  expect(html).toContain('<div class="st-region" data-price="true" data-binding="a">');
  expect(html).toContain(`<div class="st-region" style="top:0;height:${strip.h}px" data-binding="m">`);
});

const rules = (file: string) => Object.fromEntries([...readFileSync(new URL(file, import.meta.url), "utf8").matchAll(/([^{}\n]+)\{([^}]*)\}/g)].map((m) => [m[1]!.trim(), m[2]!]));
const px = (css: string, prop: string) => css.match(new RegExp(`${prop}:([\\d.]+)px`))?.[1];

test("a cell's text is the px at each size.*, its row that and the padding either side (16 / 19 / 26 / 36 / 62), the padding across the measured inset", () => {
  const tokens = rules(import.meta.resolve("@taji/kit/tokens.css"));
  const css = rules("./tables.css");
  const token = (name: string) => Number(tokens[":root"]!.match(new RegExp(`--fs-script-${name}: ([\\d.]+)px`))![1]);
  expect(css[".st-table"]).toContain("line-height:1");
  const measured = { tiny: [8, 16, 4], small: [10, 19, 4], normal: [14, 26, 5], large: [20, 36, 7], huge: [36, 62, 11] } as const;
  for (const [size, [text, row, across]] of Object.entries(measured)) {
    const rule = css[`.st-cell[data-size="${size}"]`]!;
    expect(rule).toContain(`font-size:var(--fs-script-${size})`);
    expect(token(size)).toBe(text);
    const pad = rule.match(/padding:([\d.]+)px(?: ([\d.]+)px)?/)!;
    const [vertical, horizontal] = [Number(pad[1]), Number(pad[2] ?? pad[1])];
    expect(text + 2 * vertical).toBe(row);
    expect(horizontal).toBe(across);
  }
  // Each cell centres its own text in the row's tallest.
  expect(css[".st-cell"]).toContain("align-content:center");
});

test("a table fits proportional digits and sits under the canvas, so the plots draw over it", () => {
  const css = rules("./tables.css");
  expect(css[".st-table"]).toContain("font-variant-numeric:proportional-nums");
  const chart = rules("./chart.css");
  expect(css[".script-tables,.script-cards"]).toContain("z-index:0");
  expect(chart[".plot canvas"]).toContain("z-index:1");
  // A selected drawing's box is a plot layer over the canvas.
  expect(chart[".sel-box"]).toContain("z-index:2");
});

test("a table sits 10 px from the pane's edges at every position, centred ones centred", () => {
  const css = rules("./tables.css");
  for (const key of ['[data-pos^="top"]{top', '[data-pos^="bottom"]{bottom', '[data-pos$="left"]{left', '[data-pos$="right"]{right'])
    expect(readFileSync(new URL("./tables.css", import.meta.url), "utf8")).toContain(`:is(.st-table,.st-card)${key}:10px}`);
  expect(css[':is(.st-table,.st-card)[data-pos^="middle"]']).toContain("top:50%");
  expect(css[':is(.st-table,.st-card)[data-pos$="center"]']).toContain("left:50%");
});

test("frame_width is an outline outside the cells, so the 10 px margin stays; none at 0 or without a colour", () => {
  const html = (o: Partial<ScriptTable>) => draw([dashboard("a", [table("top_right", { cells: [cell(0, 0, "x")], ...o })])], [-1]);
  expect(html({ frame: "#ff0000", frame_width: 3 })).toContain("outline:3px solid #ff0000");
  expect(html({ frame: "#ff0000", frame_width: 3 })).not.toMatch(/border|margin|padding/);
  expect(html({ frame: "#ff0000", frame_width: 0 })).not.toContain("outline");
  expect(html({ frame: null, frame_width: 3 })).not.toContain("outline");
});

test("cells fill a columns × rows grid row by row, each in its colour, background and alignment; an empty one keeps its background", () => {
  const cells = [cell(0, 0, "ADR%"), cell(0, 1, "2.10%", { halign: "right" }), cell(1, 0, ""), cell(1, 1, "1.4", { bg: "#00000080", size: "large" }), cell(2, 0, "Float", { bg: "up" })];
  const html = draw([dashboard("a", [table("top_right", { cells, bg: "#131722", frame: "#2962ff", frame_width: 2, border: "#434651" })])], [-1]);
  expect(html).toContain('style="grid-template-columns:repeat(2, auto);background:#131722;outline:2px solid #2962ff"');
  const shown = [...html.matchAll(/<span class="st-cell" data-size="(\w+)" style="([^"]*)">([^<]*)<\/span>/g)].map((m) => [m[3], m[1], m[2]]);
  expect(shown.map(([text]) => text)).toEqual(["ADR%", "2.10%", "", "1.4", "Float", ""]);
  expect(shown[1]).toEqual(["2.10%", "normal", "color:#ff9800;text-align:right;border-left:1px solid #434651"]);
  expect(shown[2]![2]).toBe("color:#ff9800;text-align:left;border-top:1px solid #434651");
  expect(shown[3]).toEqual(["1.4", "large", "color:#ff9800;background:#00000080;text-align:left;border-left:1px solid #434651;border-top:1px solid #434651"]);
  expect(shown[4]![2]).toContain("background:var(--up)");
  // A null frame, border and background draw none.
  const bare = draw([dashboard("a", [table("top_right", { cells: [cell(0, 0, "x")] })])], [-1]);
  expect(bare).not.toMatch(/border|background/);
});

test("nothing draws with show.tables off, the chart's interval hidden, or the legend's eye on the binding", () => {
  const one = (show: Partial<Meta["show"]>) => draw([dashboard("a", [table("top_right")], { show })], [-1]);
  expect(one({})).toContain("st-table");
  expect(one({ tables: false })).toBe("");
  expect(one({ interval: false })).toBe("");
  expect(draw([dashboard("a", [table("top_right")])], [-1], ["a"])).toBe("");
});

test("a zero-output binding's table draws, and a valued binding's too, off its first output's strip", () => {
  const valued: Indicator = { id: "m", name: "macd", pane: "subplot", meta: { ...dashboard("m", [table("top_left")]).meta! }, v: [1] };
  const html = draw([dashboard("a", [table("top_right")]), valued, { ...valued, name: "signal" }], [-1, 0, 0]);
  expect(html).toContain('data-binding="a"><div class="st-table" data-pos="top_right"');
  expect(html).toContain('<div class="st-region" style="top:300px;height:100px" data-binding="m"><div class="st-table" data-pos="top_left"');
  expect(html.match(/data-binding="m"/g)).toHaveLength(1);
});

const value = (label: string, v: number | null, unit: ScriptCard["values"][number]["unit"], signed = false) => ({ label, value: v, unit, signed });
const card = (position: ScriptTable["position"], more: Partial<ScriptCard> = {}): ScriptCard => ({ position, pill: null, caption: "", estimate: false, values: [value("Net", 4_320_000_000, "usd", true)], ...more });
/** A binding `id` holding `tables` and `cards`. */
const holding = (id: string, drawings: { tables?: ScriptTable[]; cards?: ScriptCard[] }, show: Partial<Meta["show"]> = {}): Indicator => {
  const one = dashboard(id, drawings.tables ?? [], { show });
  return { ...one, meta: { ...one.meta!, drawings: { lines: [], tables: drawings.tables ?? [], cards: drawings.cards } } };
};

test("a card draws its pill with the tone's glyph, its head and each value formatted from its unit", () => {
  const full = card("top_left", {
    pill: { text: "Long gamma", tone: "positive" },
    caption: "USD per 1% move",
    estimate: true,
    values: [value("Net", 4_320_000_000, "usd", true), value("Puts", -1_500_000, "usd", true), value("Magnet", 6000, "price"), value("Flip", null, "price"), value("Skew", 0.5, "ratio")],
  });
  const html = draw([holding("a", { cards: [full] })], [-1]);
  expect(html).toContain('<div class="script-cards"><div class="st-region" data-price="true" data-binding="a"><section class="st-card" data-pos="top_left" data-eid="pane.card" aria-label="Dashboard card" style="--few:4;--all:5">');
  expect(html).toContain('<header><span class="st-pill" data-tone="positive"><i>+</i>Long gamma</span><span>USD per 1% move · estimate</span></header>');
  const shown = [...html.matchAll(/<dt>([^<]*)<\/dt><dd>([^<]*)(?:<small>([^<]*)<\/small>)?<\/dd>/g)].map((m) => [m[1], m[2], m[3] ?? ""]);
  expect(shown).toEqual([
    ["Net", "+4.32", "B"],
    ["Puts", "−1.50", "M"],
    ["Magnet", "6000.00", ""],
    ["Flip", "—", ""],
    ["Skew", "0.50", ""],
  ]);
  expect(html).not.toContain("st-table");
});

test("a card without a pill or head draws only its values; a neutral pill has no glyph, a negative one the minus", () => {
  expect(draw([holding("a", { cards: [card("top_left")] })], [-1])).not.toContain("<header>");
  const pill = (tone: "neutral" | "negative") => draw([holding("a", { cards: [card("top_left", { pill: { text: "Flat", tone } })] })], [-1]);
  expect(pill("neutral")).toContain('<span class="st-pill" data-tone="neutral">Flat</span>');
  expect(pill("negative")).toContain("<i>−</i>Flat");
});

test("a table, then a card at its position, leaves the one card", () => {
  expect(draw([holding("a", { tables: [table("top_left")] })], [-1])).toContain("st-table");
  const after = draw([holding("a", { cards: [card("top_left")] })], [-1]);
  expect(after.match(/class="st-card"/g)).toHaveLength(1);
  expect(after).not.toContain("st-table");
});

test("a card follows the binding's eye, the chart's interval and its strip's height, not show.tables", () => {
  const one = (show: Partial<Meta["show"]>) => draw([holding("a", { cards: [card("top_left")] }, show)], [-1]);
  expect(one({ tables: false })).toContain("st-card");
  expect(one({ interval: false })).toBe("");
  expect(draw([holding("a", { cards: [card("top_left")] })], [-1], ["a"])).toBe("");
  expect(draw([{ ...holding("b", { cards: [card("top_left")] }), pane: "subplot" }], [0], [], [{ top: 300, h: 0, p0: 0, p1: 1 }])).toBe("");
});

test("cards sit over the canvas and under the crosshair and the legend; on a strip the top places clear the legend row", () => {
  const css = rules("./tables.css");
  const chart = rules("./chart.css");
  expect(css[".script-cards"]).toContain("z-index:2");
  expect(css[".script-tables,.script-cards"]).toContain("pointer-events:none");
  expect(Number(chart[".plot canvas"]!.match(/z-index:(\d+)/)![1])).toBeLessThan(2);
  expect(css['.st-region:not([data-price]) .st-card[data-pos^="top"]']).toContain("top:34px");
  expect(css[".st-card"]).toContain("width:calc(100px * var(--cols))");
});

test("a card is four columns, or every value in one row where its region is too short for two rows and wide enough for one", () => {
  const eight = card("top_left", { values: Array.from({ length: 8 }, (_, k) => value(`V${k}`, k, "usd")) });
  expect(draw([holding("a", { cards: [eight] })], [-1])).toContain('style="--few:4;--all:8"');
  const css = readFileSync(new URL("./tables.css", import.meta.url), "utf8");
  expect(css).toContain(".script-cards .st-region{container-type:size}");
  expect(rules("./tables.css")[".st-card"]).toContain("--cols:var(--few)");
  expect(css).toContain("@container (max-height:150px) and (min-width:820px){.st-card{--cols:var(--all)}}");
});
