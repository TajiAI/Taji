// The kernel's reference views (`plugins/stock/ui/view.fake.ts`) the scenes draw, and made-up answers to what their parts read.
import type { SurfaceAnswer } from "@taji/kit/options/surface";
import type { RowsBody } from "@taji/kit/state/rows";
import type { ViewNode, ViewProps } from "../../../plugins/stock/ui/spec";
import { EARNINGS, HIGH, REPORT, VALUATION } from "../../../plugins/stock/ui/view.fake";
import type { Tree } from "./scenes";

/** The scenes' now, Sep 30 2026 at 3:45 PM in New York (`scenes.ts`, which imports this file), and that day's open. */
const NOW = Date.UTC(2026, 8, 30, 19, 45) / 1000;
const OPEN = Date.UTC(2026, 8, 30, 13, 30) / 1000;

const rows = (list: Record<string, unknown>[], more: Partial<RowsBody> = {}): RowsBody => ({ rows: list, provider: "yahoo", lapsed: null, lost: 0, ...more });

/** 48 sessions' gaps in percent, most of them small, one in eight `wild` times as wide. */
const gaps = (symbol: string, size: number, wild: number, seed: number) =>
  rows(
    Array.from({ length: 48 }, (_, i) => {
      const at = OPEN - (47 - i) * 86_400;
      const wave = Math.sin(i * 2.4 + seed) * Math.cos(i * 0.9 + seed * 2);
      return { symbol, ts_utc: at, knowable_utc: at + 60, gap_pct: Number((size * wave * (i % 8 === seed ? wild : 1) + size / 8).toFixed(2)) };
    }),
    { fields: { gap_pct: { unit: "percent", doc: "The open over the prior close, less one." } } },
  );

/** An implied move as the kernel derives it: a `statistics` row off a chain fifteen minutes late. */
const implied = (symbol: string, price: string) =>
  rows([{ symbol, ts_event: (NOW - 900) * 1e9, ts_init: (NOW - 900) * 1e9, ts_ref: Date.UTC(2026, 10, 20) * 1e6, stat: "implied_move", price, quantity: null, update_action: null, computed: ["price"], provider: "yahoo", delayed: true, delay_s: 900 }]);

/** One expiry's smile, 17 strikes `step` apart about `spot`: `low` at its floor, steeper under it than over. */
const smile = (underlying: string, spot: number, step: number, low: number): SurfaceAnswer => ({
  underlying,
  provider: "yahoo",
  feed: "delayed",
  as_of: new Date((NOW - 900) * 1000).toISOString(),
  spot: spot.toFixed(2),
  smiles: [
    {
      expiry: "2026-10-30",
      root: underlying,
      dte: 30,
      points: Array.from({ length: 17 }, (_, i): [string, string] => {
        const strike = (Math.round(spot / step) + i - 8) * step;
        const away = Math.log(strike / spot) - 0.03;
        return [String(strike), (low + (away < 0 ? 1.9 : 1.2) * away * away - 0.12 * away + Math.sin(i * 2.1) * 0.0015).toFixed(4)];
      }),
    },
  ],
  atm: [{ expiry: "2026-10-30", root: underlying, dte: 30, iv: (low + 0.005).toFixed(4) }],
  tenors: [],
  volume: [],
});

const HOLIDAYS = ["2026-05-25", "2026-06-19", "2026-07-03", "2026-09-07"];
/** The 120 sessions to Sep 30, each at its day's midnight UTC as a daily bar is stamped. */
const SESSIONS = Array.from({ length: 180 }, (_, i) => new Date(Date.UTC(2026, 8, 30 - 179 + i)))
  .filter((day) => ![0, 6].includes(day.getUTCDay()) && !HOLIDAYS.includes(day.toISOString().slice(0, 10)))
  .slice(-120)
  .map((day) => day.getTime() / 1000);
const CLOSE = 20 * 3600;

/** `symbol`'s daily bars from `from` on: a walk of `swing` a day back from `last`, over the prior close `prior`. */
function daily(symbol: string, last: number, prior: number, swing: number, seed: number, volume: number, from = 0) {
  let state = seed;
  const next = () => (state = (state * 16_807) % 2_147_483_647) / 2_147_483_647;
  const c = [last, prior];
  while (c.length < SESSIONS.length) c.push(c.at(-1)! / (1 + (next() - 0.485) * swing));
  const closes = c.reverse().map((one) => Number(one.toFixed(2)));
  const volumes = SESSIONS.map(() => Math.round(volume * (0.7 + next() * 0.8)));
  const opens = closes.map((one, i) => Number(((closes[i - 1] ?? one) * (1 + Math.sin(i * 1.7) * 0.004)).toFixed(2)));
  /** How far past its open and close bar `i` went. */
  const past = (i: number, seed: number) => 0.002 + Math.abs(Math.sin(i * seed)) * 0.01;
  const cut = <T>(all: T[]) => all.filter((_, i) => SESSIONS[i]! >= from);
  const t = cut(SESSIONS);
  const rows = { timeframe: "D", adjustment: "split", dataset_id: null, t, o: cut(opens), h: cut(closes.map((one, i) => Number((Math.max(one, opens[i]!) * (1 + past(i, 2.3))).toFixed(2)))), l: cut(closes.map((one, i) => Number((Math.min(one, opens[i]!) * (1 - past(i, 3.1))).toFixed(2)))), c: cut(closes), v: cut(volumes), knowable_utc: t.map((at) => at + CLOSE) };
  return { product: "bars", parts: [{ symbol, class: "equity", provider: "yahoo", source: "vendor", fetched_at_utc: NOW, through_utc: null, count: t.length, clamped: false, rows, error: null, cost_usd: null }], missing: [] };
}

/** `get/details`' figures an overview reads, all of them Yahoo's. */
const details = (symbol: string, name: string, figures: { high_52w: string; low_52w: string; market_cap: string }) => ({
  rows: [{ symbol, name, knowable_utc: NOW - 3_600, ...figures, sources: ["name", ...Object.keys(figures)].map((column) => ({ column, provider: "yahoo" })) }],
});

const day = (symbol: string, last: string, prev_close: string, change: string, change_pct: string) => ({ symbol, last, as_of: NOW - 900, prev_close, change, change_pct, session_close: null, session: "regular", session_change: null, session_change_pct: null, next: null });

const SINCE = { line: "2026-07-20", table: "2026-09-17" };
/** Two names as an agent asked for their quotes lays them out: the price and its day, its year in tiles, the quarter's line, the last ten closes. */
const overview = (symbols: string): ViewNode => {
  const quote = (column: string) => ({ product: "quotes", words: { symbols }, column });
  const tile = (label: string, column: string, format: "price" | "dollars"): ViewNode => ({ type: "stat", label, format, value: { product: "details", words: { symbols }, column } });
  const bars = (from: string) => ({ product: "bars", words: { symbols, timeframe: "D", from } });
  return {
    type: "card",
    title: symbols,
    children: [
      { type: "stat", label: "Last", format: "price", value: quote("last"), delta: quote("change_pct"), delta_format: "percent" },
      { type: "grid", columns: 3, children: [tile("52-week high", "high_52w", "price"), tile("52-week low", "low_52w", "price"), tile("Market cap", "market_cap", "dollars")] },
      { type: "paths", source: bars(SINCE.line), columns: [{ column: "close", label: "Daily close", format: "price" }] },
      { type: "table", source: bars(SINCE.table), sort: { column: "start_dt", dir: "desc" }, columns: [{ column: "start_dt", label: "Date", format: "date" }, { column: "close", format: "price" }, { column: "volume", format: "int" }] },
    ],
  };
};
const QUOTES: ViewProps = { root: { type: "grid", columns: 2, children: [overview("equity:NVDA"), overview("equity:AMD")] } };

const words = (symbol: string) => `symbols=equity:${symbol}`;
const report = `from=${REPORT.from}&after=${REPORT.after}`;
const barsOf = (symbol: string, ...walk: [last: number, prior: number, swing: number, seed: number, volume: number]) =>
  Object.fromEntries([...Object.values(SINCE).map((from) => [`from=${from}`, Date.parse(from) / 1000] as const), ["limit=120", 0] as const].map(([span, from]) => [`get/bars?${words(symbol)}&timeframe=D&${span}`, daily(symbol, ...walk, from)]));
/** NVDA's and AMD's by symbol, the valuation on any words. */
export const VIEW_READS: Tree = {
  [`get/statistics?${words("NVDA")}&${report}`]: implied("NVDA", "0.0714"),
  [`get/statistics?${words("AMD")}&${report}`]: implied("AMD", "0.0932"),
  [`get/taji.sessions?${words("NVDA")}`]: gaps("NVDA", 1.6, 2.1, 1),
  [`get/taji.sessions?${words("AMD")}`]: gaps("AMD", 2.3, 2.6, 3),
  "get/mine.dcf": rows(Array.from({ length: 11 }, (_, i) => ({ symbol: "RKLB", ts_utc: OPEN - (10 - i) * 86_400, fair: (24 + i * 1.6).toFixed(2), upside: "18.2" })), { provider: null, computed_by: { plugin: "mine", version: "0.1.0" } }),
  [`options/surface?${words("NVDA")}`]: smile("NVDA", 187.4, 5, 0.412),
  [`options/surface?${words("AMD")}`]: smile("AMD", 161.8, 5, 0.538),
  "quotes/NVDA": day("NVDA", "187.40", "185.12", "2.28", "1.2316"),
  "quotes/AMD": day("AMD", "161.80", "164.37", "-2.57", "-1.5635"),
  [`get/details?${words("NVDA")}`]: details("NVDA", "NVIDIA Corporation", { high_52w: "212.19", low_52w: "86.62", market_cap: "4560000000000" }),
  [`get/details?${words("AMD")}`]: details("AMD", "Advanced Micro Devices, Inc.", { high_52w: "186.65", low_52w: "76.48", market_cap: "262400000000" }),
  ...barsOf("NVDA", 187.4, 185.12, 0.045, 11, 168_000_000),
  ...barsOf("AMD", 161.8, 164.37, 0.06, 29, 42_000_000),
};
/** Both streamed fifteen minutes late, as keyless Yahoo's are. */
export const VIEW_LATE = { NVDA: { provider: "yahoo", delay_s: 900 }, AMD: { provider: "yahoo", delay_s: 900 } };
export const VIEWS = { earnings: EARNINGS, high: HIGH, quotes: QUOTES, valuation: VALUATION };
