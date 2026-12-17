import { expect, test } from "bun:test";
import { LIVE_BOOK, LIVE_FILLS, LIVE_TRADES, liveNodes, liveRows, IBKR, SCHWAB } from "./liveBook";
import { bookRead } from "./tradingBook";

type Json = Record<string, unknown>;
const isObject = (v: unknown): v is Json => typeof v === "object" && v !== null && !Array.isArray(v);

/** `mock`'s keys against the kernel's at every depth the kernel's fills: an array's rows against its first. */
function sameKeys(mock: unknown, wire: unknown, at: string) {
  if (Array.isArray(mock) && Array.isArray(wire)) {
    if (wire.length > 0) mock.forEach((one, i) => sameKeys(one, wire[0], `${at}[${i}]`));
    return;
  }
  // An instrument's variant is the row's own (`Equity`, `Future`).
  if (!isObject(mock) || !isObject(wire) || Object.keys(wire).length === 0 || at.endsWith(".instrument")) return;
  expect({ at, keys: Object.keys(mock).sort() }).toEqual({ at, keys: Object.keys(wire).sort() });
  for (const key of Object.keys(wire)) sameKeys(mock[key], wire[key], `${at}.${key}`);
}

const tree: Json = { ui: { stage: "live" }, link: { accounts: liveRows() }, ...liveNodes() };
const read = (path: string) => (path in tree ? tree[path] : tree[path.split("?")[0]!]);
const ask = (at: string, query = "") => bookRead(at, new URLSearchParams(query), "live", read)!;

test("the fake book over the kernel's inputs has the kernel's keys, and its figures where they are sums", () => {
  const got = ask("trading/book", "stage=live");
  expect(got.status).toBe(200);
  sameKeys(got.body, LIVE_BOOK, "book");
  const body = got.body as typeof LIVE_BOOK;
  expect(body.totals.equity).toBe(LIVE_BOOK.totals.equity);
  expect("buying_power" in body.totals).toBe(false);
  const amd = body.positions.find((row) => row.symbol === "AMD")!;
  expect([amd.net, amd.basis, amd.unrealized, amd.stopped, amd.accounts]).toEqual(["600", "100", "600", "400", 2]);
  expect(body.placed.map((one) => one.by)).toEqual(LIVE_BOOK.placed.map((one) => one.by));
});

test("the fake's lists: trades newest first with their account, the working orders and today's fills narrowed by item as the kernel narrows", () => {
  const trades = ask("trading/book/trades", "stage=live").body as { rows: Json[]; rows_total: number };
  sameKeys(trades, LIVE_TRADES, "trades");
  expect(trades.rows.map((row) => row.last_at)).toEqual([...trades.rows.map((row) => row.last_at)].sort((a, b) => Number(b) - Number(a)));
  const fills = ask("trading/book/fills", "stage=live&item=equity:AMD").body as Json[];
  sameKeys(fills, LIVE_FILLS, "fills");
  expect(fills.map((fill) => [fill.account, fill.side, fill.qty])).toEqual([
    [SCHWAB, "Buy", "500"],
    [SCHWAB, "Sell", "100"],
    [IBKR, "Buy", "200"],
  ]);
  const orders = ask("trading/book/orders", "stage=live&item=equity:AMD").body as { rows: Json[] };
  expect(orders.rows.map((row) => row.account)).toEqual([IBKR, SCHWAB]);
  // As the kernel's `wanted`: an item's bare text names only a row that carries it as its `symbol`, which none here does.
  expect((ask("trading/book/orders", "stage=live&item=AMD").body as { rows: Json[] }).rows).toEqual([]);
});

test("the fake book refuses a stage that is not live or paper, all among them, and holds no live row under paper", () => {
  for (const stage of ["sim", "all"]) expect(ask("trading/book", `stage=${stage}`)).toEqual({ status: 400, body: { error: "bad_ask", reason: "stage is live or paper" } });
  const paper = ask("trading/book", "stage=paper").body as typeof LIVE_BOOK;
  expect([paper.accounts.length, paper.positions.length, paper.totals.equity as string | null]).toEqual([0, 0, null]);
  expect(bookRead("trading/acct/account", new URLSearchParams(), "live", read)).toBe(undefined);
});
