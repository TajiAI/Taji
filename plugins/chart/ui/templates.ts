// The indicator templates, kept in the kernel's settings: a name, the indicators as `add_indicator` takes
// them, and the symbol and interval when Remember Symbol and Remember Interval were ticked. Applying one replaces the
// focused chart's indicators, all or nothing (`applyTemplate`).
import { addIndicator, removeIndicator, setTimeframe } from "./acts";
import { setSymbol, keep, setting } from "@taji/plugin";
import type { Post } from "@taji/plugin/window";
import type { CatalogRow } from "./Catalog";
import { shortOf } from "./looks";

/** A chart's binding as `GET …/indicators` answers it (`wire/mod.rs`). */
export type Bound = { id: string; definition: { id: string; params?: unknown; source: string } };
export type Template = { name: string; indicators: { definition: string; params: unknown }[]; symbol?: string; interval?: string };

const KEPT = "taji.indicators.templates";
const RECENT = "taji.indicators.templates.recent";
/** unmeasured: how many the menu lists; Layouts' menu lists four. */
const RECENTS = 4;

const read = (key: string): unknown => setting<unknown>(key, null);

const isObject = (one: unknown): one is Record<string, unknown> => typeof one === "object" && one !== null;
/** The well-shaped templates of what storage held; anything else is dropped. */
export const templatesOf = (held: unknown): Template[] =>
  (Array.isArray(held) ? held : []).filter(
    (one): one is Template =>
      isObject(one) &&
      typeof one.name === "string" &&
      Array.isArray(one.indicators) &&
      one.indicators.every((part) => isObject(part) && typeof part.definition === "string") &&
      (one.symbol === undefined || typeof one.symbol === "string") &&
      (one.interval === undefined || typeof one.interval === "string"),
  );
/** The strings of what storage held. */
export const namesOf = (held: unknown): string[] => (Array.isArray(held) ? held.filter((one): one is string => typeof one === "string") : []);

export const readTemplates = (): Template[] => templatesOf(read(KEPT));
export const writeTemplates = (all: Template[]) => keep(KEPT, all);
export const readRecent = (): string[] => namesOf(read(RECENT));
/** `name` first among the recently used. */
export const markRecent = (name: string) => keep(RECENT, [name, ...readRecent().filter((one) => one !== name)].slice(0, RECENTS));
export const dropRecent = (name: string) => keep(RECENT, readRecent().filter((one) => one !== name));

/** What Save keeps: the chart's indicators as bound, and its symbol and interval if remembered. */
export function templateOf(name: string, bindings: Bound[], view: { symbol: string | null; timeframe: string | null }, remember: { symbol: boolean; interval: boolean }): Template {
  return {
    name,
    indicators: bindings.map(({ definition: { id, params } }) => ({ definition: id, params: params ?? {} })),
    ...(remember.symbol && view.symbol ? { symbol: view.symbol } : {}),
    ...(remember.interval && view.timeframe ? { interval: view.timeframe } : {}),
  };
}

/** `template` in `all`, replacing one of its name in place. */
export const kept = <T extends { name: string }>(all: T[], template: T) =>
  all.some((one) => one.name === template.name) ? all.map((one) => (one.name === template.name ? template : one)) : [...all, template];

export type Answer = { status: number; body: unknown };

/**
 * Apply `template` to `chart`, all or nothing. Its indicators are added first, then the remembered symbol and interval
 * set, and only then the chart's own `bound` ones removed; the first refusal puts back what was done (the added
 * indicators removed, the symbol and interval set back) and is returned. Null once applied. A bound indicator already
 * gone (404) is not a refusal.
 */
export async function applyTemplate(
  chart: string,
  bound: { id: string }[],
  template: Template,
  was: { symbol: string | null; timeframe: string | null },
  wire: { post: (post: Post) => Promise<Answer>; ids: () => Promise<string[]> },
): Promise<Answer | null> {
  const steps: { post: Post; undo?: Post }[] = [
    ...template.indicators.map(({ definition, params }) => ({ post: addIndicator(chart, definition, params) })),
    ...(template.symbol ? [{ post: setSymbol(chart, template.symbol), undo: was.symbol ? setSymbol(chart, was.symbol) : undefined }] : []),
    ...(template.interval ? [{ post: setTimeframe(chart, template.interval), undo: was.timeframe ? setTimeframe(chart, was.timeframe) : undefined }] : []),
  ];
  const held = new Set(bound.map(({ id }) => id));
  const back: Post[] = [];
  for (const { post, undo } of steps) {
    const answer = await wire.post(post);
    if (answer.status !== 200) {
      for (const one of back.reverse()) await wire.post(one);
      for (const id of await wire.ids()) if (!held.has(id)) await wire.post(removeIndicator(chart, id));
      return answer;
    }
    if (undo) back.push(undo);
  }
  for (const { id } of bound) {
    const answer = await wire.post(removeIndicator(chart, id));
    if (answer.status !== 200 && answer.status !== 404) return answer;
  }
  return null;
}

/** A row's indicator list: each by its legend name (`Vol, Aroon`), an indicator gone from the catalog by its definition. */
export const wordsOf = (template: Template, catalog: CatalogRow[]) =>
  template.indicators.map(({ definition }) => shortOf(catalog, definition)).join(", ");

/** The interval as its tooltip shows it: minutes bare, an hour in minutes, the rest as kept (`D`, `W`). */
export function rawInterval(timeframe: string): string {
  const [, n, unit] = /^(\d+)([mh])$/.exec(timeframe) ?? [];
  return n ? String(Number(n) * (unit === "h" ? 60 : 1)) : timeframe;
}

/**
 * The built-in templates, its Technicals and Financials tabs: `words` its row's list as captured, `parts` each
 * indicator by the word and the definition Taji has it under (null: Taji has none) at the catalog's
 * defaults; `parts` null where the contents (lengths, offsets, a cut-off name) are unmeasured.
 */
type Part = [word: string, definition: string | null];
export type BuiltIn = { name: string; tab: "technicals" | "financials"; words: string; parts: Part[] | null };

const VOLUME: Part = ["Volume", "volume@1"];
const metric = (word: string): Part => [word, null];

export const BUILT_INS: BuiltIn[] = [
  { name: "Bill Williams' 3 Lines", tab: "technicals", words: "Volume, Moving Average x 3", parts: null },
  { name: "Displaced EMA", tab: "technicals", words: "Volume, Moving Average Exponential", parts: null },
  { name: "MA Exp Ribbon", tab: "technicals", words: "Volume, Moving Average Exponential x 8", parts: null },
  {
    name: "Oscillators",
    tab: "technicals",
    words: "Volume, Stochastic RSI, Relative Strength Index, Commodity Channel Index",
    parts: [VOLUME, ["Stochastic RSI", "stoch_rsi@1"], ["Relative Strength Index", "rsi@1"], ["Commodity Channel Index", "cci@1"]],
  },
  { name: "Swing Trading", tab: "technicals", words: "Zig Zag, Pivots, Pivots HL, Vol", parts: [metric("Zig Zag"), metric("Pivots"), metric("Pivots HL"), VOLUME] },
  { name: "Volume Based", tab: "technicals", words: "Volume, Commodity Channel Index, On Balance Volume, Rate Of Change, Chaikin M…", parts: null },
  ...(
    [
      ["Buyback and dividend yield", "Dividend yield % · FQ, Buyback yield %, US10Y · TVC"],
      ["Debt and solvency", "Total debt · FQ, Debt to assets ratio · FQ, Debt to equity ratio · FQ, Debt to EBITDA ratio"],
      ["Dividends", "Dividend payout ratio % · FQ, Dividends per share - common stock primary issue"],
      ["Efficiency", "Free cash flow per employee · FY, EBITDA per employee · FY, Revenue per employee"],
      ["Enterprise value", "Enterprise value to EBITDA ratio · FQ, Enterprise value to revenue ratio · FQ, Enterprise value"],
      ["Financial leverage", "Altman Z-score · FQ, EBITDA · TTM, Interest expense on debt · TTM, Cash and short term investments"],
      ["Free cash flow", "Free cash flow margin % · FQ, Free cash flow · TTM, P/FCF ratio"],
      ["Liquidity ratios", "Cash and short term investments · FQ, Cash to debt ratio · FQ, Current ratio · FQ, Quick ratio"],
      ["Margins", "Free cash flow margin % · FQ, Net margin % · TTM, EBITDA margin % · TTM, Gross margin %"],
      ["Market risk", ""],
      ["Returns ratios", ""],
      ["Revenue and EPS growth", ""],
      ["Share buybacks", ""],
      ["Valuation", ""],
    ] as const
  ).map(([name, words]): BuiltIn => ({ name, tab: "financials", words, parts: [metric(words.split(",")[0] || name.toLowerCase())] })),
];

/** A built-in as Taji can apply it, each part on its catalog row; else why not: its contents unmeasured, or the first indicator Taji's catalog lacks. */
export function availability(built: BuiltIn, catalog: CatalogRow[]): { template: Template } | { why: string } {
  if (!built.parts) return { why: UNMEASURED };
  const indicators: Template["indicators"] = [];
  for (const [word, definition] of built.parts) {
    const row = definition === null ? undefined : catalog.find((one) => one.definition === definition);
    if (!row) return { why: `Needs ${word}, which Taji doesn't have` };
    indicators.push({ definition: row.definition, params: row.defaults });
  }
  return { template: { name: built.name, indicators } };
}

export const UNMEASURED = "Its contents are unmeasured: Taji doesn't know this template's settings yet";
