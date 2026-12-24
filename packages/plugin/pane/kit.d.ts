// What a written pane may import from "@taji/plugin/kit": each part's props are the subset a pane passes.
// Imports react's types alone; held to the real exports by held.ts.
import type { ForwardRefExoticComponent, HTMLAttributes, ReactElement, ReactNode, Ref, RefAttributes } from "react";

export type Option<V> = { value: V; label: ReactNode; disabled?: boolean; tip?: string; eid?: string };
export function Dropdown<V>(p: {
  value: V; options: Option<V>[]; onValueChange(value: V): void; eid?: string; listEid?: string; label?: string; tip?: string; disabled?: boolean;
  className?: string; caption?: string; face?: ReactNode; tipSide?: "top" | "bottom" | "left" | "right"; onOpenChange?(open: boolean): void; children?: ReactNode;
}): ReactElement;
export function Float(p: HTMLAttributes<HTMLDivElement> & { ref?: Ref<HTMLDivElement>; corner?: "--r-glass" | "--r-glass-dialog"; drag?: boolean }): ReactElement;
export type SaidValue = { text: string; n: number };
export function useSaid(initial?: string | null): readonly [SaidValue | null, (text: string | null) => void];
export function Said(p: { said?: SaidValue | null; role?: "status" | "alert"; as?: "span" | "p" | "div"; className?: string; children?: ReactNode }): ReactElement;
export function Switch(p: { on: boolean; label: string; caption?: boolean; eid: string; disabled?: string; onValueChange(next: boolean): void }): ReactElement;
export type SegmentedOption = { value: string; label: ReactNode; disabled?: boolean };
export function Segmented(p: { options: readonly SegmentedOption[]; value: string | null; onValueChange(value: string): void; "aria-label": string; className?: string; eid?: string }): ReactElement;
export type TabItem = { value: string; name: ReactNode; eid: string };
/** Inside a `Tabs.Root` whose value is `value`. */
export function TabBar(p: { tabs: readonly TabItem[]; value: string; label: string; eid: string }): ReactElement;
/** Around a streaming figure's words: its moves flash up or down ink. */
export function Tick(p: { value: number | null; children: ReactNode }): ReactElement;

// The view parts: each stands with no props.
export type StackProps = HTMLAttributes<HTMLDivElement> & { row?: boolean; gap?: "s" | "m" | "l" };
export function Stack(p: StackProps): ReactElement;
/** As many equal columns as fit at `min` px (160), at most `columns`. */
export type GridProps = HTMLAttributes<HTMLDivElement> & { min?: number; columns?: number; gap?: "s" | "m" | "l" };
export function Grid(p: GridProps): ReactElement;
export type CardProps = Omit<HTMLAttributes<HTMLElement>, "title"> & { title?: ReactNode; aside?: ReactNode };
export function Card(p: CardProps): ReactElement;
export type SectionProps = Omit<HTMLAttributes<HTMLElement>, "title"> & { title?: ReactNode; aside?: ReactNode };
export function Section(p: SectionProps): ReactElement;
/** `delta` is a served, signed change: `-` or `−` is down, zero neutral, anything else up. `extended`, where `value` is a session's close, is the session trading now. */
export type StatProps = { label?: ReactNode; value?: ReactNode; unit?: ReactNode; delta?: number | string | null; extended?: { session: string; price: ReactNode; move: string | null } | null; source?: ReactNode; asOf?: ReactNode; className?: string };
export function Stat(p: StatProps): ReactElement;
/** `onCommit` hears the value let go at (pointer or key up, Enter), never one passed on the way. */
export type SliderProps = {
  label?: ReactNode; value?: number; min?: number; max?: number; step?: number; unit?: string; format?(value: number): string;
  disabled?: boolean; eid?: string; className?: string; onCommit?(value: number): void;
};
export function Slider(p: SliderProps): ReactElement;
/** `onCommit` on Enter, on leaving or as an arrow key is let go; a number outside `min`, `max` or `step` is refused in place. */
export type NumberInputProps = {
  label?: ReactNode; value?: number | null; min?: number; max?: number; step?: number; unit?: ReactNode;
  disabled?: boolean; eid?: string; className?: string; onCommit?(value: number): void;
};
export function NumberInput(p: NumberInputProps): ReactElement;
/** Around the row a takeaway fact names as `{pane, row}`. */
export type TakeawayRowProps = { row: string; className?: string; children?: ReactNode };
export function TakeawayRow(p: TakeawayRowProps): ReactElement;

// The trading parts: each reads the product its `of` or `value` names, says so while it waits or where nothing serves it, and
// draws what is served. A bad request there is the read's own refusal.
type Row = Record<string, unknown>;
export type Format = "price" | "percent" | "fraction" | "ratio" | "int" | "date" | "time" | "dollars" | "text";
export type Source = { product: string; words?: Record<string, string> };
/** A column of a product's latest row or, inside `Each`, of its `row`. */
export type Binding = { product?: string; words?: Record<string, string>; row?: Row; column: string };
export type Column = { column: string; label?: string; format?: Format };
export type Tone = "up" | "down" | "accent" | "blue" | "muted";
/** A `Stat` with its source and time, which in a `Card` its foot says for every part in it; `quotes` streams. */
export function Figure(p: { label: string; value: Binding; format?: Format; delta?: Binding; deltaFormat?: Format }): ReactElement;
/** A figure whose moves flash. */
export function Live(p: { value: Binding; format?: Format }): ReactElement;
/** A paragraph, `{last}` in it printed as `figures.last`; one with no value reads `[no last]`, the reason its tip. */
export function Words(p: { text: string; figures?: Record<string, { value: Binding; format?: Format }> }): ReactElement;
/** `children` once a row, 24 at most. */
export function Each(p: { of: Source; children: (row: Row) => ReactNode }): ReactElement;
/** Rows as a sortable table, every column where `columns` is empty; a row's click shows its symbol. `sort` is the first sort, the sort itself beside an `onSort`. */
export function Listing(p: { of: Source; columns: Column[]; sort?: Sort | null; onSort?(to: Sort | null): void; onShow?(symbol: string): unknown }): ReactElement;
/** Columns of a product's rows as lines, a path fan's percentiles say, in the order served. */
export function Lines(p: { of: Source; columns: Column[] }): ReactElement;
/** One symbol's `bars` as candles, the newest 260, each level a line named with its price over them. */
export function Candles(p: { of: Source; levels?: { label: string; tone?: Tone; value: Binding }[] }): ReactElement;
export function Histogram(p: { of: Source; column: string }): ReactElement;
/** The latest row's list columns as bars at its `price` list, the first left and the second right. */
export function Profile(p: {
  of: Source; columns: string[]; title?: string; line?: Source & { column: string };
  marks?: Source & { columns: ProfileColumn[]; foot?: ProfileColumn; aside?: ProfileColumn };
}): ReactElement;
type ProfileColumn = { column: string; label?: string; format?: "price" | "dollars" | "text" };
/** Named prices high to low, each with its distance from `price`. */
export function Levels(p: { price: Binding; levels: { label: string; tone?: Tone; value: Binding }[] }): ReactElement;
/** `Levels` off figures already read, `item` whose prices they are; a `badge` stands in the price's place. */
export function LevelTable(p: { last: number | null; item?: string; rows: { label: string; tone?: Tone; price: number | null; badge?: { tested: boolean; text: string; short?: string | null; study: string | null; at_utc: number | null } | null }[] }): ReactElement;
/** `options/payoff`: at expiry, now and under each what-if. */
export function Payoff(p: { of: Source }): ReactElement;
/** `options/surface`: implied volatility by strike; `tenors` adds more expiries and at the money by days. */
export function Smile(p: { of: Source; tenors?: boolean }): ReactElement;
/** A button showing `value` (`equity:NVDA`) as its ticker, which opens Taji's symbol search; `onValueChange` hears another item picked. */
export function SymbolInput(p: { label: string; value: string; onValueChange(item: string): void; eid?: string }): ReactElement;
export function Choice(p: { label: string; options: { value: string; label: string }[]; value: string; onChange(value: string): void }): ReactElement;
export function Do(p: { eid: string; note?: string; onClick(): void; children: ReactNode }): ReactElement;
/** Shows `symbol` on the pane's linked chart, or by `onShow`. */
export function Show(p: { symbol: string; onShow?(symbol: string): unknown }): ReactElement;
/** Drafts `text` to the agent, `row` with it; the person sends it. */
export function AskAgent(p: { text: string; row?: Row }): ReactElement;
/** Fills the ticket, at the last price without a `price`; needs `[ui] trades` and places nothing. */
export function DraftOrder(p: { symbol: string; side: "buy" | "sell"; qty?: string; price?: string }): ReactElement;
/** A served value's words, null where nothing was served; `percent` prints 5 as +5.00% and `fraction` 0.05 as +5.00%, a `price` at the decimals of its `item` (`future:6EZ26`), else a stock's. With no format it takes its column's entry of the answer's `fields`: its unit, else separators. */
export function printed(value: unknown, format: Format | null | undefined, zone: string, of?: { item?: string; unit?: string; decimal?: boolean }): string | null;
/** Round values, about `count` of them, across `[lo, hi]`. */
export function axisTicks(lo: number, hi: number, count: number): number[];

export function useScoped<T>(scope: unknown, initial: T): [T, (next: T | ((was: T) => T)) => void];
export function sortLine(head: string, dir: "ascending" | "descending" | null): string;

/** `n` right-aligns the column; `lead` and `aside` stand before and after the head's words. */
export type Meta = { width?: string; td?: string; n?: boolean; lead?: ReactNode; aside?: ReactNode };
/** A column with an `accessorFn` sorts on what it returns. */
export type Columns<T> = { id: string; header: string; cell(ctx: { row: { original: T } }): ReactNode; accessorFn?(row: T, index: number): number | string | null | undefined; meta?: Meta }[];
export type Sort = { id: string; dir: 1 | -1 };
type RowProps = HTMLAttributes<HTMLTableRowElement> & Record<`data-${string}`, string>;
export function Table<Row>(p: {
  columns: Columns<Row>; rows: Row[]; rowKey(row: Row, index: number): string; empty: ReactNode; dense?: boolean; label?: string; still?: boolean;
  selected?: string | null; onRow?(row: Row): void; picks?(row: Row): boolean; rowProps?(row: Row): RowProps; before?(row: Row): ReactNode; after?(row: Row): ReactNode;
  group?(row: Row): string | undefined; groupHead?(row: Row): ReactNode; sort?: Sort | null; onSort?(to: Sort | null): void;
}): ReactElement;

export function enter(event: { key: string; keyCode?: number; isComposing?: boolean; nativeEvent?: { isComposing: boolean } }): boolean;
export const NOT_YET: string;
export function percent(n: number | null): string;

export type KernelInstrument =
  | { Equity: { symbol: string } }
  | { Index: { symbol: string } }
  | { Future: { root: string; year: number; month: number } }
  | { FutureOption: { contract: string } }
  | { Crypto: { pair: string } }
  | { Forex: { pair: string } }
  | { Option: { root: string; expiry: string; strike: string; right: "Call" | "Put" } };
export function occOption(symbol: string): { instrument: KernelInstrument; label: string; short: string } | null;
export function spell(i: KernelInstrument): string;

export type Atm = { expiry: string; root: string; dte: number; iv: string };
export type VolumeRow = { expiry: string; root: string; strike: string; calls: number | null; puts: number | null };
type SmileRow = { expiry: string; root: string; dte: number; points: [string, string][] };
type Tenor = { tenor: string; days: number; iv: string | null; from: string[] };
export type SurfaceAnswer = { underlying: string; provider: string | null; feed: string | null; spot: string; as_of?: string | null; smiles: SmileRow[]; atm: Atm[]; tenors: Tenor[]; volume: VolumeRow[] };
export function surfacePath(item: string, expiries?: string[], around?: number | null): string;
export function runs(values: (number | null)[]): number[][];

export type SpreadLeg = { instrument: string; side: "Buy" | "Sell"; ratio: number; effect?: string };
export type Net = { Debit: string } | { Credit: string } | "Even";
type Exit = { take: string | null; stop: string; qty: string };
export type DraftNode = {
  symbol: string; rev: string; price: string; limit?: string | null; spot: string; qty: string; side: string; order_type: string;
  trail: { amount: string } | { percent: string } | null; pairs: Exit[]; risk_budget: string | null; notional: string | null; tif: string;
  session: "regular" | "extended" | "24h"; object?: string | null; replaces?: string | null; legs?: SpreadLeg[]; net?: Net | null; exits?: Exit[];
  track?: "bid" | "mid" | "ask" | null;
};

// Base UI, one copy with the kit's parts: a kit part inside a `Dialog` or beside a `Popover` shares its dismiss and focus.
type Part<P> = (p: P & { children?: ReactNode }) => ReactNode;
type Styled = { className?: string };
type Rendered = { render?(props: HTMLAttributes<HTMLDivElement> & { ref?: Ref<HTMLDivElement> }): ReactElement };
type Opens = { open?: boolean; onOpenChange?(open: boolean): void };
type Placed = Styled & { side?: "top" | "bottom" | "left" | "right" | "inline-start" | "inline-end"; align?: "start" | "center" | "end"; sideOffset?: number; collisionPadding?: number };
export const Dialog: { Root: Part<Opens>; Portal: Part<{}>; Popup: Part<Styled & Rendered>; Title: Part<Styled>; Close: Part<Styled> };
export const Tabs: { Root: Part<Styled & { value?: string; onValueChange?(value: string): void }>; List: Part<Styled & { activateOnFocus?: boolean }>; Tab: Part<Styled & { value: string }> };
export const Menu: { Root: Part<{}>; Trigger: Part<Styled>; Portal: Part<{}>; Positioner: Part<Placed>; Popup: Part<Styled & Rendered>; Item: Part<Styled & { onClick?(): void }> };
export const Popover: { Root: Part<Opens>; Trigger: Part<Styled>; Portal: Part<{}>; Positioner: Part<Placed>; Popup: Part<Styled & Rendered> };

type Icon = ForwardRefExoticComponent<{ size?: string | number; strokeWidth?: string | number; className?: string; "aria-hidden"?: boolean | "true" | "false" } & RefAttributes<SVGSVGElement>>;
export const ArrowDown: Icon;
export const ArrowUp: Icon;
export const Calendar: Icon;
export const Camera: Icon;
export const Check: Icon;
export const ChevronLeft: Icon;
export const ChevronRight: Icon;
export const CircleHelp: Icon;
export const Eye: Icon;
export const EyeOff: Icon;
export const Info: Icon;
export const Maximize2: Icon;
export const Minus: Icon;
export const Pencil: Icon;
export const Plus: Icon;
export const RotateCcw: Icon;
export const Settings: Icon;
export const SlidersHorizontal: Icon;
export const Trash2: Icon;
export const X: Icon;
