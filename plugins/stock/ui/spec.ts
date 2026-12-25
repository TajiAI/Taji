// A `taji.view` pane's props (`engine/crates/taji/src/stock_panes.rs` `ViewProps`): a tree of parts over kernel reads, and
// the params its controls set. The kernel holds them to the schema, so nothing here checks them again.
import { textOf } from "@taji/kit/state/item";
import type { Format, Tone } from "@taji/plugin/kit";
import type { ProfileProps } from "./Profile";
import type { TableProps } from "./Table";

type Words = Record<string, string>;
export type ViewSource = { product: string; words?: Words };
export type ViewBinding = { product?: string | null; words?: Words; column: string };
export type ViewFigure = { value: ViewBinding; format?: Format | null };
export type ViewLevel = { label: string; tone?: Tone | null; value: ViewBinding };
export type ViewColumn = { column: string; label?: string | null; format?: Format | null };
export type ParamValue = number | string | boolean;
export type ViewParam =
  | { type: "number"; default: number; min?: number | null; max?: number | null; step?: number | null }
  | { type: "select"; default: string; options: { value: string; label?: string | null }[] }
  | { type: "toggle"; default: boolean }
  | { type: "symbol"; default: string };
/** An item, a symbol or select param as `$<name>`, or a column of the repeat's row. */
export type ViewSymbol = string | { column: string };
export type ViewAction =
  | { type: "set_param"; param: string; value: ParamValue }
  | { type: "set_symbol"; symbol: ViewSymbol }
  | { type: "ask_draft"; text: string }
  | { type: "stage_draft"; symbol: ViewSymbol; side: "buy" | "sell"; qty?: string | null; price?: string | null };
type Acts = { action?: ViewAction | null };
export type ViewNode =
  | { type: "stack"; dir?: "column" | "row"; children: ViewNode[] }
  | { type: "grid"; columns?: number | null; children: ViewNode[] }
  | ({ type: "card"; title?: string | null; children: ViewNode[] } & Acts)
  | { type: "section"; title: string; children: ViewNode[] }
  | { type: "slider" | "number_input" | "segmented" | "switch" | "symbol_input"; param: string; label?: string | null }
  | { type: "text"; text: string; figures?: Record<string, ViewFigure> }
  | ({ type: "stat"; label: string; value: ViewBinding; format?: Format | null; delta?: ViewBinding | null; delta_format?: Format | null } & Acts)
  | ({ type: "tick"; value: ViewBinding; format?: Format | null } & Acts)
  | { type: "table"; source: ViewSource; columns?: ViewColumn[]; sort?: TableProps["sort"] }
  | { type: "payoff" | "smile" | "surface"; source: ViewSource }
  | { type: "paths"; source: ViewSource; columns: ViewColumn[] }
  | { type: "histogram"; source: ViewSource; column: string }
  | { type: "profile"; source: ViewSource; columns: string[]; marks?: ProfileProps["marks"] | null; line?: ProfileProps["line"] | null }
  | { type: "levels"; price: ViewBinding; levels: { label: string; tone: Tone; value: ViewBinding }[] }
  | { type: "candles"; source: ViewSource; levels?: ViewLevel[] }
  | { type: "repeat"; source: ViewSource; template: ViewNode };
export type ViewProps = { v?: number | null; title?: string | null; params?: Record<string, ViewParam>; root: ViewNode };

/** `raw` as the props' object, or null where the pane holds none. */
export const viewOf = (raw: unknown): ViewProps | null => (raw !== null && typeof raw === "object" && "root" in raw ? (raw as ViewProps) : null);

/** The params `word` names, and where: `$<name>` is the longest declared that nothing or the word's own digits follow
 *  (`C00$strike000`); any other `$` is the word's own (`index:$SPX`). */
export const named = (word: string, params: Record<string, ViewParam>): { name: string; at: number; end: number }[] =>
  [...word.matchAll(/\$([a-z_][a-z0-9_]*)/g)].flatMap(({ 1: said = "", index: at }) => {
    const [name] = Object.keys(params)
      .filter((param) => said.startsWith(param) && /^\d*$/.test(said.slice(param.length)))
      .sort((a, b) => b.length - a.length);
    return name === undefined ? [] : [{ name, at, end: at + 1 + name.length }];
  });

const put = (word: string, found: ReturnType<typeof named>, say: (name: string) => string) => found.reduceRight((out, { name, at, end }) => `${out.slice(0, at)}${say(name)}${out.slice(end)}`, word);

/** `word` with each param at its value. */
export const filled = (word: string, params: Record<string, ViewParam>): string => put(word, named(word, params), (name) => String(params[name]!.default));

/** The params a sentence names: what stands between braces is a figure's name. */
export const namedIn = (text: string, params: Record<string, ViewParam>) => named(text, params).filter(({ at }) => !/\{[^{}]*$/.test(text.slice(0, at)));

/** A param's value as its control shows it. */
function shown(param: ViewParam): string {
  if (param.type === "symbol") return textOf(param.default);
  if (param.type === "toggle") return param.default ? "on" : "off";
  return (param.type === "select" && param.options.find((option) => option.value === param.default)?.label) || String(param.default);
}

/** A sentence with each param as its control shows it, its figures' braces left. */
export const spoken = (text: string, params: Record<string, ViewParam>): string => put(text, namedIn(text, params), (name) => shown(params[name]!));

/** Every node of `root`, each before its children. */
export const nodesOf = (root: ViewNode): ViewNode[] => [root, ...("children" in root ? root.children : root.type === "repeat" ? [root.template] : []).flatMap(nodesOf)];

/** What a `set_param` act's button says: the param by its control's label, `value` as that control would show it. */
export function setWords({ params, root }: ViewProps, name: string, value: ParamValue): string {
  const label = nodesOf(root).map((node) => "param" in node && node.param === name && node.label).find(Boolean);
  return `Set ${label || name} to ${shown({ ...params![name]!, default: value } as ViewParam)}`;
}

/** A number param's step: its own, else whole numbers, or hundredths of a range too short for them. */
export const stepOf = ({ min, max, step }: { min?: number | null; max?: number | null; step?: number | null }): number => step ?? (min != null && max != null && max - min <= 5 ? (max - min) / 100 : 1);
