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
/** `delta` is a served, signed change: `-` or `−` is down, zero neutral, anything else up. */
export type StatProps = { label?: ReactNode; value?: ReactNode; unit?: ReactNode; delta?: number | string | null; source?: ReactNode; asOf?: ReactNode; className?: string };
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
type Smile = { expiry: string; root: string; dte: number; points: [string, string][] };
type Tenor = { tenor: string; days: number; iv: string | null; from: string[] };
export type SurfaceAnswer = { underlying: string; provider: string | null; feed: string | null; spot: string; smiles: Smile[]; atm: Atm[]; tenors: Tenor[]; volume: VolumeRow[] };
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
