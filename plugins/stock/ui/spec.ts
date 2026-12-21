// A `taji.view` pane's props (`engine/crates/taji/src/stock_panes.rs` `ViewProps`): a tree of parts over kernel reads, and
// the params its controls set. The kernel holds them to the schema, so nothing here checks them again.
import type { Format, Tone } from "@taji/plugin/kit";
import type { ProfileProps } from "./Profile";
import type { TableProps } from "./Table";

type Words = Record<string, string>;
export type ViewSource = { product: string; words?: Words };
export type ViewBinding = { product?: string | null; words?: Words; column: string };
export type ViewColumn = { column: string; label?: string | null; format?: Format | null };
export type ParamValue = number | string | boolean;
export type ViewParam =
  | { type: "number"; default: number; min?: number | null; max?: number | null; step?: number | null }
  | { type: "select"; default: string; options: { value: string; label?: string | null }[] }
  | { type: "toggle"; default: boolean };
/** An item, a select param as `$<name>`, or a column of the repeat's row. */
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
  | { type: "slider" | "number_input" | "segmented" | "switch"; param: string; label?: string | null }
  | ({ type: "stat"; label: string; value: ViewBinding; format?: Format | null; delta?: ViewBinding | null; delta_format?: Format | null } & Acts)
  | ({ type: "tick"; value: ViewBinding; format?: Format | null } & Acts)
  | { type: "table"; source: ViewSource; columns?: ViewColumn[]; sort?: TableProps["sort"] }
  | { type: "payoff" | "smile" | "surface"; source: ViewSource }
  | { type: "paths"; source: ViewSource; columns: ViewColumn[] }
  | { type: "histogram"; source: ViewSource; column: string }
  | { type: "profile"; source: ViewSource; columns: string[]; marks?: ProfileProps["marks"] | null; line?: ProfileProps["line"] | null }
  | { type: "levels"; price: ViewBinding; levels: { label: string; tone: Tone; value: ViewBinding }[] }
  | { type: "repeat"; source: ViewSource; template: ViewNode };
export type ViewProps = { title?: string | null; params?: Record<string, ViewParam>; root: ViewNode };

/** `raw` as the props' object, or null where the pane holds none. */
export const viewOf = (raw: unknown): ViewProps | null => (raw !== null && typeof raw === "object" && "root" in raw ? (raw as ViewProps) : null);

/** `$<name>` in a word: a param where one is declared, else the word's own (`index:$SPX`). */
export const REFERENCE = /\$([a-z_][a-z0-9_]*)/g;

/** `word` with each param at its value. */
export const filled = (word: string, params: Record<string, ViewParam>): string => word.replace(REFERENCE, (whole, name: string) => (Object.hasOwn(params, name) ? String(params[name]!.default) : whole));

/** A number param's step: its own, else whole numbers, or hundredths of a range too short for them. */
export const stepOf = ({ min, max, step }: { min?: number | null; max?: number | null; step?: number | null }): number => step ?? (min != null && max != null && max - min <= 5 ? (max - min) / 100 : 1);
