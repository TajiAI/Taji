// Decision 8's window half: each core pane, mounted alone under the fake `/ws/market`, opens only catalog products its row names in `needs` or `uses`.
import { quiet, registerDom } from "@taji/kit/test/dom";
import { expect, test } from "bun:test";
import { globSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { fixture } from "@taji/plugin/test";

registerDom("http://localhost/app/");
const CHART = "desk/d/chart/2";
const reads: Record<string, unknown> = {
  ui: { stage: "paper" },
  link: fixture("wire/link-linked.json"),
  "desk/d/watchlist": fixture("wire/desk-watchlist.json"),
  "desk/d/layout": { layout: { kind: "tree", value: { stack: { panes: [2], active: 2 } } }, popup: null, chart_pane_id: 2, sync: { symbol: false, interval: false, crosshair: false }, panes: [{ paneId: 2, kind: "chart", symbol: "equity:AAPL", timeframe: "5m" }] },
  [`${CHART}/view`]: { symbol: "equity:AAPL", timeframe: "5m" },
  "trading/taji_sim/ticket": { staged: true, rev: "r1", header: "AAPL · Buy limit", class: "Equity", prices: { entry: "185.00", pairs: [], next_pair_qty: "100", defaults: null, funds_pct: null }, order_type: "limit", trail: null, route: { account: "taji_sim", alias: "sim", live: false, rule: "auto", why: "", fee: null }, stats: [], disposition: { chip: "CLEAR", tone: "ok", note: "" }, drops: null, notice: null, send: "Send", can_send: true },
  "trading/taji_sim/draft": { rev: "r1", symbol: "equity:AAPL", price: "185.00", spot: "185.22", qty: "100", side: "Buy", order_type: "limit", trail: null, pairs: [], risk_budget: null, notional: null, tif: "DAY", session: "regular" },
  "trading/book?stage=paper": { stage: "paper", since_utc: 0, accounts: [], positions: [{ symbol: "AAPL", item: "equity:AAPL", net: "100", legs: [{ account: "taji_sim", net: "100" }] }], placed: [], totals: { accounts: 1, positions: 1, equity: "1000", cash: "1000", day_pnl: "0", day_pct: "0", realized_today: "0", unrealized: "0", open_risk: null, capital_allocated_usd: "0", unstated: { equity: [], cash: [], day_pnl: [], open_risk: [], realized_today: [], unrealized: [] } } },
};
const fetched: string[] = [];
// A read the test does not seed stays pending; a verb answers.
globalThis.fetch = ((url: string) => {
  fetched.push(String(url));
  if (String(url).startsWith("/verb/")) return Promise.resolve(Response.json({}));
  const body = reads[String(url).replace("/read/", "")];
  return body === undefined ? new Promise<Response>(() => {}) : Promise.resolve(Response.json(body));
}) as unknown as typeof fetch;
Object.assign(globalThis, { ResizeObserverEntry: class {}, ResizeObserver: class { observe() {} unobserve() {} disconnect() {} } });
HTMLCanvasElement.prototype.getContext = (() => ({ font: "", measureText: (text: string) => ({ width: text.length * 7 }) })) as never;
window.matchMedia = ((media: string) => ({ media, matches: false, addEventListener() {}, removeEventListener() {} })) as unknown as typeof window.matchMedia;
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { barRows, install, live, sent } = await import("@taji/plugin/test");
const { panes, register } = await import("@taji/plugin/host");

// A URL's `pathname` is `/D:/…` on Windows, which no glob or import there resolves.
const files = globSync("plugins/*/ui/plugin.tsx", { cwd: fileURLToPath(new URL("../../..", import.meta.url)) });
const plugins = await Promise.all(files.map(async (file) => (await import(new URL(`../../../${file}`, import.meta.url).href)).default));
register([(await import("./builtin")).default, ...plugins]);

/** A core pane's row is one no plugin owns. */
type Row = { id: string; kind: string; plugin?: string; needs: { product: string }[]; uses: { product: string }[] };
const catalog = fixture<{ rows: Row[] }>("wire/catalog.json").rows;
const rows = catalog.filter((row) => row.kind === "pane" && row.plugin === undefined);
// `positions` (account state) and `indicators` (kernel compute) are streams on the socket but no data product, so they are not compared.
const products = new Set(catalog.filter((row) => row.kind === "product").map((row) => row.id));

const T0 = 1_791_878_400;
const bar = (i: number) => ({ symbol: "AAPL", timeframe: "5m", t: T0 + 300 * i, o: 185, h: 186, l: 184.5, c: 185.5, v: 10, closed: true });
const props = { deskId: "d", chart: CHART, place: "d/2", paneId: 2, active: true, maximized: false, onMaximize: null, linked: false };
/** The Positions and orders pane reads the book and each account's lists only with no symbol charted to scope it to. */
const charted: Record<string, string | null> = { book: null };

/** Answers each bars stream not yet answered with history, as a kernel would, so a pane gated on loaded bars goes on. */
const history = (answered: Set<string>) =>
  act(async () => {
    for (const ask of sent.filter((one) => one.type === "stream" && one.product === "bars" && !answered.has(one.id))) {
      answered.add(ask.id);
      live().frame({ type: "rows", id: ask.id, history: true, load: true }, barRows(Array.from({ length: 8 }, (_, i) => bar(i))));
    }
  });

/** Until every bars stream is answered and a pane's asks and reads stop growing. */
async function settled(answered: Set<string>): Promise<void> {
  const unanswered = () => sent.some((one) => one.type === "stream" && one.product === "bars" && !answered.has(one.id));
  do {
    await history(answered);
    await quiet(() => `${sent.length}/${fetched.length}`);
  } while (unanswered());
}

const opened = new Set<string>();
for (const row of rows) {
  test(`${row.id} opens only products its row names`, async () => {
    install();
    sent.length = 0;
    fetched.length = 0;
    const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
    const root = createRoot(document.body.appendChild(document.createElement("div")));
    const Body = panes().find((pane) => pane.kind === row.id)!.Body;
    await act(async () => root.render(<QueryClientProvider client={client}><Body {...props} chart={row.id in charted ? charted[row.id]! : CHART} /></QueryClientProvider>));
    await settled(new Set());
    await act(async () => root.unmount());
    const read = [...new Set(sent.filter((ask) => ask.type === "get" || ask.type === "stream").map((ask) => ask.product!))].sort();
    for (const product of read) opened.add(product);
    const named = new Set([...row.needs, ...row.uses].map((need) => need.product));
    expect([row.id, read.filter((product) => products.has(product) && !named.has(product))]).toEqual([row.id, []]);
  }, 60_000);
}

test("the harness sees the streams and reads panes open", () => {
  expect([...opened]).toEqual(expect.arrayContaining(["bars", "quotes", "depth"]));
});
