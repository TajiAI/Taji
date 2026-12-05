// The fake kernel's `trading/book` and its `trades`, `orders` and `fills` lists where a scene states none: built off the
// scene's link rows and each row's own nodes as the kernel builds them on ask (`wire/mod.rs`'s `trading/book` line), in
// its shapes, held to `trading-book.json`'s keys by `tradingBook.test.ts`. Sums are the wire's decimals summed exactly
// (`sum`); a ratio, a share and an average are floats to 12 significant digits: the fake kernel's arithmetic, not the
// kernel's decimals. A scene that needs the kernel's own figures states the node (`trading/book?stage=live`).
import { spell, type KernelInstrument } from "@taji/kit/chart/instrument";
import { sum } from "@taji/kit/book/rows";
import { itemized } from "./items";

/** A node of the scene's as the fake kernel answers it, the query in the path (`trading/<acct>/orders?working=1`). */
type Read = (path: string) => unknown;
type Json = Record<string, unknown>;
export type Answer = { status: number; body: unknown };

const STAGES = ["live", "paper"];
const text = (x: number) => String(Number(x.toPrecision(12)));
const isObject = (v: unknown): v is Json => typeof v === "object" && v !== null && !Array.isArray(v);
const rowsOf = (node: unknown): Json[] => (Array.isArray(node) ? node : isObject(node) && Array.isArray(node.rows) ? node.rows : []) as Json[];
const str = (v: unknown): string | null => (typeof v === "string" ? v : null);
/** A sum at full precision, its padded zeros dropped, as the kernel's decimals `normalize`. */
const normal = (t: string | null) => (t !== null && t.includes(".") ? t.replace(/\.?0+$/, "") : t);
/** Every figure stated, summed exactly; null where any is missing. */
const all = (texts: (string | null)[]): string | null => (texts.length === 0 ? "0" : normal(sum(texts)));
/** The figures stated, summed exactly, and the handles that state none; null where none does. */
function stated<T>(rows: T[], get: (row: T) => string | null, id: (row: T) => string): { total: string | null; left: string[] } {
  const some = rows.filter((row) => get(row) !== null);
  return { total: some.length ? normal(sum(some.map(get))) : null, left: rows.filter((row) => get(row) === null).map(id) };
}
const LIVENESS = ["live", "delayed", "stale"];
const stalest = (marks: (string | null)[]) => marks.reduce<string | null>((worst, one) => (one !== null && (worst === null || LIVENESS.indexOf(one) > LIVENESS.indexOf(worst)) ? one : worst), null);
/** An instrument as an item (`{Equity: {symbol}}` → `equity:AAPL`). */
const itemOfInstrument = (instrument: unknown) => {
  const [key] = isObject(instrument) ? Object.keys(instrument) : [];
  return key ? `${key.replace(/(?<=[a-z])(?=[A-Z])/g, "_").toLowerCase()}:${spell(instrument as KernelInstrument)}` : null;
};
/** `item` names a row's item, or the `symbol` a venue-held row carries, as the kernel's `wanted` (`wire/book.rs`) matches:
 *  never an item's bare text, which no row of Taji's own carries. */
const names = (asked: string | null, item: string | null, symbol?: unknown) => asked === null || item === asked || symbol === asked;
/** Who placed a row: its `owner`, else the venue. A scene row older than the field names none: the fake reads one of Taji's
 *  as the user's own, a venue-held one as the venue's. */
const ownerOf = (row: Json): string | null => (row.owner !== undefined ? str(row.owner) : row.venue_held === true || row.source === "Venue" ? null : "human");
const placedBy = (owner: string | null) => owner ?? "venue";
const groupOf = (placed: string) => (placed.startsWith("seat:") ? placed : placed === "venue" ? "venue" : "manual");

type LinkRow = Json & { id: string; live: boolean; bound: boolean };
type Leg = {
  account: string;
  net: string;
  basis: string | null;
  mark: string | null;
  unrealized: string | null;
  day_pnl: string | null;
  pct: string | null;
  liveness: string | null;
  realized_today: string | null;
  stopped: string;
  stops: unknown[];
  desk_id: string | null;
  owner: string | null;
  placed_by: string;
  venue_held: boolean;
  unconfirmed: boolean;
  as_of: string | null;
};
type Account = Json & { positions?: Json[]; money?: Json | null; day?: Json | null; margin?: Json | null };

/** The book of `stage` (`ui.stage` where the ask names none), or one of its lists; undefined for any other path. */
export function bookRead(at: string, words: URLSearchParams, uiStage: string | null, read: Read): Answer | undefined {
  const asked = /^trading\/book(?:\/(trades|orders|fills))?$/.exec(at);
  if (!asked) return undefined;
  const stage = words.get("stage") ?? uiStage ?? "paper";
  if (!STAGES.includes(stage)) return { status: 400, body: { error: "bad_ask", reason: "stage is live or paper" } };
  const link = read("link") as { accounts?: LinkRow[] } | undefined;
  const rows = (link?.accounts ?? []).filter((row) => row.live === (stage === "live"));
  const books = rows.map((row) => ({ row, node: row.bound ? (read(`trading/${row.id}/account`) as Account | undefined) : undefined }));
  const since = books.map(({ node }) => node?.day?.since_utc).find((one) => typeof one === "number") ?? 0;
  const bound = books.filter(({ node }) => isObject(node));
  const account = words.get("account");
  const item = words.get("item");
  const mine = bound.filter(({ row }) => account === null || row.id === account);
  const at_ = (key: string) => (words.has(key) ? Number(words.get(key)) : null);
  const [from, to] = [at_("from"), at_("to")];
  if (asked[1] === "trades") {
    const limit = words.has("limit") ? Number(words.get("limit")) : 500;
    const trades = mine
      .flatMap(({ row }) =>
        rowsOf(read(`trading/${row.id}/trades`)).map((trip): Json => {
          const owner = ownerOf(trip);
          return { ...trip, account: row.id, item: itemOfInstrument(trip.instrument), owner, placed_by: placedBy(owner) };
        }),
      )
      .filter((trip) => names(item, str(trip.item)) && (from === null || Number(trip.last_at) >= from) && (to === null || Number(trip.last_at) <= to))
      .sort((a, b) => Number(b.last_at) - Number(a.last_at));
    return { status: 200, body: { rows: trades.slice(0, limit), rows_total: trades.length } };
  }
  if (asked[1] === "orders") {
    const orders = mine.flatMap(({ row }) => {
      const working = read(`trading/${row.id}/orders?working=1`) ?? read(`trading/${row.id}/orders`);
      return rowsOf(working).map((one) => ({ ...one, account: row.id }));
    });
    const itemOf = (one: Json) => {
      const kind = (one.intent as { kind?: Record<string, { instrument?: unknown }> } | undefined)?.kind;
      return str(one.item) ?? itemOfInstrument(kind ? Object.values(kind)[0]?.instrument : undefined) ?? (typeof one.symbol === "string" ? itemized(one.symbol) : null);
    };
    const shown = orders.filter((one) => names(item, itemOf(one), (one as Json).symbol));
    return { status: 200, body: { rows: shown, rows_total: shown.length } };
  }
  if (asked[1] === "fills") {
    const fills = mine
      .flatMap(({ row }) => rowsOf(read(`trading/${row.id}/fills`)).map((fill): Json => ({ ...fill, account: row.id, item: str(fill.item) ?? itemOfInstrument(fill.instrument), owner: ownerOf(fill) })))
      .filter((fill) => names(item, str(fill.item)) && Number(fill.at) >= (from ?? since) && (to === null || Number(fill.at) <= to))
      .sort((a, b) => Number(a.at) - Number(b.at));
    return { status: 200, body: fills };
  }

  /** What `row`'s fills on `item` booked since the day began: "0" with none. */
  const realizedOn = (id: string, on: string) => {
    const booked = rowsOf(read(`trading/${id}/fills`)).filter((fill) => Number(fill.at) >= since && (str(fill.item) ?? itemOfInstrument(fill.instrument)) === on && fill.realized != null);
    return booked.length ? normal(sum(booked.map((fill) => str(fill.realized)))) : "0";
  };
  // The merged positions, one per item, each leg in link order.
  const legs = new Map<string, { symbol: string; legs: Leg[] }>();
  for (const { row, node } of bound) {
    for (const p of node!.positions ?? []) {
      const on = str(p.item) ?? itemized(String(p.symbol));
      const owner = ownerOf(p);
      const leg: Leg = {
        account: row.id,
        net: String(p.net),
        basis: str(p.basis),
        mark: str(p.mark),
        unrealized: str(p.unrealized),
        day_pnl: str(p.day_pnl),
        pct: str(p.pct),
        liveness: str(p.liveness),
        realized_today: realizedOn(row.id, on),
        stopped: str(p.stopped) ?? "0",
        stops: Array.isArray(p.stops) ? (p.stops as unknown[]) : [],
        desk_id: str(p.desk_id),
        owner,
        placed_by: placedBy(owner),
        venue_held: p.venue_held === true,
        unconfirmed: p.unconfirmed === true,
        as_of: str(p.as_of),
      };
      const one = legs.get(on) ?? { symbol: String(p.symbol), legs: [] };
      one.legs.push(leg);
      legs.set(on, one);
    }
  }
  const positions = [...legs.entries()]
    .map(([on, { symbol, legs: these }]) => {
      const nets = these.map((leg) => Number(leg.net));
      const net = normal(sum(these.map((leg) => leg.net))) ?? "0";
      const oneSide = nets.every((n) => n > 0) || nets.every((n) => n < 0);
      const priced = these.every((leg) => leg.basis !== null);
      const basis = oneSide && priced ? text(these.reduce((acc, leg) => acc + Number(leg.net) * Number(leg.basis), 0) / Number(net)) : null;
      const fresh = these.find((leg) => leg.liveness === "live") ?? these[0]!;
      return {
        item: on,
        symbol,
        net,
        basis,
        mark: fresh.mark,
        as_of: fresh.as_of,
        liveness: stalest(these.map((leg) => leg.liveness)) === null ? null : (fresh.liveness),
        unrealized: all(these.map((leg) => leg.unrealized)),
        day_pnl: all(these.map((leg) => leg.day_pnl)),
        realized_today: all(these.map((leg) => leg.realized_today)),
        stopped: normal(sum(these.map((leg) => leg.stopped))) ?? "0",
        gross: normal(sum(these.map((leg) => leg.net.replace(/^-/, "")))) ?? "0",
        accounts: these.length,
        legs: these.map(({ as_of: _, ...leg }) => leg),
      };
    })
    .sort((a, b) => a.symbol.localeCompare(b.symbol));

  // Who placed it: each seat, then the user and their agents, then the venue.
  type Group = { by: string; desk_id: string | null; legs: (Omit<Leg, "as_of"> & { item: string; symbol: string })[] };
  const groups = new Map<string, Group>();
  for (const p of positions)
    for (const leg of p.legs) {
      const by = groupOf(leg.placed_by);
      const group: Group = groups.get(by) ?? { by, desk_id: by.startsWith("seat:") ? leg.desk_id : null, legs: [] };
      group.legs.push({ ...leg, item: p.item, symbol: p.symbol });
      groups.set(by, group);
    }
  const rank = (by: string) => (by.startsWith("seat:") ? 0 : by === "manual" ? 1 : 2);
  const placed = [...groups.values()]
    .sort((a, b) => rank(a.by) - rank(b.by))
    .map((group) => ({
      by: group.by,
      desk_id: group.desk_id,
      legs: group.legs.map((leg) => ({ item: leg.item, symbol: leg.symbol, account: leg.account, net: leg.net })),
      unrealized: all(group.legs.map((leg) => leg.unrealized)),
      realized_today: all(group.legs.map((leg) => leg.realized_today)),
    }));

  // Each row and its book; a row with none here states every figure null.
  const equity = stated(books, ({ node }) => str(node?.money?.equity), ({ row }) => row.id);
  const accounts = books.map(({ row, node }) => {
    const money = node?.money ?? null;
    const own = str(money?.equity);
    const margin = (node?.margin ?? null) as Json | null;
    const day = isObject(node?.day) ? node!.day : null;
    return {
      ...Object.fromEntries(["id", "brokerage", "live", "alias", "tail", "kind", "arm", "state", "bound", "reason", "classes", "approved", "allocated_usd"].map((key) => [key, row[key] ?? null])),
      equity: own,
      cash: str(money?.cash),
      buying_power: str(money?.buying_power),
      margin,
      margin_used_pct: margin && str(margin.used) && own ? text((Number(margin.used) / Number(own)) * 100) : null,
      day: day ? { pnl: str(day.pnl), pct: str(day.pct), realized: str(day.realized), unpriced: typeof day.unpriced === "number" ? day.unpriced : null } : null,
      open_risk: str(node?.open_risk),
      positions: node ? (node.positions ?? []).length : null,
      share_pct: own && equity.total && Number(equity.total) !== 0 ? (Math.round((Number(own) / Number(equity.total)) * 10_000) / 100).toFixed(2) : null,
      liveness: node ? stalest((node.positions ?? []).map((p) => str(p.liveness))) : null,
      as_of: str(node?.as_of),
      refresh_failed: (node?.refresh_failed ?? null) as unknown,
    };
  });
  const day = (get: (d: Json) => unknown) => stated(books, ({ node }) => (isObject(node?.day) ? str(get(node!.day)) : null), ({ row }) => row.id);
  const cash = stated(books, ({ node }) => str(node?.money?.cash), ({ row }) => row.id);
  const pnl = day((d) => d.pnl);
  const realized = day((d) => d.realized);
  const risk = stated(books, ({ node }) => str(node?.open_risk), ({ row }) => row.id);
  const held = bound.filter(({ node }) => (node!.positions ?? []).length > 0);
  const unrealized = stated(held, ({ node }) => all((node!.positions ?? []).map((p) => str(p.unrealized))), ({ row }) => row.id);
  const both = bound.filter(({ node }) => str(node!.money?.equity) !== null && isObject(node!.day) && str(node!.day.pnl) !== null);
  const started = both.reduce((acc, { node }) => acc + Number(node!.money!.equity) - Number(node!.day!.pnl), 0);
  const allocated = rows.map((row) => str(row.allocated_usd)).filter((one) => one !== null);
  return {
    status: 200,
    body: {
      stage,
      since_utc: since,
      accounts,
      totals: {
        accounts: rows.length,
        positions: positions.length,
        equity: equity.total,
        cash: cash.total,
        day_pnl: pnl.total,
        day_pct: both.length && started !== 0 ? (Math.round((both.reduce((acc, { node }) => acc + Number(node!.day!.pnl), 0) / started) * 10_000) / 100).toFixed(2) : null,
        realized_today: realized.total,
        unrealized: held.length ? unrealized.total : bound.length ? "0" : null,
        open_risk: risk.total,
        capital_allocated_usd: allocated.length ? normal(sum(allocated)) : null,
        unstated: { equity: equity.left, cash: cash.left, day_pnl: pnl.left, open_risk: risk.left, realized_today: realized.left, unrealized: unrealized.left },
      },
      positions,
      placed,
    },
  };
}
