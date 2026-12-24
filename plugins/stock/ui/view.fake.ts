// The kernel's reference views (`stock_panes.rs` tests: `gamma`, `earnings`, `valuation`, `condor`, `like_this`), as its props.
import type { ViewBinding, ViewNode, ViewProps } from "./spec";

const SPX = { symbols: "index:$SPX" };
const gex = (column: string): ViewBinding => ({ product: "taji-gex.levels", words: SPX, column });

/** UC1: a gamma desk's levels and live figures. */
export const GAMMA: ViewProps = {
  title: "SPX gamma",
  root: {
    type: "card",
    title: "Gamma",
    children: [
      { type: "stat", label: "Net GEX", value: gex("net"), format: "dollars", action: { type: "set_symbol", symbol: "index:$SPX" } },
      { type: "tick", value: { product: "quotes", words: SPX, column: "last" }, format: "price" },
      {
        type: "levels",
        price: { product: "quotes", words: SPX, column: "last" },
        levels: [
          { label: "Call wall", tone: "up", value: gex("call_wall") },
          { label: "Put wall", tone: "down", value: gex("put_wall") },
        ],
      },
      { type: "profile", source: { product: "taji-gex.strikes", words: SPX }, columns: ["puts", "calls"] },
    ],
  },
};

/** The words an implied move is read with: `after` the report's date. */
export const REPORT = { from: "2026-09-30", after: "2026-11-18" };
const side = (symbols: string): ViewNode => ({
  type: "card",
  title: symbols,
  children: [
    { type: "stat", label: "Implied move", format: "fraction", value: { product: "statistics", words: { symbols, ...REPORT }, column: "price" } },
    { type: "histogram", source: { product: "taji.sessions", words: { symbols } }, column: "gap_pct" },
    { type: "smile", source: { product: "options/surface", words: { symbols } } },
  ],
});
/** UC5: two names' earnings side by side. */
export const EARNINGS: ViewProps = { root: { type: "grid", columns: 2, children: [side("equity:NVDA"), side("equity:AMD")] } };

const rate = (value: number) => ({ type: "number", default: value, min: 0, max: 40, step: 0.5 }) as const;
const DCF = { symbols: "equity:RKLB", growth: "$growth", margin: "$margin", discount: "$discount" };
/** UC6: sliders over a written valuation's words. */
export const VALUATION: ViewProps = {
  params: { growth: rate(12), margin: rate(20), discount: rate(9.5) },
  root: {
    type: "section",
    title: "What it is worth",
    children: [
      { type: "slider", param: "growth", label: "Growth %" },
      { type: "slider", param: "margin" },
      { type: "number_input", param: "discount" },
      { type: "stat", label: "Fair value", value: { product: "mine.dcf", words: DCF, column: "fair" }, delta: { product: "mine.dcf", words: DCF, column: "upside" }, delta_format: "percent" },
      { type: "paths", source: { product: "mine.dcf", words: DCF }, columns: [{ column: "fair", label: "Fair" }] },
    ],
  },
};

/** UC9: a condor's payoff under a time and an IV shift. */
export const CONDOR: ViewProps = {
  params: {
    days: { type: "number", default: 7, min: 0, max: 30, step: 1 },
    iv: { type: "number", default: -8, min: -40, max: 40 },
    root: { type: "select", default: "equity:SPY", options: [{ value: "equity:SPY", label: "SPY" }, { value: "equity:QQQ" }] },
    wide: { type: "toggle", default: false },
  },
  root: {
    type: "stack",
    dir: "row",
    children: [
      { type: "slider", param: "days" },
      { type: "slider", param: "iv" },
      { type: "segmented", param: "root" },
      { type: "switch", param: "wide" },
      { type: "payoff", source: { product: "options/payoff", words: { symbols: "spread:buy:1:SPY261218P00560000,sell:1:SPY261218P00570000", what_if: "$days:$iv" } } },
      { type: "surface", source: { product: "options/surface", words: { symbols: "$root" } } },
      { type: "card", title: "Reset", children: [], action: { type: "set_param", param: "iv", value: 0 } },
    ],
  },
};

/** UC11: a screenshot's regions, a row a card. */
export const LIKE_THIS: ViewProps = {
  params: { qty: { type: "number", default: 100, min: 1 } },
  root: {
    type: "stack",
    children: [
      { type: "table", source: { product: "taji.sessions", words: { symbols: "equity:SPY" } }, columns: [{ column: "gap_pct", format: "percent" }], sort: { column: "gap_pct", dir: "desc" } },
      {
        type: "repeat",
        source: { product: "movers" },
        template: {
          type: "card",
          children: [
            { type: "stat", label: "Last", value: { column: "last" }, action: { type: "set_symbol", symbol: { column: "symbol" } } },
            { type: "tick", value: { column: "last" }, action: { type: "stage_draft", symbol: { column: "symbol" }, side: "buy", qty: "$qty" } },
          ],
          action: { type: "ask_draft", text: "Why is this moving?" },
        },
      },
      { type: "stat", label: "Flow", value: { product: "acme.flow", column: "net" } },
    ],
  },
};

const ofSym = (product: string, column: string) => ({ product, words: { symbols: "$sym" }, column });
/** The guide's own (`view.md`): a symbol the trader picks, its price in a sentence, its year's candles under its high. */
export const HIGH: ViewProps = {
  title: "Against its high",
  params: { sym: { type: "symbol", default: "equity:NVDA" } },
  root: {
    type: "stack",
    children: [
      { type: "symbol_input", param: "sym", label: "Symbol" },
      { type: "text", text: "$sym last traded at {last}. The day's change is {chg}.", figures: { last: { value: ofSym("quotes", "last"), format: "price" }, chg: { value: ofSym("quotes", "change_pct"), format: "percent" } } },
      { type: "candles", source: { product: "bars", words: { symbols: "$sym", timeframe: "D", limit: "120" } }, levels: [{ label: "52-week high", tone: "accent", value: ofSym("details", "high_52w") }] },
    ],
  },
};

/** One of every part, action and param, where names and words are awkward: a reserved word, a clash, a backtick. */
export const EVERYTHING: ViewProps = {
  title: 'Smile & "Levels" {all}',
  params: {
    class: { type: "number", default: 0.5, min: 0, max: 1 },
    row: { type: "toggle", default: true },
    levels: { type: "select", default: "a", options: [{ value: "a", label: null }] },
    idle: { type: "toggle", default: false },
    one: { type: "select", default: "a", options: [{ value: "a", label: "`A` ${x}" }, { value: "b" }] },
    text_of: { type: "symbol", default: "equity:SPY" },
  },
  root: {
    type: "stack",
    children: [
      { type: "slider", param: "class" },
      { type: "switch", param: "row", label: "Row & <column>" },
      { type: "segmented", param: "levels" },
      { type: "stat", label: "Smile", value: { product: "a.levels", words: { "odd-word": "`$class` \\ ${x} $nope" }, column: "gap-pct" }, action: { type: "stage_draft", symbol: "equity:SPY", side: "sell", price: "12.5" } },
      { type: "tick", value: { product: "b.levels", column: "x" }, action: { type: "set_param", param: "row", value: false } },
      { type: "table", source: { product: "movers" }, columns: [], sort: null },
      { type: "symbol_input", param: "text_of" },
      { type: "text", text: "{$one}: `$class`, $row, $levels, $one, $text_of; $nope {odd name}", figures: { $one: { value: { product: "a.levels", column: "x" } }, "odd name": { value: { product: "t.words", column: "x" }, format: "int" } } },
      { type: "candles", source: { product: "bars", words: { symbols: "$text_of" } }, levels: [{ label: "Last", value: { product: "t.level", column: "x" } }] },
      { type: "profile", source: { product: "p.bars" }, columns: ["puts"], marks: { product: "p.marks", columns: [{ column: "flip", label: "Flip" }], foot: { column: "net", format: "dollars" } }, line: { product: "p.curve", column: "gamma" } },
      { type: "repeat", source: { product: "movers" }, template: { type: "stat", label: "Flow", value: { product: "acme.flow", column: "net" } } },
    ],
  },
};
