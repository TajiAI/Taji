// The fake kernel's data reads as the kernel answers them: a scene's `get/bars`, `get/quotes` and `get/chains`,
// held as parts of JSON rows, and its reference products (`get/search`, `get/details`, `get/instrument`,
// `get/fundamentals`) and row products (depth, trades, status, news, corporate actions, earnings, screener, filings, insider trades, executive pay), held as `{rows}` on
// the kernel's columns, encoded as that product's Arrow, and the paths the window asks them at, which a scene keys its
// answers by.
import { Bool, DateDay, Decimal, Field, Int32, Int64, List, makeData, RecordBatch, Schema, Struct, Table, TimestampMicrosecond, Utf8, tableToIPC, vectorFromArray, type Data, type DataType } from "apache-arrow";
import type { Column } from "@taji/kit/test/fixture";
import corporateActions from "../../../engine/crates/taji/tests/fixtures/wire/data-corporate_actions.json";
import depth from "../../../engine/crates/taji/tests/fixtures/wire/data-depth.json";
import details from "../../../engine/crates/taji/tests/fixtures/wire/data-details.json";
import fundamentals from "../../../engine/crates/taji/tests/fixtures/wire/data-fundamentals.json";
import instrument from "../../../engine/crates/taji/tests/fixtures/wire/data-instrument.json";
import news from "../../../engine/crates/taji/tests/fixtures/wire/data-news.json";
import screener from "../../../engine/crates/taji/tests/fixtures/wire/data-screener.json";
import search from "../../../engine/crates/taji/tests/fixtures/wire/data-search.json";
import status from "../../../engine/crates/taji/tests/fixtures/wire/data-status.json";
import trades from "../../../engine/crates/taji/tests/fixtures/wire/data-trades.json";
import streamedQuotes from "../../../engine/crates/taji/tests/fixtures/wire/ws-market-quotes.json";

export const ARROW = "application/vnd.apache.arrow.stream";

/** A request's query as the scenes spell their keys: an item's colon and a spread's commas unescaped. */
export const plain = (search: string) => search.replace(/%3A/gi, ":").replace(/%2C/gi, ",");

/** `get/bars` for one item (`equity:AAPL`), `from` to `to` UTC seconds, as `useBars` asks it. */
export function barsPath(item: string, timeframe: string, from: number, to: number): string {
  return plain(`get/bars?${new URLSearchParams({ symbols: item, timeframe, from: String(from), to: String(to) })}`);
}

/** Every expiry and strike of the `item` underlying's chain, as the option chain pane's `useChain` asks it. */
export const chainPath = (item: string) => `get/chains?symbols=${item}&dte_from=0&dte_to=900&strikes=all`;

/** `x`'s exact text as a Decimal128(38, 10) mantissa, as the kernel's `px::from_f64` reads a number's shortest text. */
function mantissa(x: string | number): bigint {
  const text = String(x);
  const negative = text.startsWith("-");
  const [whole, fraction = ""] = text.replace(/^[-+]/, "").split(".");
  const m = BigInt((whole || "0") + fraction.padEnd(10, "0").slice(0, 10));
  return negative ? -m : m;
}

/** `values` as a Decimal128(38, 10) column, a null cell where a value is absent. */
export function decimals(values: (string | number | null | undefined)[]): Data<Decimal> {
  const words = new Uint32Array(values.length * 4);
  const valid = new Uint8Array(Math.ceil(values.length / 8));
  let nulls = 0;
  values.forEach((value, i) => {
    if (value === null || value === undefined || value === "") return void nulls++;
    valid[i >> 3]! |= 1 << (i & 7);
    const bits = BigInt.asUintN(128, mantissa(value));
    for (let w = 0; w < 4; w++) words[i * 4 + w] = Number((bits >> BigInt(32 * w)) & 0xffff_ffffn);
  });
  return makeData({ type: new Decimal(10, 38, 128), length: values.length, nullCount: nulls, nullBitmap: nulls > 0 ? valid : null, data: words });
}

const micros = (seconds: (number | null | undefined)[]) =>
  vectorFromArray(seconds.map((s) => (s == null ? null : Math.round(s * 1000))), new TimestampMicrosecond("UTC")).data[0]!;
const texts = (values: (string | null | undefined)[]) => vectorFromArray(values.map((v) => v ?? null), new Utf8()).data[0]!;

/** `columns` (name, nullable, data) as one Arrow IPC stream under `metadata`. */
function stream(columns: [string, boolean, Data][], metadata: Record<string, string | null | undefined>, length: number): Uint8Array {
  const fields = columns.map(([name, nullable, data]) => new Field(name, data.type as DataType, nullable));
  const meta = new Map(Object.entries(metadata).filter((entry): entry is [string, string] => typeof entry[1] === "string"));
  const schema = new Schema(fields, meta);
  const data = makeData({ type: new Struct(fields), length, nullCount: 0, children: columns.map(([, , data]) => data) });
  return tableToIPC(new Table(schema, [new RecordBatch(schema, data)]), "stream");
}

type Part<R> = { symbol: string; provider?: string | null; fetched_at_utc?: number | null; rows: R };
type Answer<R> = { parts?: Part<R>[] };
type BarColumns = { timeframe?: string; adjustment?: string; dataset_id?: string | null; t: number[]; o: (number | null)[]; h: (number | null)[]; l: (number | null)[]; c: (number | null)[]; v: (number | null)[]; knowable_utc?: number[] };

/** A scene's `get/bars` answer as the bars Arrow; `query` names the timeframe a part-less answer has none of. */
export function barsArrow(answer: Answer<BarColumns>, query: URLSearchParams): Uint8Array {
  const parts = answer.parts ?? [];
  const each = <T>(pick: (part: Part<BarColumns>, i: number) => T) => parts.flatMap((part) => part.rows.t.map((_, i) => pick(part, i)));
  const first = parts[0]?.rows;
  return stream(
    [
      ["symbol", false, texts(each((part) => part.symbol))],
      ["provider", true, texts(each((part) => part.provider))],
      ["start_dt", false, micros(each((part, i) => part.rows.t[i]))],
      ["knowable", false, micros(each((part, i) => part.rows.knowable_utc?.[i] ?? part.rows.t[i]))],
      ["open", false, decimals(each((part, i) => part.rows.o[i]))],
      ["high", false, decimals(each((part, i) => part.rows.h[i]))],
      ["low", false, decimals(each((part, i) => part.rows.l[i]))],
      ["close", false, decimals(each((part, i) => part.rows.c[i]))],
      ["volume", false, decimals(each((part, i) => part.rows.v[i] ?? 0))],
      ["vwap", true, decimals(each(() => null))],
    ],
    { timeframe: first?.timeframe ?? query.get("timeframe") ?? "", adjustment: first?.adjustment ?? "raw", dataset_id: first?.dataset_id },
    parts.reduce((n, part) => n + part.rows.t.length, 0),
  );
}

type Tick = { ts_event: string; bid_price?: string | null; ask_price?: string | null; bid_size?: string | null; ask_size?: string | null; price?: string };
type Ticks = { quotes?: Tick[]; trades?: Tick[] };

/** A scene's `get/quotes` answer as the quotes Arrow: one row a symbol, its quote tick's book and its trade tick's last. */
export function quotesArrow(answer: Answer<Ticks>): Uint8Array {
  const rows = (answer.parts ?? []).map((part) => ({ symbol: part.symbol, provider: part.provider, quote: part.rows.quotes?.[0], trade: part.rows.trades?.[0] }));
  const seconds = (tick: Tick | undefined) => (tick ? Number(tick.ts_event) / 1e9 : null);
  return stream(
    [
      ["symbol", false, texts(rows.map((row) => row.symbol))],
      ["ts", false, micros(rows.map((row) => seconds(row.quote ?? row.trade) ?? 0))],
      ["bid", true, decimals(rows.map((row) => row.quote?.bid_price))],
      ["ask", true, decimals(rows.map((row) => row.quote?.ask_price))],
      ["last", true, decimals(rows.map((row) => row.trade?.price))],
      ["bid_size", true, decimals(rows.map((row) => row.quote?.bid_size))],
      ["ask_size", true, decimals(rows.map((row) => row.quote?.ask_size))],
      ["last_ts", true, micros(rows.map((row) => seconds(row.trade)))],
      ["provider", true, texts(rows.map((row) => row.provider))],
      ["delayed", true, vectorFromArray(rows.map(() => null), new Bool()).data[0]!],
      ["last_exchange", true, texts(rows.map(() => null))],
      ["last_conditions", false, vectorFromArray(rows.map(() => []), new List(new Field("item", new Utf8(), true))).data[0]!],
    ],
    {},
    rows.length,
  );
}

type JsonRow = Record<string, unknown> & { probability?: Record<string, string | null> };
type ChainExpiry = { expiry: string; root: string; dte: number; atm_strike?: string };
type ChainJson = { spot?: number | string | null; feed?: string | null; expiries?: ChainExpiry[]; rows: JsonRow[] };

const FIGURES = ["bid", "ask", "mid", "last", "spot"] as const;
const GREEKS = ["iv", "bid_iv", "ask_iv", "delta", "gamma", "theta", "vega", "rho", "theo", "std_dev", "breakeven"] as const;
const ODDS = ["itm", "otm", "be", "itm_iv", "otm_iv", "be_iv", "be_short_iv"] as const;
const DERIVED = ["intrinsic", "time_value", "to_breakeven_pct", "distance", "distance_pct", "spread_pct", "bid_yield_pct", "ask_yield_pct", "bid_yield_ann_pct", "ask_yield_ann_pct", "iv_spread"] as const;

const day = (date: string, days: number) => new Date(Date.parse(`${date}T00:00:00Z`) + days * 86_400_000);
const ymd = (date: Date) => date.toISOString().slice(0, 10);

/** `period`'s span from `today`, as the kernel's finder words (`engine/crates/taji-trading/src/hub/store/chain.rs`). */
function periodSpan(word: string, today: string): [string, string] {
  const t = day(today, 0);
  const [y, m] = [t.getUTCFullYear(), t.getUTCMonth()];
  const end = (year: number, month: number) => ymd(new Date(Date.UTC(year, month + 1, 0)));
  switch (word) {
    case "this_week":
      return [today, ymd(day(today, 7 - (t.getUTCDay() || 7)))];
    case "this_month":
      return [today, end(y, m)];
    case "next_30_days":
      return [today, ymd(day(today, 30))];
    case "next_45_days":
      return [today, ymd(day(today, 45))];
    case "next_90_days":
      return [today, ymd(day(today, 90))];
    case "next_month":
      return [ymd(new Date(Date.UTC(y, m + 1, 1))), end(y, m + 1)];
    default: {
      const q = Math.floor(m / 3) + 1;
      return [ymd(new Date(Date.UTC(y, q * 3, 1))), end(y, q * 3 + 2)];
    }
  }
}

/**
 * One part's rows as the kernel cuts them for `q`'s words, each applied only where the ask names it (a scene's own
 * rows are the vendor's whole read): expiries, strikes, then the spread; with the kernel's figures on every row and
 * each expiry's `atm_strike` (`taji_brokerage::chain::figures`, `with_atm`).
 */
function cut(part: Part<ChainJson>, q: URLSearchParams) {
  const num = (value: unknown) => (value === undefined || value === null || value === "" ? null : Number(value));
  const spot = num(part.rows.spot);
  const listed = part.rows.expiries ?? [];
  const dteOf = (row: JsonRow) => listed.find((e) => e.expiry === row.expiry && e.root === row.root)?.dte ?? 0;
  const today = listed[0] ? ymd(day(listed[0].expiry, -listed[0].dte)) : "";
  const [from, to] = q.has("period") ? periodSpan(q.get("period")!, today) : [q.get("expiry_from"), q.get("expiry_to")];
  // The listing (`strikes=0`): every expiry in the window, no rows.
  if (q.get("strikes") === "0")
    return { rows: [], expiries: listed.filter((e) => (!q.has("dte_from") || e.dte >= Number(q.get("dte_from"))) && (!q.has("dte_to") || e.dte <= Number(q.get("dte_to")))) };
  let rows = part.rows.rows.filter(
    (row) =>
      (!q.has("expiry") || row.expiry === q.get("expiry")) &&
      (!q.has("root") || row.root === q.get("root")) &&
      (!q.has("dte_from") || dteOf(row) >= Number(q.get("dte_from"))) &&
      (!q.has("dte_to") || dteOf(row) <= Number(q.get("dte_to"))) &&
      (!from || String(row.expiry) >= from) &&
      (!to || String(row.expiry) <= to) &&
      (!q.has("strike_min") || Number(row.strike) >= Number(q.get("strike_min"))) &&
      (!q.has("strike_max") || Number(row.strike) <= Number(q.get("strike_max"))),
  );
  if (q.has("strike_pct") && spot !== null) {
    const [below, above] = q.get("strike_pct")!.split(":").map(Number) as [number, number?];
    rows = rows.filter((row) => Number(row.strike) >= spot * (1 - below / 100) - 1e-9 && Number(row.strike) <= spot * (1 + (above ?? below) / 100) + 1e-9);
  }
  const groups = [...new Set(rows.map((row) => `${row.expiry} ${row.root}`))];
  /** Each expiry's strikes in `held`, nearest `spot` first (ascending without one), one pass over the rows. */
  const nearestIn = (held: JsonRow[]) => {
    const by = new Map<string, Set<number>>();
    for (const row of held) {
      const group = `${row.expiry} ${row.root}`;
      by.set(group, (by.get(group) ?? new Set()).add(Number(row.strike)));
    }
    return (group: string) => {
      const strikes = [...(by.get(group) ?? [])].sort((a, b) => a - b);
      return spot === null ? strikes : strikes.sort((a, b) => Math.abs(a - spot) - Math.abs(b - spot) || a - b);
    };
  };
  // One expiry's read: its 20 strikes nearest spot unless the ask names a count.
  const count = q.get("strikes") ?? (q.has("expiry") ? "20" : "all");
  if (count !== "all") {
    const nearest = nearestIn(rows);
    const kept = new Map(groups.map((group) => [group, new Set(nearest(group).slice(0, Number(count)))]));
    rows = rows.filter((row) => kept.get(`${row.expiry} ${row.root}`)!.has(Number(row.strike)));
  }
  const mid = (row: JsonRow) => num(row.mid) ?? (num(row.bid) !== null && num(row.ask) !== null ? (num(row.bid)! + num(row.ask)!) / 2 : null);
  const spreadOf = (row: JsonRow) => (num(row.bid) !== null && num(row.ask) !== null && mid(row) ? ((num(row.ask)! - num(row.bid)!) / mid(row)!) * 100 : null);
  const nearest = nearestIn(rows);
  const sd = new Map(
    groups.map((group) => {
      const first = nearest(group)[0];
      const at = rows.filter((row) => `${row.expiry} ${row.root}` === group && Number(row.strike) === first);
      const row = at.find((r) => r.right === "Call") ?? at[0];
      const iv = num(row?.iv);
      return [group, iv === null ? null : iv * Math.sqrt(Math.max(dteOf(row!), 0.5) / 365)] as const;
    }),
  );
  const band = q.get("spread_pct");
  const [outside, edges] = band?.startsWith("!") ? [true, band.slice(1)] : [false, band ?? ""];
  const [lo, hi] = edges.split(":").map((x) => (x === "" ? null : Number(x)));
  const cutSd = q.has("strike_sd") && spot !== null;
  const dropped = new Set(
    rows
      .filter((row) => {
        const spread = spreadOf(row);
        if (band !== null && (spread === null || ((lo == null || spread >= lo) && (hi == null || spread <= hi)) === outside)) return true;
        const width = sd.get(`${row.expiry} ${row.root}`);
        return cutSd && width != null && Math.abs(Number(row.strike) - spot!) > Number(q.get("strike_sd")) * spot! * width;
      })
      .map((row) => row.contract),
  );
  rows = rows.filter((row) => !dropped.has(row.contract as string));
  const figured = rows.map((row) => {
    const [k, call] = [Number(row.strike), row.right === "Call"];
    const [bid, ask, theo] = [num(row.bid), num(row.ask), num(row.theo) ?? mid(row)];
    const midOf = mid(row);
    const dte = dteOf(row);
    const intrinsic = spot === null ? null : Math.max(0, call ? spot - k : k - spot);
    const stated = num(row.breakeven);
    const breakeven = stated ?? (midOf === null ? null : call ? k + midOf : k - midOf);
    const of = (n: number | null) => (n === null || spot === null || spot === 0 ? null : (n / spot) * 100);
    const ann = (n: number | null) => (n === null || dte <= 0 ? null : (n * 365) / dte);
    const [bidnum, asknum] = [num(row.bid_iv), num(row.ask_iv)];
    const figures: Record<(typeof DERIVED)[number], number | null> = {
      intrinsic,
      time_value: midOf === null || intrinsic === null ? null : Math.max(0, midOf - intrinsic),
      to_breakeven_pct: breakeven === null || spot === null ? null : ((breakeven - spot) / spot) * 100,
      distance: spot === null ? null : Math.abs(k - spot),
      distance_pct: spot === null ? null : (Math.abs(k - spot) / spot) * 100,
      spread_pct: spreadOf(row),
      bid_yield_pct: of(bid),
      ask_yield_pct: of(ask),
      bid_yield_ann_pct: ann(of(bid)),
      ask_yield_ann_pct: ann(of(ask)),
      iv_spread: bidnum !== null && asknum !== null ? asknum - bidnum : null,
    };
    const kernel = stated === null && breakeven !== null;
    return { ...row, ...(row.theo === undefined && theo !== null ? { theo: theo.toFixed(2) } : {}), ...(breakeven === null ? {} : { breakeven: breakeven.toFixed(10) }), ...(kernel ? { computed: [...((row.computed as string[] | undefined) ?? []), "breakeven"] } : {}), ...Object.fromEntries(DERIVED.map((name) => [name, figures[name] === null ? null : figures[name]!.toFixed(10)])) } as JsonRow;
  });
  const expiries = listed
    .filter((e) => figured.some((row) => row.expiry === e.expiry && row.root === e.root))
    .map((e) => {
      const strikes = figured.filter((row) => row.expiry === e.expiry && row.root === e.root).map((row) => Number(row.strike));
      const atm = spot === null ? null : strikes.reduce((best, k) => (Math.abs(k - spot) < Math.abs(best - spot) || (Math.abs(k - spot) === Math.abs(best - spot) && k < best) ? k : best));
      return { ...e, ...(atm === null ? {} : { atm_strike: String(atm) }) };
    });
  return { rows: figured, expiries };
}

/** A scene's `get/chains` answer as the chains Arrow: every part's rows, its `expiries`, `spot` and `feed` metadata keyed by the asked item (`equity:AAPL`), the kernel's `Display` form, else the part's symbol. */
export function chainsArrow(answer: Answer<ChainJson>, query = new URLSearchParams()): Uint8Array {
  const cuts = (answer.parts ?? []).map((part) => ({ part, ...cut(part, query) }));
  const parts = cuts.map(({ part, expiries }) => ({ ...part, rows: { ...part.rows, expiries: part.rows.expiries && expiries } }));
  const rows = cuts.flatMap(({ part, rows }) => rows.map((row) => ({ part, row })));
  const at = (key: string) => rows.map(({ row }) => row[key] as string | number | null | undefined);
  const facts = (row: JsonRow) => row.facts as ({ multiplier?: string } & Record<string, unknown>) | undefined;
  const fact = (key: string) => rows.map(({ row }) => facts(row)?.[key] ?? null);
  const keyed = <T>(pick: (body: ChainJson) => T | null | undefined) => {
    const known = parts.flatMap((part) => {
      const value = pick(part.rows);
      return value == null ? [] : [[query.get("symbols") ?? part.symbol, value]];
    });
    return known.length > 0 ? JSON.stringify(Object.fromEntries(known)) : null;
  };
  return stream(
    [
      ["underlying", false, texts(rows.map(({ part }) => part.symbol))],
      ["provider", true, texts(rows.map(({ part }) => part.provider))],
      ["snapshot_dt", false, micros(rows.map(({ part }) => part.fetched_at_utc ?? 0))],
      ["contract", false, texts(at("contract") as string[])],
      ["root", false, texts(at("root") as string[])],
      ["expiry", false, vectorFromArray(rows.map(({ row }) => Date.parse(row.expiry as string)), new DateDay()).data[0]!],
      ["strike", false, decimals(at("strike"))],
      ["right", false, texts(rows.map(({ row }) => String(row.right).toLowerCase()))],
      ["listed", false, vectorFromArray(rows.map(() => true), new Bool()).data[0]!],
      ["tradable", true, vectorFromArray(rows.map(({ row }) => (row.tradable as boolean | undefined) ?? null), new Bool()).data[0]!],
      ["ts", true, micros(rows.map(({ row }) => (typeof row.ts === "string" ? Date.parse(row.ts) / 1000 : null)))],
      ["ticks", true, column(["ticks", RUNG, true], fact("ticks"))],
      ["spread_ticks", true, column(["spread_ticks", RUNG, true], fact("spread_ticks"))],
      ["last_trade_at", true, micros(fact("last_trade_at").map((v) => (typeof v === "string" ? Date.parse(v) / 1000 : null)))],
      ["first_notice", true, column(["first_notice", "Date32", true], fact("first_notice"))],
      ["settlement", true, texts(fact("settlement") as (string | null)[])],
      ["style", true, texts(fact("style") as (string | null)[])],
      ["expiry_type", true, texts(fact("expiry_type") as (string | null)[])],
      ["qty_step", true, decimals(fact("qty_step") as (string | undefined)[])],
      ["min_qty", true, decimals(fact("min_qty") as (string | undefined)[])],
      ["multiplier", true, decimals(rows.map(({ row }) => (row.multiplier as string | undefined) ?? facts(row)?.multiplier))],
      ...FIGURES.map((key): [string, boolean, Data] => [key, true, decimals(at(key))]),
      ["volume", true, decimals(at("volume"))],
      ["open_interest", true, decimals(at("open_interest"))],
      ["bid_size", true, decimals(at("bid_size"))],
      ["ask_size", true, decimals(at("ask_size"))],
      ["last_size", true, decimals(at("last_size"))],
      ...GREEKS.map((key): [string, boolean, Data] => [key, true, decimals(at(key))]),
      ...ODDS.map((key): [string, boolean, Data] => [`p_${key}`, true, decimals(rows.map(({ row }) => row.probability?.[key]))]),
      ["computed", false, vectorFromArray(rows.map(({ row }) => (row.computed as string[] | undefined) ?? []), new List(new Field("item", new Utf8(), true))).data[0]!],
      ...DERIVED.map((key): [string, boolean, Data] => [key, true, decimals(at(key))]),
    ],
    {
      expiries: keyed((body) => body.expiries?.map(({ expiry, root, dte, atm_strike }) => ({ expiry, root, dte, ...(atm_strike === undefined ? {} : { atm_strike }) }))),
      spot: keyed((body) => (body.spot == null ? null : String(body.spot))),
      feed: keyed((body) => body.feed),
    },
    rows.length,
  );
}

const RUNG = 'List(Struct("from": Decimal128(38, 10), "increment": Decimal128(38, 10)))';
const SOURCE = 'List(Struct("column": Utf8, "provider": Utf8))';

/** One column's cells as the fixture's Arrow type: a decimal from its text, an instant or count from a number or its
 *  digits, a list its items (`tick_schedule`, `sources` their structs), an absent cell null. */
function column([name, type, nullable]: Column, cells: unknown[]): Data {
  const or = <T>(cell: unknown, to: (cell: never) => T) => (cell === undefined || cell === null ? null : to(cell as never));
  switch (type) {
    case "Utf8":
      return texts(cells.map((cell) => or(cell, (v: unknown) => (typeof v === "string" ? v : JSON.stringify(v)))));
    case "Int64":
      return vectorFromArray(cells.map((cell) => or(cell, (v: string | number) => BigInt(v))), new Int64()).data[0]!;
    case "Int32":
      return vectorFromArray(cells.map((cell) => or(cell, (v: number) => v)), new Int32()).data[0]!;
    case "Decimal128(38, 10)":
      return decimals(cells as (string | number | null | undefined)[]);
    case "Boolean":
      return vectorFromArray(cells.map((cell) => or(cell, (v: boolean) => v)), new Bool()).data[0]!;
    case 'Timestamp(µs, "UTC")':
      return micros(cells.map((cell) => or(cell, (v: number) => v)));
    case "Date32":
      return vectorFromArray(cells.map((cell) => or(cell, (v: string) => Date.parse(`${v}T00:00:00Z`))), new DateDay()).data[0]!;
    case "List(Utf8)":
      return vectorFromArray(cells.map((cell) => (cell ?? (nullable ? null : [])) as string[] | null), new List(new Field("item", new Utf8(), true))).data[0]!;
    case RUNG: {
      const absent = cells.map((v) => nullable && (v === undefined || v === null));
      const rungs = cells.map((v) => (v as { from: string; increment: string }[] | null | undefined) ?? []);
      const flat = rungs.flat();
      const fields = [new Field("from", new Decimal(10, 38, 128), false), new Field("increment", new Decimal(10, 38, 128), false)];
      const child = makeData({ type: new Struct(fields), length: flat.length, nullCount: 0, children: [decimals(flat.map((r) => r.from)), decimals(flat.map((r) => r.increment))] });
      const offsets = Int32Array.from([0, ...rungs.map((_, i) => rungs.slice(0, i + 1).reduce((n, r) => n + r.length, 0))]);
      const nullBitmap = Uint8Array.from({ length: Math.ceil(rungs.length / 8) }, (_, byte) => absent.slice(byte * 8, byte * 8 + 8).reduce((bits, gone, bit) => (gone ? bits : bits | (1 << bit)), 0));
      return makeData({ type: new List(new Field("item", child.type, true)), length: rungs.length, nullCount: absent.filter(Boolean).length, nullBitmap, valueOffsets: offsets, child });
    }
    case SOURCE: {
      const lists = cells.map((v) => (v as { column: string; provider: string }[] | null | undefined) ?? []);
      const flat = lists.flat();
      const fields = [new Field("column", new Utf8(), true), new Field("provider", new Utf8(), true)];
      const child = makeData({ type: new Struct(fields), length: flat.length, nullCount: 0, children: [texts(flat.map((s) => s.column)), texts(flat.map((s) => s.provider))] });
      const offsets = Int32Array.from([0, ...lists.map((_, i) => lists.slice(0, i + 1).reduce((n, l) => n + l.length, 0))]);
      return makeData({ type: new List(new Field("item", child.type, true)), length: lists.length, nullCount: 0, valueOffsets: offsets, child });
    }
  }
  throw new Error(`${name}: the fake kernel encodes no ${type} column`);
}

/** The item the kernel names a row's `symbol` by (`hub::reference::itemed`): the asked item of that text, else the
 *  symbol in the read's class, its `class=` or its first item's, an ask naming neither an equity's. */
const itemIn = (query: URLSearchParams | undefined, symbol: string): string => {
  const asked = query?.get("symbols")?.split(",") ?? [];
  return asked.find((item) => item.slice(item.indexOf(":") + 1) === symbol) ?? `${query?.get("class") ?? asked[0]?.split(":")[0] ?? "equity"}:${symbol}`;
};

/** `fixture`'s product: a scene's `{rows, provider?, lapsed?, summary?}` on the kernel's columns as its Arrow (a live
 *  read's metadata and a page's `summary` beside); a cell a row leaves out is null, a key instant (`knowable_utc`) 1,
 *  an `item` the kernel's of its `symbol` for the `query` ([`itemIn`]) where the row states none, a stated null (a future's root) staying null. */
const rowsArrow =
  (fixture: { schema: unknown[] }) =>
  (answer: { rows?: Record<string, unknown>[]; provider?: string; lapsed?: string; providers?: string[]; summary?: object }, query?: URLSearchParams): Uint8Array => {
    const rows = answer.rows ?? [];
    const columns = fixture.schema as Column[];
    const cell = (row: Record<string, unknown>, name: string) =>
      row[name] ?? (name === "knowable_utc" ? 1 : name === "item" && row.item === undefined && typeof row.symbol === "string" ? itemIn(query, row.symbol) : null);
    const cells = (name: string) => rows.map((row) => cell(row, name));
    return stream(
      columns.map((one): [string, boolean, Data] => [one[0], one[2], column(one, cells(one[0]))]),
      { provider: answer.provider, lapsed: answer.lapsed, providers: answer.providers && JSON.stringify(answer.providers), summary: answer.summary && JSON.stringify(answer.summary) },
      rows.length,
    );
  };

/** A symbol's day as a scene states it: the window's `DayQuote`, decimals as text, instants UTC seconds. */
export type DayJson = {
  symbol: string;
  last: string | null;
  as_of?: number | null;
  prev_close: string | null;
  change: string | null;
  change_pct: string | null;
  session_close?: string | null;
  session: string | null;
  session_change: string | null;
  session_change_pct: string | null;
  next: { session: string; at: number } | null;
  /** The symbol's book and last print beside its day, as a stream row carries them. */
  bid?: string | null;
  ask?: string | null;
  bid_size?: string | null;
  ask_size?: string | null;
  last_ts?: number | null;
  book_ts?: number | null;
  delayed?: boolean | null;
  delay_s?: number | null;
};

/** `days` as the kernel streams quotes on `/ws/market` (and answers a socket `get` of them): one row each on
 *  `get/quotes`' columns (`ws-market-quotes.json`), the day under `market_session`, `next_session` and `next_at`. */
export function dayQuotesArrow(days: DayJson[]): Uint8Array {
  return rowsArrow(streamedQuotes.rows.arrow)({
    rows: days.map((day) => ({
      symbol: day.symbol,
      ts: day.as_of ?? 0,
      ts_init: 0,
      provider: "alpaca",
      last: day.last,
      last_ts: day.last_ts ?? day.as_of ?? null,
      book_ts: day.book_ts ?? null,
      bid: day.bid,
      ask: day.ask,
      bid_size: day.bid_size,
      ask_size: day.ask_size,
      delayed: day.delayed,
      delay_s: day.delay_s ?? null,
      prev_close: day.prev_close,
      change: day.change,
      change_pct: day.change_pct,
      session_close: day.session_close ?? null,
      session_change: day.session_change,
      session_change_pct: day.session_change_pct,
      market_session: day.session,
      next_session: day.next?.session ?? null,
      next_at: day.next?.at ?? null,
    })),
  });
}

/** `get/earnings`' columns, `taji_brokerage::reference` `earnings`: the kernel's own schema. */
const EARNINGS: Column[] = [
  ["symbol", "Utf8", false],
  ["item", "Utf8", false],
  ["knowable_utc", "Int64", false],
  ["report_date", "Date32", true],
  ["timing", "Utf8", true],
  ["fiscal_year", "Int64", true],
  ["fiscal_period", "Utf8", true],
  ["eps_estimate", "Decimal128(38, 10)", true],
  ["eps_actual", "Decimal128(38, 10)", true],
  ["eps_surprise", "Decimal128(38, 10)", true],
  ["eps_surprise_pct", "Decimal128(38, 10)", true],
  ["revenue_estimate", "Decimal128(38, 10)", true],
  ["revenue_actual", "Decimal128(38, 10)", true],
  ["revenue_surprise", "Decimal128(38, 10)", true],
  ["revenue_surprise_pct", "Decimal128(38, 10)", true],
  ["verified", "Boolean", true],
  ["provider", "Utf8", true],
  ["revenue_estimate_provider", "Utf8", true],
  ["revenue_actual_provider", "Utf8", true],
  ["name", "Utf8", true],
  ["primary", "Boolean", true],
];

/** A revenue figure and the provider that states it. */
type Stated = { value: number; by: string };

/** One reported or scheduled quarter, `timing` as the kernel states it (`bmo` or `amc`), `fiscal` the company's own year
 *  and period (`[2026, "Q3"]`) where a provider states them, its revenue figures each
 *  named by its provider as the kernel joins them (`hub/join.rs`), `name` and `primary` as `listings` fills them. */
export type Quarter = {
  symbol: string;
  name?: string;
  primary?: true;
  date: string;
  timing?: "bmo" | "amc" | null;
  fiscal?: [year: number, period: string];
  estimate: number | null;
  actual: number | null;
  revenueEstimate?: Stated;
  revenueActual?: Stated;
};

/** `change` over `base`'s magnitude, as `hub::derived::surprise` states it: percent to 4 places, null on a zero base. */
const surprise = (actual: number, base: number) => ({ change: (actual - base).toFixed(10), pct: base === 0 ? null : (((actual - base) / Math.abs(base)) * 100).toFixed(4) });

/** A scene's `get/earnings` rows on the kernel's columns, served by Yahoo, the report instant its date's close and the
 *  surprises as the kernel derives them (`hub::derived::surprise`): EPS where both figures are, revenue only where one
 *  provider states both; served as `{rows}`. */
export function earningsAnswer(quarters: Quarter[]): { rows: Record<string, unknown>[] } {
  return {
    rows: quarters.map(({ symbol, name, primary, date, timing = "amc", fiscal, estimate, actual, revenueEstimate, revenueActual }) => {
      const eps = estimate !== null && actual !== null && estimate !== 0 ? surprise(actual, estimate) : null;
      const revenue = revenueEstimate && revenueActual && revenueEstimate.by === revenueActual.by && revenueEstimate.value !== 0 ? surprise(revenueActual.value, revenueEstimate.value) : null;
      return {
        symbol,
        knowable_utc: Date.parse(`${date}T${timing === "bmo" ? "12:00" : "21:00"}:00Z`) / 1000,
        report_date: date,
        timing,
        fiscal_year: fiscal?.[0] ?? null,
        fiscal_period: fiscal?.[1] ?? null,
        eps_estimate: estimate,
        eps_actual: actual,
        eps_surprise: eps?.change ?? null,
        eps_surprise_pct: eps?.pct ?? null,
        revenue_estimate: revenueEstimate?.value ?? null,
        revenue_actual: revenueActual?.value ?? null,
        revenue_surprise: revenue?.change ?? null,
        revenue_surprise_pct: revenue?.pct ?? null,
        provider: "yahoo",
        revenue_estimate_provider: revenueEstimate?.by ?? null,
        revenue_actual_provider: revenueActual?.by ?? null,
        name: name ?? null,
        primary: primary ?? null,
      };
    }),
  };
}

/** `quarters` as the kernel's `get/earnings` Arrow, for a test to decode as the window does. */
export const earningsArrow = (quarters: Quarter[]) => rowsArrow({ schema: EARNINGS })(earningsAnswer(quarters));

/** `get/economic`'s columns, `taji_brokerage::reference` `economic`: the kernel's own schema. */
const ECONOMIC: Column[] = [
  ["event", "Utf8", false],
  ["knowable_utc", "Int64", false],
  ["release", "Utf8", true],
  ["release_id", "Int64", true],
  ["name", "Utf8", true],
  ["title", "Utf8", false],
  ["country", "Utf8", true],
  ["date", "Date32", true],
  ["time_utc", "Int64", true],
  ["period", "Date32", true],
  ["actual", "Decimal128(38, 10)", true],
  ["estimate", "Decimal128(38, 10)", true],
  ["prior", "Decimal128(38, 10)", true],
  ["prior_revised_from", "Decimal128(38, 10)", true],
  ["unit", "Utf8", true],
  ["decimals", "Int64", true],
  ["series", "Utf8", true],
  ["transform", "Utf8", true],
  ["headline", "Boolean", true],
  ["values", "Utf8", true],
  ["verdict", "Utf8", true],
];

/** A scene's `get/economic` rows, each knowable at its time, else its date's noon UTC, in that order as the kernel's,
 *  as `{rows}` with the page's `providers` (`yahoo` alone keyless). */
export function economicAnswer(rows: Record<string, unknown>[], providers: string[]): { rows: Record<string, unknown>[]; providers: string[] } {
  const known = rows.map((row) => ({ knowable_utc: (row.time_utc as number | undefined) ?? Date.parse(`${row.date as string}T12:00:00Z`) / 1000, ...row }));
  return { rows: known.sort((a, b) => a.knowable_utc - b.knowable_utc), providers };
}

/** `get/filings`' columns, `taji_brokerage::reference` `filings`: the kernel's own schema. */
const FILINGS: Column[] = [
  ["accession", "Utf8", false],
  ["cik", "Utf8", false],
  ["company", "Utf8", true],
  ["symbols", "List(Utf8)", false],
  ["knowable_utc", "Int64", false],
  ["filed", "Date32", true],
  ["period", "Date32", true],
  ["form", "Utf8", false],
  ["title", "Utf8", true],
  ["items", "List(Utf8)", false],
  ["flags", "List(Utf8)", false],
  ["url", "Utf8", true],
  ["event_kind", "Utf8", true],
  ["event_title", "Utf8", true],
  ["event_id", "Utf8", true],
  ["snippet_before", "Utf8", true],
  ["snippet_hit", "Utf8", true],
  ["snippet_after", "Utf8", true],
];

/** `get/filing_sections`' columns, `taji_brokerage::reference` `filing_sections`: the kernel's own schema. */
const FILING_SECTIONS: Column[] = [
  ["accession", "Utf8", false],
  ["knowable_utc", "Int64", false],
  ["id", "Utf8", false],
  ["title", "Utf8", false],
  ["level", "Int64", true],
  ["text", "Utf8", true],
  ["added", "List(Utf8)", false],
  ["removed", "List(Utf8)", false],
  ["prior_accession", "Utf8", true],
  ["prior_filed", "Date32", true],
];

/** `get/ipos`' columns, `taji_brokerage::reference` `ipos`: the kernel's own schema. */
const IPOS: Column[] = [
  ["symbol", "Utf8", false],
  ["item", "Utf8", false],
  ["knowable_utc", "Int64", false],
  ["company", "Utf8", true],
  ["exchange", "Utf8", true],
  ["status", "Utf8", true],
  ["filed_date", "Date32", true],
  ["amended_date", "Date32", true],
  ["listing_date", "Date32", true],
  ["price_low", "Decimal128(38, 10)", true],
  ["price_high", "Decimal128(38, 10)", true],
  ["offer_price", "Decimal128(38, 10)", true],
  ["shares", "Decimal128(38, 10)", true],
  ["currency", "Utf8", true],
];

/** `get/holdings`' columns, `taji_brokerage::reference` `holdings`: the kernel's own schema. */
const HOLDINGS: Column[] = [
  ["accession", "Utf8", false],
  ["filer_cik", "Utf8", false],
  ["filer_name", "Utf8", true],
  ["quarter", "Date32", true],
  ["knowable_utc", "Int64", false],
  ["filed", "Date32", true],
  ["symbol", "Utf8", true],
  ["item", "Utf8", true],
  ["cusip", "Utf8", false],
  ["issuer", "Utf8", true],
  ["class_title", "Utf8", true],
  ["put_call", "Utf8", true],
  ["principal", "Boolean", true],
  ["shares", "Decimal128(38, 10)", true],
  ["value", "Decimal128(38, 10)", true],
  ["change_shares", "Decimal128(38, 10)", true],
  ["change_pct", "Decimal128(38, 10)", true],
  ["status", "Utf8", true],
  ["pct_of_portfolio", "Decimal128(38, 10)", true],
  ["pct_of_shares_out", "Decimal128(38, 10)", true],
];

/** `get/ownership_stakes`' columns, `taji_brokerage::reference` `ownership_stakes`: the kernel's own schema. */
const OWNERSHIP_STAKES: Column[] = [
  ["accession", "Utf8", false],
  ["issuer_cik", "Utf8", false],
  ["issuer_name", "Utf8", true],
  ["cusip", "Utf8", true],
  ["symbol", "Utf8", true],
  ["item", "Utf8", true],
  ["knowable_utc", "Int64", false],
  ["filed", "Date32", true],
  ["form", "Utf8", false],
  ["filer_name", "Utf8", false],
  ["filer_cik", "Utf8", true],
  ["event_date", "Date32", true],
  ["shares", "Decimal128(38, 10)", true],
  ["pct_of_class", "Decimal128(38, 10)", true],
  ["active", "Boolean", true],
  ["purpose", "Utf8", true],
  ["amends", "Utf8", true],
  ["amendment_number", "Int64", true],
  ["url", "Utf8", true],
];

/** `get/insider_trades`' columns, `taji_brokerage::reference` `insider_trades`: the kernel's own schema. */
const INSIDER_TRADES: Column[] = [
  ["accession", "Utf8", false],
  ["line", "Int64", false],
  ["issuer_cik", "Utf8", false],
  ["issuer_name", "Utf8", true],
  ["symbol", "Utf8", true],
  ["item", "Utf8", true],
  ["knowable_utc", "Int64", false],
  ["filed", "Date32", true],
  ["form", "Utf8", false],
  ["insider_name", "Utf8", false],
  ["insider_cik", "Utf8", true],
  ["insider_role", "Utf8", true],
  ["director", "Boolean", true],
  ["officer", "Boolean", true],
  ["ten_percent", "Boolean", true],
  ["date", "Date32", true],
  ["code", "Utf8", false],
  ["kind", "Utf8", true],
  ["security", "Utf8", true],
  ["derivative", "Boolean", true],
  ["shares", "Decimal128(38, 10)", true],
  ["price", "Decimal128(38, 10)", true],
  ["value", "Decimal128(38, 10)", true],
  ["owned_after", "Decimal128(38, 10)", true],
  ["direct", "Boolean", true],
  ["plan_10b5_1", "Boolean", true],
  ["pct_holdings_change", "Decimal128(38, 10)", true],
  ["return_since", "Decimal128(38, 10)", true],
  ["cluster", "Boolean", true],
  ["url", "Utf8", true],
];

/** `get/executive_comp`'s columns, `taji_brokerage::reference` `executive_comp`: the kernel's own schema. */
const EXECUTIVE_COMP: Column[] = [
  ["accession", "Utf8", false],
  ["symbol", "Utf8", false],
  ["item", "Utf8", false],
  ["knowable_utc", "Int64", false],
  ["filed", "Date32", true],
  ["year", "Int64", true],
  ["name", "Utf8", false],
  ["title", "Utf8", true],
  ...(["salary", "bonus", "stock_awards", "option_awards", "non_equity", "other", "total"] as const).map((name): Column => [name, "Decimal128(38, 10)", true]),
];

/** `get/estimates`' columns, `taji_brokerage::reference` `estimates`: the kernel's own schema. */
const ESTIMATES: Column[] = [
  ["symbol", "Utf8", false],
  ["item", "Utf8", false],
  ["knowable_utc", "Int64", false],
  ["period", "Utf8", false],
  ["period_end_date", "Date32", false],
  ["fiscal_year", "Int64", true],
  ["fiscal_quarter", "Int64", true],
  ["line", "Utf8", false],
  ...(["low", "mean", "high"] as const).map((name): Column => [name, "Decimal128(38, 10)", true]),
  ["analysts", "Int64", true],
  ["unit", "Utf8", true],
  ["provider", "Utf8", true],
];

/** `get/ratings`' columns, `taji_brokerage::reference` `ratings`: the kernel's own schema. */
const RATINGS: Column[] = [
  ["symbol", "Utf8", false],
  ["item", "Utf8", false],
  ["knowable_utc", "Int64", false],
  ["date", "Date32", true],
  ["firm", "Utf8", false],
  ...(["analyst", "action", "grade_from", "grade_to"] as const).map((name): Column => [name, "Utf8", true]),
  ...(["target_from", "target_to", "price_then"] as const).map((name): Column => [name, "Decimal128(38, 10)", true]),
  ["url", "Utf8", true],
  ["provider", "Utf8", true],
];

/** `get/transcripts`' columns, `taji_brokerage::reference` `transcripts`: the kernel's own schema. */
const TRANSCRIPTS: Column[] = [
  ["symbol", "Utf8", false],
  ["item", "Utf8", false],
  ["knowable_utc", "Int64", false],
  ["fiscal_year", "Int64", true],
  ["fiscal_quarter", "Int64", true],
  ["date", "Date32", true],
  ["turn", "Int64", true],
  ...(["speaker", "text", "provider"] as const).map((name): Column => [name, "Utf8", true]),
];

export const ROW_ARROWS = {
  "get/depth": rowsArrow(depth),
  "get/trades": rowsArrow(trades),
  "get/status": rowsArrow(status),
  "get/news": rowsArrow(news),
  "get/corporate_actions": rowsArrow(corporateActions),
  "get/screener": rowsArrow(screener),
  "get/filings": rowsArrow({ schema: FILINGS }),
  "get/filing_sections": rowsArrow({ schema: FILING_SECTIONS }),
  "get/insider_trades": rowsArrow({ schema: INSIDER_TRADES }),
  "get/executive_comp": rowsArrow({ schema: EXECUTIVE_COMP }),
  "get/holdings": rowsArrow({ schema: HOLDINGS }),
  "get/ownership_stakes": rowsArrow({ schema: OWNERSHIP_STAKES }),
  "get/estimates": rowsArrow({ schema: ESTIMATES }),
  "get/ratings": rowsArrow({ schema: RATINGS }),
  "get/transcripts": rowsArrow({ schema: TRANSCRIPTS }),
};

const ENCODERS: Record<string, (answer: never, query: URLSearchParams) => Uint8Array> = {
  "get/bars": barsArrow,
  "get/quotes": quotesArrow,
  "get/chains": chainsArrow,
  "get/search": rowsArrow(search),
  "get/details": rowsArrow(details),
  "get/instrument": rowsArrow(instrument),
  "get/fundamentals": rowsArrow(fundamentals),
  "get/earnings": rowsArrow({ schema: EARNINGS }),
  "get/economic": rowsArrow({ schema: ECONOMIC }),
  "get/ipos": rowsArrow({ schema: IPOS }),
  ...ROW_ARROWS,
};

/** `answer` at `at` as the kernel's 200 Arrow answer, or null where `at` is no Arrow product. */
export function dataAnswer(at: string, answer: unknown, query: URLSearchParams): Response | null {
  const encode = ENCODERS[at];
  // A search naming no text lists, in JSON.
  if (!encode || (at === "get/search" && !query.has("search"))) return null;
  return new Response(encode(answer as never, query) as Uint8Array<ArrayBuffer>, { status: 200, headers: { "content-type": ARROW } });
}
