// What a written pane may import from "@taji/plugin". Imports react's types alone; held to the real exports by held.ts.
import type { ComponentType, ForwardRefExoticComponent, ReactElement, ReactNode, RefAttributes } from "react";

export type PaneProps = { deskId: string | null; chart: string | null; place: string; paneId: number; props?: unknown; active: boolean; maximized: boolean; onMaximize: (() => void) | null; linked: boolean };
export type Pane = { kind: string; label: string; size?: { w?: number; h?: number; min?: { w: number; h: number } }; Body: ComponentType<PaneProps>; Tools?: ComponentType<PaneProps>; link?: true; bare?: true; keep?: true };
export type Plugin = { id: string; panes?: Pane[] };
export function definePlugin(p: Plugin): Plugin;

export type Stage = "paper" | "live";
export function useStage(): Stage | null;

export type RowsBody = { rows: Record<string, unknown>[]; provider: string | null; lapsed: string | null; lost: number; providers?: string[]; summary?: Record<string, Record<string, unknown>>; computed_by?: { plugin: string; version: string }; model?: string; missing?: { symbol: string; reason: string }[]; fields?: Record<string, { unit?: string; doc?: string; decimal?: true; calc?: string }>; follows?: string[] };
export type BarRow = { t: number; o: number; h: number; l: number; c: number; v: number };
export type BarsQuery = { item: string; timeframe: string; from: number; to: number };
export type DayQuote = {
  symbol: string; last: string | null; as_of: number | null; prev_close: string | null; change: string | null; change_pct: string | null;
  session_close: string | null; session: "pre" | "regular" | "post" | "overnight" | "closed" | null; session_change: string | null; session_change_pct: string | null;
  next: { session: string; at: number } | null; delayed?: true; delay?: { provider: string | null; delay_s: number | null }; refused?: string; refused_code?: string; lapsed?: string;
};
type Answer<T> = { data: T | undefined; error: Error | null; pending: boolean; at: number };
export function useProduct<T = unknown>(product: string, query: string | null): Answer<T>;
export function useRows(product: string, query: string | null): Answer<RowsBody>;
export function useBars(q: BarsQuery | null): { data: BarRow[] | undefined; error: Error | null };
export function useQuotes(items: string[]): (DayQuote | undefined)[];
export type Quote = {
  bid: number | null; ask: number | null; bidSize: number | null; askSize: number | null; trade: { price: number; at: number } | null; bookAt?: number;
  provider?: string; delayed?: true; delay?: { provider: string | null; delay_s: number | null }; stale?: true; refused?: string; refused_code?: string; lapsed?: string;
};
export function useQuote(item: string, on: boolean): Quote;
export function useNode<T = unknown, S = T>(path: string | null, select?: (data: T) => S): { data: S | undefined; error: Error | null; pending: boolean };
export function usePin(product: string): (path: string | null) => string | null;
export function usePinnedNode<T>(product: string, path: string | null): { data: T | undefined; error: Error | null; pending: boolean };
export function read(path: string): Promise<unknown>;
export class Refused extends Error { constructor(path: string, status: number, body: unknown); readonly path: string; readonly status: number; readonly body: unknown }

export function keep(key: string, value: unknown | null): void;
export function keepPane(key: string, place: string, value: unknown): void;
export function setting<T>(key: string, fallback: T): T;
export function paneSetting<T>(key: string, place: string, fallback: T): T;
export function usePaneShown(): boolean;
export function usePaneState<T>(key: string, initial: T | (() => T)): [T, (next: T | ((prev: T) => T)) => void];
export function pickSymbol(): Promise<string | null>;
export function setChartSymbol(symbol: string): Promise<void>;
export function say(note: string): void;
export type Ask = { text?: string; rows?: unknown };
export function ask(question: Ask): Promise<"drafted" | "kept" | "full" | "none">;
export type Picked = { id: string; alias: string; live: boolean } | null;
export function usePickedAccount(cls?: string): Picked;
export const STAGE_LOADING: string;
export type DraftVerb = "stage" | "edit" | "clear" | "place";
export function draft(account: string, verb: DraftVerb, body: Record<string, unknown>): Promise<{ status: number; body: unknown }>;
export function trackTerms(): { track?: "bid" | "mid" | "ask" };
export function Unserved(p: { label: string; product?: string | null; cls?: string; kind?: string; error?: unknown; eid?: string }): ReactElement;

export type ChainRow = {
  contract: string; root: string; expiry: string; strike: string; right: "call" | "put"; listed?: boolean; tradable?: boolean; multiplier?: string;
  bid?: string; ask?: string; mid?: string; last?: string; spot?: string; volume?: number; open_interest?: number; iv?: string; bid_iv?: string; ask_iv?: string;
  delta?: string; gamma?: string; theta?: string; vega?: string; rho?: string; theo?: string; std_dev?: string;
  p_itm?: string; p_otm?: string; p_be?: string; p_itm_iv?: string; p_otm_iv?: string; p_be_iv?: string;
  intrinsic?: string; time_value?: string; breakeven?: string; to_breakeven_pct?: string; distance?: string; distance_pct?: string; spread_pct?: string;
  bid_yield_pct?: string; ask_yield_pct?: string; bid_yield_ann_pct?: string; ask_yield_ann_pct?: string; iv_spread?: string; facts?: object; computed?: string[];
};
export type Expiry = { expiry: string; root: string; dte: number; atm_strike?: string };
export type ChainBody = { spot: number | null; expiries: Expiry[]; rows: ChainRow[]; feed?: "opra" | "indicative" | "delayed" | null; provider?: string | null; delay_s?: number | null; snapshot: number | null };
export type ChainQuery = Partial<Record<"dte_from" | "dte_to" | "expiry" | "root" | "expiry_from" | "expiry_to" | "period" | "strikes" | "strike_min" | "strike_max" | "strike_pct" | "strike_sd" | "spread_pct", string | number>>;
type ChainRead = { data: ChainBody | undefined; refusal: unknown | null; error: Error | null };
export function useChain(underlying: string | null, q?: ChainQuery): ChainRead;
export function useChainEach(underlying: string | null, qs: ChainQuery[]): ChainRead[];
export function rereadChain(underlying: string): Promise<void>;
export type TickWords = { ticks?: number; expiry?: string; strike_min?: string; strike_max?: string };
export type Ticks = { rows: Record<string, unknown>[]; lapsed: string | null; delay: { provider: string | null; delay_s: number | null } | null; at?: number };
export function useTicksEach(product: "chains", item: string | null, each: TickWords[]): Ticks[];
export function useDisplayTz(): string;

type Icon = ForwardRefExoticComponent<{ size?: string | number; strokeWidth?: string | number; className?: string; "aria-hidden"?: boolean | "true" | "false" } & RefAttributes<SVGSVGElement>>;
export const ChevronDown: Icon;
export const RefreshCw: Icon;
export function IconAct(p: { label: string; eid: string; icon: Icon; tip?: string; disabled?: boolean; className?: string; onClick?(): void }): ReactElement;
export function Act(p: { eid?: string; className?: string; variant?: "safe" | "danger" | "prominent"; disabled?: boolean; title?: string; onClick?(): void; children?: ReactNode }): ReactElement;
export function Logo(p: { symbol: string; cls: string; size: number; kind?: string | null }): ReactElement;
export function Updown(): ReactElement;
export function useScrollRegion<T extends HTMLElement = HTMLDivElement>(label?: string): { ref: (node: T | null) => void; tabIndex?: 0; role?: "region"; "aria-label"?: string };
export function refusalLine(status: number, body: unknown): string;
export function textOf(item: string): string;
export function classOf(item: string): string;
export function itemOf(cls: string, text: string): string;
export function asOfIn(timeZone: string): (t: number) => string;
export function clockIn(timeZone: string): (ms: number) => string;
export function decimalNumber(text: unknown): number | null;
export function compactNumber(n: number | null): string | null;
export function providerName(row: string): string;
export const INDICATIVE: string;
export function DelayedChip(p: { eid: string; delay?: { provider: string | null; delay_s: number | null }; short?: boolean }): ReactElement;
export const TAJI: "taji";
export function SourceMark(p: { eid: string; product: string; item?: string | null; by: readonly (string | null | undefined)[]; delay?: { provider: string | null; delay_s: number | null } | null; plain?: true }): ReactElement | null;
