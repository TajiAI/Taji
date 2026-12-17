import { expect, test } from "bun:test";
import { createElement, isValidElement, type ReactElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { fixture } from "@taji/plugin/test";
import { MINE, type CatalogRow } from "./Catalog";
import { changeOf, postOf, styleWordsOf } from "./IndicatorSettings";
import { looksOf } from "./looks";
import { InputRows, readyOf, sourceOf, sourcesOf, timeframesOf, withCalc, wordsOf } from "./InputRows";
import { edited, PLOT_ICONS, PlotStyleMenu, plotStyles, splitWord, StyleRows, styled, wordOf, type Style } from "./StyleRows";
import { Choice, Swatch } from "@taji/kit/chart/Sheet";
import type { Indicator } from "./marks";

const CHART = "desk/d/chart/1";
const ROWS = fixture<{ rows: CatalogRow[] }>("wire/catalog.json").rows.filter((one) => one.kind === "indicator");
const row = (id: string) => ROWS.find((one) => one.id === id)!;
const SMA = "0199a1b2-0000-7000-8000-0000000005a1";
const OBV = "0199a1b2-0000-7000-8000-0000000005ab";
const SHOWN = { values: true, inputs: true, scale_labels: true, lines: true, boxes: true, labels: true, tables: true, interval: true };
const meta = (name: string) => ({ name, definition: "", legend: [], levels: [], fills: [], show: SHOWN });
/** The pane's outputs as the indicators stream frames them: SMA's, then OBV's. */
const PANE: Indicator[] = [
  { id: SMA, name: "sma", meta: meta("MA"), plot: { title: "MA", color: "", offset: 0, width: 1, visible: true }, v: [] },
  { id: OBV, name: "obv", meta: meta("OBV"), plot: { title: "OnBalanceVolume", color: "", offset: 0, width: 1, visible: true }, v: [] },
];
/** A Desk's custom as `desk/<id>/catalog` serves it: its schema off its manifest, a source input under its own key. */
const CUSTOM: CatalogRow = {
  id: "rsi_ts@1",
  kind: "indicator",
  title: "rsi_ts",
  about: "",
  origin: "yours",
  schema: {
    "x-order": ["length", "price_source", "smooth", "calc"],
    properties: {
      length: { type: "integer", default: 14, minimum: 1, maximum: 200 },
      price_source: { format: "source", default: "close" },
      smooth: { type: "boolean", default: false },
      calc: { type: "string" },
      style: { type: "object" },
    },
  } as CatalogRow["schema"],
  indicator: {
    name: "rsi_ts",
    short: "rsi_ts",
    category: MINE,
    defaults: { length: 14, price_source: "close", smooth: false },
    plots: [{ name: "rsi", title: "RSI", kind: "line", color: "#7e57c2" }],
  },
};
const MACD = { fast: 12, slow: 26, signal: 9, osc_ma_type: "ema", signal_ma_type: "ema" };
/** What Ok posts after `edits` to the style of `kept`, MACD's params. */
const post = (kept: Record<string, unknown>, ...edits: [(string | number)[], unknown][]) =>
  changeOf(CHART, "macd", kept, styled(kept, edits.reduce((style, [path, value]) => edited(style, path, value), (kept.style ?? {}) as Style)))?.body as { id: string; params: Record<string, unknown> } | undefined;
const PALETTE = { accent: "#d8b46a", up: "#089981", down: "#f23645" };

test("Ok with nothing changed, as Cancel, posts nothing, whatever the params' key order", () => {
  expect(changeOf(CHART, "rsi", { length: 14 }, { length: 14 })).toBeNull();
  const style = { plots: { rsi: { width: 2, color: "#2962ff" } } };
  expect(changeOf(CHART, "rsi", { style, length: 14 }, styled({ length: 14 }, { plots: { rsi: { color: "#2962ff", width: 2 } } }))).toBeNull();
  expect(changeOf(CHART, "rsi", { length: 14, style: { plots: {} } }, styled({ length: 14 }, { plots: {} }))).toBeNull();
});

test("Ok posts the params whole in one update_indicator, one undo step", () => {
  expect(changeOf(CHART, "rsi", { length: 14 }, { length: 21 })).toEqual({ path: `${CHART}/update_indicator`, body: { id: "rsi", params: { length: 21 } } });
});

test("an edit previews the draft, no undo step, once the kernel would take it and the chart does not already show it", () => {
  const rsi = row("rsi@1");
  const at = (draft: Record<string, unknown>, shown = { length: 14 }) => postOf(CHART, "rsi", "edit", { kept: { length: 14 }, shown, draft, ready: readyOf(rsi, draft), client: "w1" });
  expect(at({ length: 21 })).toEqual({ path: `${CHART}/update_indicator`, body: { id: "rsi", params: { length: 21 }, preview: true, expect: { length: 14 }, client: "w1" } });
  // A half-typed Length (the field empty, or below its minimum) posts nothing.
  expect(at({ length: "" })).toBeNull();
  expect(at({ length: 0 })).toBeNull();
  expect(at({ length: 21 }, { length: 21 })).toBeNull();
});

test("Ok after previews is one undo step back to the kept params, even when the chart already shows the draft", () => {
  const ok = (shown: Record<string, unknown>, draft: Record<string, unknown>) => postOf(CHART, "rsi", "ok", { kept: { length: 14 }, shown, draft, ready: true })?.body;
  expect(ok({ length: 21 }, { length: 21 })).toEqual({ id: "rsi", params: { length: 21 }, was: { length: 14 }, expect: { length: 21 } });
  expect(ok({ length: 21 }, { length: 50 })).toEqual({ id: "rsi", params: { length: 50 }, was: { length: 14 }, expect: { length: 21 } });
  // Nothing previewed: the agent's own update, one step, said against the kept params.
  expect(ok({ length: 14 }, { length: 50 })).toEqual({ id: "rsi", params: { length: 50 }, expect: { length: 14 } });
  // Edited back to the kept params: no step; a preview off them is put back.
  expect(ok({ length: 14 }, { length: 14 })).toBeUndefined();
  expect(ok({ length: 21 }, { length: 14 })).toEqual({ id: "rsi", params: { length: 14 }, preview: true, expect: { length: 21 } });
});

test("Cancel previews the kept params back only after a preview moved the chart, the undo stack untouched", () => {
  const cancel = (shown: Record<string, unknown>) => postOf(CHART, "rsi", "cancel", { kept: { length: 14 }, shown, draft: { length: 50 }, ready: false })?.body;
  expect(cancel({ length: 21 })).toEqual({ id: "rsi", params: { length: 14 }, preview: true, expect: { length: 21 } });
  expect(cancel({ length: 14 })).toBeUndefined();
});

test("a colour and its opacity post as #rrggbbaa, opaque as #rrggbb", () => {
  expect(wordOf("#2962FF", 0.5)).toBe("#2962ff80");
  expect(wordOf("#2962ff", 1)).toBe("#2962ff");
  expect(post(MACD, [["plots", "macd", "color"], wordOf("#2962ff", 0.5)])).toEqual({ id: "macd", params: { ...MACD, style: { plots: { macd: { color: "#2962ff80" } } } } });
});

test("a token reads one way in the legend and the picker, and a P3 token posts as its sRGB hex", () => {
  const p3 = { ...PALETTE, up: "color(display-p3 0.03 0.6 0.5)" };
  for (const word of ["accent", "up", "down", "#2962ff"]) {
    const [look] = looksOf([{ id: "a", name: "a", color: word, v: [] } as Indicator], p3);
    expect(splitWord(word, p3, "#6494f2").color).toBe(look!.color!);
  }
  expect(splitWord("", p3, "#6494f2")).toEqual({ color: "#6494f2", opacity: 1 });
  const painted: string[] = [];
  let css = "";
  const canvas = {
    getContextAttributes: () => ({ colorSpace: "srgb" }),
    get fillStyle() {
      return css;
    },
    set fillStyle(value: string) {
      css = value;
    },
    fillRect: () => painted.push(css),
    getImageData: () => ({ data: Uint8ClampedArray.from([8, 153, 129, 255]) }),
  } as unknown as CanvasRenderingContext2D;
  const { color, opacity } = splitWord("up", p3, "");
  expect(wordOf(color, 0.5, canvas)).toBe("#08998180");
  expect(wordOf(color, opacity, canvas)).toBe("#089981");
  expect(painted).toEqual(["color(from color(display-p3 0.03 0.6 0.5) srgb r g b / 1)"]);
});

test("a thickness posts as width, an unticked plot as visible: false", () => {
  expect(post(MACD, [["plots", "signal", "width"], 3])?.params.style).toEqual({ plots: { signal: { width: 3 } } });
  expect(post(MACD, [["plots", "hist", "visible"], false])?.params.style).toEqual({ plots: { hist: { visible: false } } });
});

test("Visibility: unticking Days posts false, Hours 2–4 its range, re-ticking drops the unit", () => {
  expect(post(MACD, [["visibility", "days"], false])?.params.style).toEqual({ visibility: { days: false } });
  expect(post(MACD, [["visibility", "hours"], [2, 4]])?.params.style).toEqual({ visibility: { hours: [2, 4] } });
  expect(post({ ...MACD, style: { visibility: { days: false } } }, [["visibility", "days"], undefined])?.params).toEqual(MACD);
});

test("an edit keeps the binding's other style entries; a fill or level edit lands at its index", () => {
  const kept = { ...MACD, style: { plots: { macd: { color: "#2962ff" } }, precision: 2, levels: [{ visible: false }] } };
  expect(post(kept, [["plots", "signal", "width"], 2])?.params.style).toEqual({ plots: { macd: { color: "#2962ff" }, signal: { width: 2 } }, precision: 2, levels: [{ visible: false }] });
  expect(post(kept, [["precision"], undefined])?.params.style).toEqual({ plots: { macd: { color: "#2962ff" } }, levels: [{ visible: false }] });
  expect(post({ period: 9 }, [["fills", 1, "alpha"], 0.2])?.params.style).toEqual({ fills: [null, { alpha: 0.2 }] });
});

test("Defaults posts the catalog's defaults with no style", () => {
  const kept = { ...MACD, slow: 30, style: { plots: { macd: { width: 4 } } } };
  expect(changeOf(CHART, "macd", kept, styled(row("macd@1").indicator.defaults, {}))?.body).toEqual({ id: "macd", params: MACD });
});

test("no post ever carries color", () => {
  const posts = [post(MACD, [["plots", "macd", "color"], "#ff0000"]), post(MACD, [["levels", 0, "color"], "#787b8680"]), changeOf(CHART, "rsi", { length: 14 }, { length: 21 })?.body];
  for (const one of posts) expect(Object.keys(one!)).toEqual(["id", "params"]);
});

test("a parameter reads as the dialog labels it", () => {
  expect(["period", "fast_period", "ma_type", "rth_only"].map(wordsOf)).toEqual(["Length", "Fast period", "MA type", "RTH only"]);
});

test("Source lists the field words by their served titles, then every other plot on the pane by its legend name and title; a plot posts {binding, plot}", () => {
  const sma = { period: 20 };
  const [source] = sourcesOf(row("sma@1"), PANE, SMA, sma);
  expect(source!.options.map((one) => one.name)).toEqual(["Open", "High", "Low", "Close", "Volume", "HL2", "HLC3", "OHLC4", "HLCC4", "OBV: OnBalanceVolume"]);
  // Absent, the def's own word.
  expect(source!.value).toBe("close");
  const picked = { ...sma, source: sourceOf(source!.options.at(-1)!.id) };
  expect(changeOf(CHART, SMA, sma, picked)?.body).toEqual({ id: SMA, params: { period: 20, source: { binding: OBV, plot: "obv" } } });
  expect(sourcesOf(row("sma@1"), PANE, SMA, picked)[0]!.value).toBe(source!.options.at(-1)!.id);
  expect(sourceOf("hl2")).toBe("hl2");
  expect(sourcesOf(row("ichimoku@1"), PANE, "ichimoku", {})).toEqual([]);
});

test("a custom's Inputs are its manifest's, its source input the Source select under its own key", () => {
  const [source] = sourcesOf(CUSTOM, PANE, "custom", CUSTOM.indicator.defaults);
  expect([source!.key, source!.value]).toEqual(["price_source", "close"]);
  const html = renderToStaticMarkup(createElement(InputRows, { row: CUSTOM, params: CUSTOM.indicator.defaults, onParams: () => {}, onCommit: () => {}, indicators: PANE, id: "custom", timeframe: "5m" }));
  expect(html).toContain('aria-label="Length"');
  expect(html).toContain("Smooth");
  expect(html).toMatch(/aria-label="Price source"[^>]*><span class="select-v">close<\/span>/);
  expect(html).not.toContain('type="number" aria-label="Price source"');
  expect(html).not.toContain(">Style<");
  expect(readyOf(CUSTOM, CUSTOM.indicator.defaults)).toBe(true);
});

test("Timeframe is Chart, then the interval menu's words above the chart's; 1h posts calc, Chart drops it", () => {
  expect(timeframesOf("30m").map((one) => one.id)).toEqual(["chart", "45m", "1h", "2h", "3h", "4h", "D", "W", "M", "3M", "6M", "12M"]);
  expect(timeframesOf("D").map((one) => one.name)).toEqual(["Chart", "1 week", "1 month", "3 months", "6 months", "12 months"]);
  const sma = { period: 20 };
  const hourly = withCalc(sma, "1h");
  expect(changeOf(CHART, SMA, sma, hourly)?.body).toEqual({ id: SMA, params: { period: 20, calc: "1h" } });
  expect(changeOf(CHART, SMA, hourly, withCalc(hourly, "chart"))?.body).toEqual({ id: SMA, params: { period: 20 } });
});

test("every sheet's untouched defaults keep Ok enabled; the settings stay out of the inputs' check", () => {
  for (const one of ROWS) expect([one.id, readyOf(one, one.indicator.defaults)]).toEqual([one.id, true]);
  expect(readyOf(row("sma@1"), { period: 20, source: { binding: OBV, plot: "obv" }, calc: "1h", origin: 1_790_000_000 })).toBe(true);
  expect(readyOf(row("sma@1"), { period: "x" })).toBe(false);
});

/** The Style tab's markup for `entries`, its section heads and its checkboxes' words. */
const styleOf = (entries: Indicator[], definition?: CatalogRow) => {
  const html = renderToStaticMarkup(createElement(StyleRows, { entries, row: definition, style: {}, onStyle: () => {}, onCommit: () => {}, palette: PALETTE, slot: () => "#6494f2" }));
  return { html, sections: [...html.matchAll(/class="sh-sec"><span>([^<]+)</g)].map((m) => m[1]), checks: [...html.matchAll(/class="sh-box"[^>]*\/><span>([^<]+)</g)].map((m) => m[1]) };
};

test("a zero-output binding's Style is Graphic objects and Input values only", () => {
  const drawings = { lines: [{ x1: 1, y1: 1, x2: 2, y2: 2, color: "#2962ff", width: 1, style: "solid" as const }], tables: [] };
  const zigzag: Indicator = { id: "z", name: "", valueless: true, meta: { ...meta("Zigzag"), drawings }, v: [] };
  expect(styleOf([zigzag])).toMatchObject({ sections: ["Graphic objects", "Input values"], checks: ["Lines", "Inputs in status line"] });
  const table = { position: "top_right" as const, columns: 1, rows: 1, bg: null, frame: null, frame_width: 0, border: null, cells: [] };
  expect(styleOf([{ ...zigzag, meta: { ...meta("Dashboard"), drawings: { lines: [], tables: [table] } } }]).checks).toEqual(["Tables", "Inputs in status line"]);
});

test("a script drawing lines, boxes, labels and tables has the Graphic objects rows in its order", () => {
  const table = { position: "top_right" as const, columns: 1, rows: 1, bg: null, frame: null, frame_width: 0, border: null, cells: [] };
  const drawings = {
    lines: [{ x1: 1, y1: 1, x2: 2, y2: 2, color: "#2962ff", width: 1, style: "solid" as const }],
    labels: [{ x: 1, y: 1, text: "a", yloc: "price" as const, color: "#2962ff", style: "label_down", textcolor: "#fff", size: "normal" as const, textalign: "center" as const, tooltip: null }],
    boxes: [{ left: 1, top: 2, right: 2, bottom: 1, border_color: null, border_width: 1, border_style: "solid" as const, extend: "none" as const, bg: null, text: "", text_color: "#fff", text_size: "auto" as const, text_halign: "center" as const, text_valign: "center" as const }],
    tables: [table],
  };
  const all: Indicator = { id: "z", name: "", valueless: true, meta: { ...meta("Objects"), drawings }, v: [] };
  expect(styleOf([all]).checks).toEqual(["Lines", "Boxes", "Pane labels", "Tables", "Inputs in status line"]);
  expect(styleOf([{ ...all, meta: { ...meta("Objects"), drawings: { lines: [], labels: drawings.labels, tables: [] } } }]).checks).toEqual(["Pane labels", "Inputs in status line"]);
});

test("a candle's or bar's Style is one row: the first column's, since the other three draw nothing of their own", () => {
  const parts = (style: "candle" | "bar"): Indicator[] =>
    ["open", "high", "low", "close"].map((part) => ({ id: "c", name: `cvd.${part}`, style, meta: meta("CVD"), plot: { title: `CVD ${part}`, color: "", offset: 0, width: 1, visible: true }, v: [] }));
  for (const style of ["candle", "bar"] as const) expect(styleOf(parts(style)).checks).toEqual(["CVD open", "Labels on price scale", "Values in status line", "Inputs in status line"]);
});

test("MACD's Style: each output in order, its painted histogram's Color 0..3, the Zero level, then the shown values", () => {
  const plot = (title: string, colors?: string[]) => ({ title, color: colors?.[0] ?? "accent", ...(colors ? { colors } : {}), offset: 0, width: 1, visible: true });
  const look = { ...meta("MACD"), levels: [{ value: 0, color: "#787b86" }] };
  const hist = ["#26a69a", "#b2dfdb", "#ffcdd2", "#ff5252"];
  const macd: Indicator[] = [
    { id: "m", name: "hist", style: "columns", meta: look, plot: plot("Histogram", hist), v: [] },
    { id: "m", name: "macd", style: "line", meta: look, plot: plot("MACD"), v: [] },
    { id: "m", name: "signal", style: "line", meta: look, plot: plot("Signal line"), v: [] },
  ];
  const { html, sections, checks } = styleOf(macd, row("macd@1"));
  expect(sections).toEqual(["Output values", "Input values"]);
  expect(checks).toEqual(["Histogram", "MACD", "Signal line", "0", "Labels on price scale", "Values in status line", "Inputs in status line"]);
  expect([...html.matchAll(/>(Color \d)</g)].map((m) => m[1])).toEqual(["Color 0", "Color 1", "Color 2", "Color 3"]);
  expect([...html.matchAll(/aria-label="([^"]+) plot style"[^>]*data-style="([^"]+)"/g)].map((m) => [m[1], m[2]])).toEqual([
    ["Histogram", "columns"],
    ["MACD", "line"],
    ["Signal line", "line"],
  ]);
  // A script's marker has no style to pick.
  const marker = { ...CUSTOM, indicator: { ...CUSTOM.indicator, plots: [{ name: "rsi", title: "RSI", kind: "marker", color: "" }] } };
  expect(styleOf([{ ...macd[0]!, name: "rsi" }], marker).html).not.toContain("plot style");
});

test("a computed plot or fill shows its check and no colour swatch; a palette plot beside it keeps its colours", () => {
  const fills = [{ between: { plot_at: [0, -1] as [number, number] }, title: "under", colors: [], alpha: 1, computed: true as const }];
  const look = { ...meta("Gradient"), fills };
  const plot = { title: "pos", color: "#2962ff", offset: 0, width: 2, visible: true, computed: true as const };
  const entries: Indicator[] = [
    { id: "g", name: "pos", style: "line", meta: look, plot, v: [] },
    { id: "g", name: "hist", style: "columns", meta: look, plot: { title: "hist", color: "#26a69a", colors: ["#26a69a", "#ff5252"], offset: 0, width: 1, visible: true }, v: [] },
  ];
  const { html, checks } = styleOf(entries);
  expect(checks.slice(0, 3)).toEqual(["pos", "hist", "under"]);
  expect([...html.matchAll(/aria-label="([^"]+ color[^"]*)"/g)].map((m) => m[1])).toEqual(["hist color 0", "hist color 1"]);
  // The computed plot's well is its line alone: no chip, its thickness and dash still picked.
  const well = /<button[^>]*aria-label="pos line"[^>]*>(.*?)<\/button>/.exec(html)!;
  expect(well[1]).not.toContain("sh-chip");
  expect(well[1]).toContain("sh-dash");
  const edits: [(string | number)[], unknown][] = [];
  const props = { entries, row: undefined, style: {}, onStyle: (path: (string | number)[], value: unknown) => edits.push([path, value]), onCommit: () => {}, palette: PALETTE, slot: () => "#6494f2" };
  const swatch = elements(StyleRows(props)).find((one) => one.type === Swatch && one.props.label === "pos line")!;
  expect([swatch.props.onChange, swatch.props.thickness, swatch.props.line]).toEqual([undefined, 2, "solid"]);
  (swatch.props.onThickness as (px: number) => void)(3);
  (swatch.props.onLine as (line: string) => void)("dashed");
  expect(edits).toEqual([
    [["plots", "pos", "width"], 3],
    [["plots", "pos", "line"], "dashed"],
  ]);
});

/** Every element in `node`, through each prop that holds elements (a row's `label` among them), not inside a component's own render. */
const elements = (node: unknown): ReactElement<Record<string, unknown>>[] => {
  if (Array.isArray(node)) return node.flatMap(elements);
  if (!isValidElement(node)) return [];
  return [node as ReactElement<Record<string, unknown>>, ...Object.values(node.props as object).flatMap(elements)];
};

test("every plot style the schema offers has its glyph on the button", () => {
  const offered = new Set(ROWS.flatMap((one) => (one.indicator.plots ?? []).flatMap((plot) => plotStyles(one, plot.name).map((kind) => kind.id))));
  expect(offered.size).toBeGreaterThan(0);
  expect([...offered].filter((kind) => !(kind in PLOT_ICONS))).toEqual([]);
});

test("Style's plot-style menu is the schema's x-titles in order under Price line; a style, Price line, a line style or a level's value picked writes it", () => {
  const rsi = row("rsi@1");
  const titles = ["Line", "Line with breaks", "Step line", "Step line with breaks", "Step line with diamonds", "Histogram", "Cross", "Area", "Area with breaks", "Columns", "Circles"];
  expect(plotStyles(rsi, "rsi").map((one) => one.name)).toEqual(titles);
  expect(plotStyles(rsi, "rsi")[4]!.id).toBe("step_diamonds");
  const levels = [
    { title: "RSI Upper Band", value: 70, color: "#787b86", line: "dashed" as const },
    { title: "RSI Middle Band", value: 50, color: "#787b8680", line: "dashed" as const },
  ];
  const entry: Indicator = { id: "r", name: "rsi", style: "line", meta: { ...meta("RSI"), levels, fills: [{ between: { levels: [0, 1] }, title: "Background", colors: ["#7e57c2"], alpha: 0.1 }] }, plot: { title: "RSI", color: "#7e57c2", offset: 0, width: 1, visible: true }, v: [] };
  const edits: [(string | number)[], unknown][] = [];
  let commits = 0;
  const props = { entries: [entry], row: rsi, style: {}, onStyle: (path: (string | number)[], value: unknown) => edits.push([path, value]), onCommit: () => commits++, palette: PALETTE, slot: () => "#6494f2" };
  const tree = elements(StyleRows(props));
  const menu = tree.find((one) => one.type === PlotStyleMenu)!;
  expect([menu.props.label, menu.props.value, menu.props.priceLine]).toEqual(["RSI plot style", "line", false]);
  expect((menu.props.options as { name: string }[]).map((one) => one.name)).toEqual(titles);
  (menu.props.onKind as (kind: string) => void)("step_diamonds");
  (menu.props.onPriceLine as (on: boolean) => void)(true);
  const swatch = (label: string) => tree.find((one) => one.type === Swatch && one.props.label === label)!.props;
  // A fill's colour has no line style.
  expect([swatch("RSI color").line, swatch("RSI Upper Band color").line, swatch("Background color 0").line]).toEqual(["solid", "dashed", undefined]);
  (swatch("RSI color").onLine as (line: string) => void)("dashed");
  (swatch("RSI Upper Band color").onLine as (line: string) => void)("dotted");
  const field = tree.find((one) => one.type === "input" && one.props["aria-label"] === "RSI Upper Band value")!;
  expect(field.props.defaultValue).toBe(70);
  (field.props.onBlur as (event: object) => void)({ currentTarget: { valueAsNumber: 65 } });
  // Left unchanged, a value writes nothing.
  (field.props.onBlur as (event: object) => void)({ currentTarget: { valueAsNumber: 70 } });
  expect(edits).toEqual([
    [["plots", "rsi", "kind"], "step_diamonds"],
    [["plots", "rsi", "price_line"], true],
    [["plots", "rsi", "line"], "dashed"],
    [["levels", 0, "line"], "dotted"],
    [["levels", 0, "value"], 65],
  ]);
  expect(commits).toBe(5);
  // The levels' rows read their titles.
  expect(styleOf([entry], rsi).checks).toEqual(["RSI", "Background", "RSI Upper Band", "RSI Middle Band", "Labels on price scale", "Values in status line", "Inputs in status line"]);
});

/** A layer's catalog row as the kernel serves it: its style words nested under `style`, ordered by `x-order` (not by key). */
const LAYER: CatalogRow = {
  id: "taji-orderflow.liquidity",
  kind: "layer",
  title: "Liquidity",
  about: "",
  origin: "plugin",
  schema: {
    "x-order": ["style"],
    properties: {
      style: {
        type: "object",
        "x-order": ["ramp", "scale", "upper_percentile", "lower_percentile"],
        properties: {
          lower_percentile: { type: "integer", default: 15, minimum: 0, maximum: 80 },
          ramp: { type: "string", default: "thermal", enum: ["thermal", "mono"] },
          scale: { type: "string", default: "log", enum: ["linear", "sqrt", "log"] },
          upper_percentile: { type: "integer", default: 96, minimum: 80, maximum: 100 },
        },
      },
    },
  } as unknown as CatalogRow["schema"],
  indicator: { name: "liquidity", short: "Liquidity", category: "Order flow", defaults: {} },
};
/** The layer's style words as the Style tab draws them over `style`, with what each edit calls. */
const wordsTab = (style: Style) => {
  const edits: ((was: Record<string, unknown>) => Record<string, unknown>)[] = [];
  const tree = elements(InputRows({ row: styleWordsOf(LAYER), params: style, onParams: (change) => edits.push(change), onCommit: () => {}, indicators: [], id: "l", timeframe: null }));
  return { tree, edits };
};

test("a layer's Style tab draws its declared style words in manifest order", () => {
  expect(styleWordsOf(row("sma@1"))).toBeUndefined();
  expect(styleWordsOf({ ...LAYER, schema: { properties: { style: { type: "object", properties: {} } } } as unknown as CatalogRow["schema"] })).toBeUndefined();
  const html = renderToStaticMarkup(createElement(InputRows, { row: styleWordsOf(LAYER), params: {}, onParams: () => {}, onCommit: () => {}, indicators: [], id: "l", timeframe: null }));
  const labels = [...html.matchAll(/aria-label="([^"]+)"/g)].map((m) => m[1]);
  expect(labels).toEqual(["Ramp", "Scale", "Upper percentile", "Lower percentile"]);
  expect(html).toContain('<span class="select-v">Thermal</span>');
  expect(html).toContain('value="96"');
});

test("an edit to one is the draft's params.style word", () => {
  const { tree, edits } = wordsTab({});
  const field = tree.find((one) => one.type === "input" && one.props["aria-label"] === "Upper percentile")!;
  (field.props.onChange as (event: object) => void)({ target: { value: "84" } });
  const style = edits[0]!({}) as Record<string, unknown>;
  expect(style).toEqual({ upper_percentile: 84 });
  expect(changeOf(CHART, "l", {}, styled({}, style as Style))?.body).toEqual({ id: "l", params: { style: { upper_percentile: 84 } } });
  const pick = tree.find((one) => one.type === Choice && one.props.label === "Scale")!;
  (pick.props.onChange as (word: string) => void)("linear");
  expect(edits[1]!({ upper_percentile: 84 })).toEqual({ upper_percentile: 84, scale: "linear" });
});

test("a number outside its bounds holds Ok", () => {
  const words = styleWordsOf(LAYER);
  expect(readyOf(words, {})).toBe(true);
  expect(readyOf(words, { upper_percentile: 84 })).toBe(true);
  expect(readyOf(words, { upper_percentile: 79 })).toBe(false);
  expect(readyOf(words, { lower_percentile: 81 })).toBe(false);
  expect(readyOf(words, { upper_percentile: 90.5 })).toBe(false);
  expect(readyOf(words, { upper_percentile: "" })).toBe(false);
});
