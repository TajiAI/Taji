import { expect, test } from "bun:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import type { CatalogRow } from "./Catalog";
import { InputRows, msOf, readyOf, rowsOf, sourcesOf, wallOf, wordsOf, type Schema } from "./InputRows";

const DIALECT: Schema = {
  "x-order": ["hide", "anchor", "source", "offset", "period", "mode", "on1", "mult1", "on2", "mult2", "calc", "calc_closes", "hidden_key"],
  properties: {
    hide: { type: "boolean", title: "Hide on 1D or Above", "x-tooltip": "Why" },
    anchor: { type: "string", enum: ["session", "week"], "x-titles": ["Session", "Week"], title: "Anchor Period" },
    source: { format: "source" },
    offset: { type: "integer" },
    period: { type: "integer" },
    mode: { type: "string", enum: ["stdev", "percentage"], title: "Mode", "x-group": "Bands" },
    on1: { type: "boolean", "x-group": "Bands", "x-inline": "b1" },
    mult1: { type: "number", title: "Multiplier #1", "x-group": "Bands", "x-inline": "b1", "x-active": "on1" },
    on2: { type: "boolean", "x-inline": "b2" },
    mult2: { type: "number", title: "Multiplier #2", "x-inline": "b2", "x-active": "on2" },
    calc_closes: { type: "boolean" },
    not_drawn: { type: "number", title: "Absent from x-order" },
    color_key: { type: "string", format: "color" },
  },
};

test("rowsOf draws x-order: titles and options verbatim, a group's heading once, inline properties on one row, absent keys not drawn", () => {
  const rows = rowsOf(DIALECT);
  expect(rows.map((entry) => ("group" in entry ? `# ${entry.group}` : entry.fields.map((one) => `${one.key}:${one.kind}:${one.label ?? "-"}`).join(" | ")))).toEqual([
    "hide:check:Hide on 1D or Above",
    "anchor:choice:Anchor Period",
    "source:source:Source",
    "offset:number:Offset",
    "period:number:Length",
    "# Bands",
    "mode:choice:Mode",
    "on1:check:- | mult1:number:Multiplier #1",
    "on2:check:- | mult2:number:Multiplier #2",
    "calc:timeframe:Timeframe",
    "calc_closes:check:Wait for timeframe closes",
  ]);
  const [hide, anchor] = rows as { fields: { tip?: string; options?: { id: string; name: string }[] }[] }[];
  expect(hide!.fields[0]!.tip).toBe("Why");
  expect(anchor!.fields[0]!.options).toEqual([{ id: "session", name: "Session" }, { id: "week", name: "Week" }]);
});

test("a schema without x-order draws only Timeframe", () => {
  expect(rowsOf({ properties: { period: { type: "integer" } } }).map((entry) => ("fields" in entry ? entry.fields[0]!.key : ""))).toEqual(["calc"]);
  expect(rowsOf(null).map((entry) => ("fields" in entry ? entry.fields[0]!.key : ""))).toEqual(["calc"]);
});

test("calc reads Timeframe in the legend's tooltip", () => {
  expect(wordsOf("calc")).toBe("Timeframe");
});

const GATED = {
  definition: "g@1",
  defaults: {},
  schema: {
    "x-order": ["offset", "on1", "mult1", "on2", "mult2", "mode", "calc", "calc_closes"],
    properties: {
      offset: { type: "integer", default: 0 },
      on1: { type: "boolean", default: true, "x-inline": "b1" },
      mult1: { type: "number", default: 1, title: "Multiplier #1", "x-inline": "b1", "x-active": "on1", "x-step": 0.01 },
      on2: { type: "boolean", default: false, "x-inline": "b2" },
      mult2: { type: "number", default: 2, title: "Multiplier #2", "x-inline": "b2", "x-active": "on2" },
      mode: { type: "string", enum: ["stdev", "percentage"], "x-titles": ["Standard Deviation", "Percentage"], "x-tooltip": "Units" },
      calc: { type: "string", "x-tooltip": "Learn" },
      calc_closes: { type: "boolean", default: true },
    },
  },
} as unknown as CatalogRow;
const draw = (params: Record<string, unknown>) => renderToStaticMarkup(createElement(InputRows, { row: GATED, params, onParams: () => {}, onCommit: () => {}, indicators: [], id: "g", timeframe: "5m" }));

test("params {} shows the schema's defaults: offset 0, band #1 checked and live, Wait for closes checked, and Ok stays enabled", () => {
  const html = draw({});
  expect(html).toMatch(/aria-label="Offset"[^>]*value="0"/);
  expect(html).toMatch(/aria-label="Multiplier #1"(?![^>]*disabled)[^>]*value="1"/);
  expect(html).toMatch(/class="sh-box" checked=""[^>]*\/><span>Multiplier #1/);
  expect(html).toMatch(/class="sh-box" checked=""[^>]*\/><span>Wait for timeframe closes/);
  expect(readyOf(GATED, {})).toBe(true);
});

test("a number steps by its x-step, else any", () => {
  const html = draw({});
  expect(html).toMatch(/aria-label="Multiplier #1"[^>]*step="0.01"/);
  expect(html).toMatch(/aria-label="Multiplier #2"[^>]*step="any"/);
});

test("x-active gates a field on the shown value of its key: off greys and disables it, on leaves it live", () => {
  expect(draw({ on1: false })).toMatch(/aria-label="Multiplier #1"[^>]*disabled/);
  expect(draw({ on2: true })).toMatch(/aria-label="Multiplier #2"(?![^>]*disabled)/);
  expect(draw({})).toMatch(/aria-label="Multiplier #2"[^>]*disabled/);
});

test("an object x-active gates a field on its select's shown value being one of the words", () => {
  const row = {
    definition: "s@1",
    defaults: {},
    schema: {
      "x-order": ["ma_type", "ma_length", "bb_mult"],
      properties: {
        ma_type: { type: "string", enum: ["none", "sma", "sma_bb"], "x-titles": ["None", "SMA", "SMA + Bollinger Bands"], default: "sma", title: "Type" },
        ma_length: { type: "integer", default: 14, title: "Length", "x-active": { ma_type: ["sma", "sma_bb"] } },
        bb_mult: { type: "number", default: 2, title: "BB StdDev", "x-active": { ma_type: ["sma_bb"] } },
      },
    },
  } as unknown as CatalogRow;
  const html = (params: Record<string, unknown>) => renderToStaticMarkup(createElement(InputRows, { row, params, onParams: () => {}, onCommit: () => {}, indicators: [], id: "s", timeframe: "5m" }));
  expect(html({})).toMatch(/aria-label="Length"(?![^>]*disabled)/);
  expect(html({})).toMatch(/aria-label="BB StdDev"[^>]*disabled/);
  expect(html({ ma_type: "sma_bb" })).toMatch(/aria-label="BB StdDev"(?![^>]*disabled)/);
  expect(html({ ma_type: "none" })).toMatch(/aria-label="Length"[^>]*disabled/);
});

test("Wait for timeframe closes is never disabled; Timeframe's tip is the ? disc after its control, an input's the ⓘ", () => {
  const html = draw({});
  expect(html).not.toContain("data-disabled");
  expect(html).toMatch(/aria-label="Timeframe".*class="sh-help"/);
  expect(html).toMatch(/aria-label="mode".*class="sh-info"/i);
});

test("readyOf checks the numbers drawn, by their shown value", () => {
  expect(readyOf(GATED, { mult1: "" })).toBe(false);
  expect(readyOf(GATED, { not_drawn: "x" })).toBe(true);
});

test("Source options are the served enum, titled by x-titles in that order", () => {
  const source = { format: "source", oneOf: [{ enum: ["close", "open"] }], "x-titles": ["Close", "Open"] };
  const titled = { schema: { properties: { source } } } as unknown as CatalogRow;
  expect(sourcesOf(titled, [], "g", {})[0]!.options).toEqual([{ id: "close", name: "Close" }, { id: "open", name: "Open" }]);
});

// What a custom script's inputs serve: the dialect on `custom_schema`'s properties, the string kinds by `format`.
const CUSTOM = {
  definition: "c@1",
  defaults: {},
  schema: {
    "x-order": ["show", "label", "hue", "hours", "frame", "ticker", "offset", "calc", "calc_closes"],
    properties: {
      show: { type: "boolean", default: true, title: "Show", "x-group": "Look", "x-tooltip": "Draws it." },
      label: { type: "string", default: "ab", title: "Label", "x-group": "Look", "x-inline": "row", "x-active": "show" },
      hue: { type: "string", format: "color", default: "#2962ff", "x-group": "Look", "x-inline": "row" },
      hours: { type: "string", format: "session", default: "0930-1600", title: "Session" },
      frame: { type: "string", format: "interval", default: "1h", title: "Timeframe in" },
      ticker: { type: "string", format: "symbol", default: "SPY", title: "Symbol" },
    },
  },
} as unknown as CatalogRow;
const drawCustom = (params: Record<string, unknown>) => renderToStaticMarkup(createElement(InputRows, { row: CUSTOM, params, onParams: () => {}, onCommit: () => {}, indicators: [], id: "c", timeframe: "5m" }));

test("a custom's string kinds draw by format: text, a colour swatch, two time fields, the interval menu, a symbol field", () => {
  const kinds = rowsOf(CUSTOM.schema as Schema).flatMap((entry) => ("fields" in entry ? entry.fields.map((one) => `${one.key}:${one.kind}`) : []));
  expect(kinds).toEqual(["show:check", "label:text", "hue:color", "hours:session", "frame:interval", "ticker:text", "offset:number", "calc:timeframe", "calc_closes:check"]);
  const html = drawCustom({});
  expect(html).toMatch(/aria-label="Label"[^>]*value="ab"/);
  expect(html).toMatch(/aria-label="Hue"[^>]*class="sh-swatch"><i class="sh-chip" style="background:#2962ff"/);
  expect(html).toMatch(/type="time"[^>]*aria-label="Session from"[^>]*value="09:30"/);
  expect(html).toMatch(/type="time"[^>]*aria-label="Session to"[^>]*value="16:00"/);
  expect(html).toMatch(/aria-label="Timeframe in"[^>]*><span class="select-v">1 hour</);
  expect(html).toMatch(/aria-label="Symbol"[^>]*value="SPY"/);
});

test("a custom's group, inline row, tooltip and x-active draw as a built-in's", () => {
  expect(rowsOf(CUSTOM.schema as Schema).map((entry) => ("group" in entry ? `# ${entry.group}` : entry.fields.map((one) => one.key).join("+")))).toEqual(["# Look", "show", "label+hue", "hours", "frame", "ticker", "offset", "calc", "calc_closes"]);
  expect(drawCustom({})).toMatch(/aria-label="Label"(?![^>]*disabled)/);
  expect(drawCustom({ show: false })).toMatch(/aria-label="Label"[^>]*disabled/);
  expect(drawCustom({})).toContain("Draws it.");
});

test("an interval the menu lacks is still shown, and an empty symbol is not ready", () => {
  expect(drawCustom({ frame: "7m" })).toContain("7 minutes");
  expect(readyOf(CUSTOM, {})).toBe(true);
  expect(readyOf(CUSTOM, { ticker: "" })).toBe(false);
});

// A script's `input.time` (UNIX ms) and `input.price` as `custom_schema` serves them.
const PICKED = {
  definition: "p@1",
  defaults: {},
  schema: {
    "x-order": ["start", "level", "offset", "calc", "calc_closes"],
    properties: {
      start: { type: "integer", format: "timestamp", title: "Anchor", "x-confirm": true },
      level: { type: "number", format: "price", default: 101.25, title: "Level" },
    },
  },
} as unknown as CatalogRow;
const drawPicked = (params: Record<string, unknown>, zone?: string) =>
  renderToStaticMarkup(createElement(InputRows, { row: PICKED, params, onParams: () => {}, onCommit: () => {}, indicators: [], id: "p", timeframe: "5m", zone, tick: 0.25 }));

test("a time input draws a date and a time in the display timezone, a price a number stepping by the tick", () => {
  const kinds = rowsOf(PICKED.schema as Schema).flatMap((entry) => ("fields" in entry ? entry.fields.map((one) => `${one.key}:${one.kind}`) : []));
  expect(kinds.slice(0, 2)).toEqual(["start:time", "level:price"]);
  // 2024-01-19 14:35 UTC is 09:35 in New York, 23:35 in Tokyo.
  const ms = Date.UTC(2024, 0, 19, 14, 35);
  const html = drawPicked({ start: ms });
  expect(html).toMatch(/type="date"[^>]*aria-label="Anchor date"[^>]*value="2024-01-19"/);
  expect(html).toMatch(/type="time"[^>]*aria-label="Anchor time"[^>]*value="09:35"/);
  expect(drawPicked({ start: ms }, "Asia/Tokyo")).toMatch(/aria-label="Anchor time"[^>]*value="23:35"/);
  expect(html).toMatch(/type="number"[^>]*aria-label="Level"[^>]*step="0.25"[^>]*value="101.25"/);
  expect(wallOf("America/New_York", ms)).toEqual(["2024-01-19", "09:35"]);
  expect(msOf("America/New_York", "2024-01-19", "09:35")).toBe(ms);
  expect(msOf("America/New_York", "2024-01-19", "")).toBeNull();
});

test("an unset time shows empty fields and is not ready; set, it is", () => {
  expect(drawPicked({})).toMatch(/aria-label="Anchor date"[^>]*value=""/);
  expect(readyOf(PICKED, {})).toBe(false);
  expect(readyOf(PICKED, { start: Date.UTC(2024, 0, 19) })).toBe(true);
});
