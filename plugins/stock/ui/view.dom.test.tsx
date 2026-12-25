// The view pane over the kernel's reference specs: every part drawn off the reads its words name, a param set by posting the
// pane's whole props and put back, with the kernel's words, where it refuses, the four actions and no order placed, and
// Eject's post.
import { afterAll, beforeAll, beforeEach, expect, jest, setSystemTime, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { setProviders } from "@taji/kit/link/forms";
import { fakeTimers } from "@taji/kit/test/clock";
import { answered, mountIn, press, registerDom, until } from "@taji/kit/test/dom";
import type { RowsBody } from "@taji/plugin";
import type { ViewAction, ViewNode, ViewProps } from "./spec";
import { CONDOR, EARNINGS, GAMMA, HIGH, LIKE_THIS, REPORT, VALUATION } from "./view.fake";

registerDom();
const { act, createElement } = await import("react");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { useNode } = await import("@taji/plugin");
const { bindShell, dayQuotesArrow, fixture, install, live, PaneShown, queryClient, sent } = await import("@taji/plugin/test");
const { default: View, ViewTools } = await import("./View");
const { ejectViewToTsx } = await import("./eject");
const modules: Record<string, unknown> = { "@taji/plugin": await import("@taji/plugin"), "@taji/plugin/kit": await import("@taji/plugin/kit") };

globalThis.ResizeObserver = class {
  constructor(private seen: ResizeObserverCallback) {}
  observe() {
    this.seen([{ contentRect: { width: 400, height: 160 } } as ResizeObserverEntry], this as unknown as ResizeObserver);
  }
  unobserve() {}
  disconnect() {}
};

/** The clock the tests stand at: Mon, Sep 21 2026, 1:00 PM in New York. */
const NOW = 1_790_010_000;
const LAYOUT = "desk/d/layout";
const CHART = "desk/d/chart/1";
const posts: { path: string; body: Record<string, unknown> }[] = [];
const refusals = new Map<string, { status: number; body: unknown }>();
/** `/read/` routes by path, their query dropped, and those asked. */
const routes = new Map<string, unknown>();
const reads: string[] = [];
const notes: string[] = [];
const asked: unknown[] = [];
let composer = "drafted";
/** What the symbol search answers, in turn. */
const picks: string[] = [];
const real = globalThis.fetch;
beforeAll(() => {
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = String(input);
    if (url.startsWith("/verb/")) {
      const path = url.slice("/verb/".length);
      posts.push({ path, body: JSON.parse(String(init?.body)) });
      const refused = refusals.get(path);
      return refused ? Response.json(refused.body, { status: refused.status }) : Response.json({});
    }
    reads.push(url.slice("/read/".length));
    const body = routes.get(url.slice("/read/".length).split("?")[0]!);
    return body ? Response.json(body) : url === "/read/ui/settings" ? Response.json({}) : Response.json({ error: "not_found" }, { status: 404 });
  }) as typeof fetch;
  bindShell({ say: (note, refused) => notes.push(refused ? `refused: ${note}` : note), ask: (_, text, rows) => (asked.push([text, rows]), composer as "drafted"), pickSymbol: async () => picks.shift() ?? null });
});
afterAll(() => {
  globalThis.fetch = real;
  setSystemTime();
  setProviders([]);
});
beforeEach(() => {
  install();
  setSystemTime(NOW * 1000);
  setProviders([{ id: "yahoo", name: "Yahoo Finance" }, { id: "fred", name: "FRED" }, { id: "tradestation", name: "TradeStation" }]);
  for (const list of [posts, reads, notes, asked, sent, picks]) list.length = 0;
  composer = "drafted";
  refusals.clear();
  routes.clear();
  routes.set("options/payoff", { ...(fixture("wire/options-payoff.json") as object), underlying: "equity:SPY" });
  routes.set("options/surface", fixture("wire/options-surface.json"));
  queryClient.clear();
  node("ui", { display_tz: "America/New_York", stage: "paper" });
  node("link", { accounts: [{ id: "sim_1", alias: "Sim", brokerage: "sim", bound: true, live: false, state: "bound", classes: ["equity"] }] });
  node(`${CHART}/view`, { symbol: "equity:QRV" });
});

const node = (path: string, body: unknown) => queryClient.setQueryData(["read", path], body);
/** `product`'s answer to `words`: its rows, served by Yahoo, with what else its metadata states. */
const serve = (product: string, words: Record<string, string>, rows: Record<string, unknown>[], more: Partial<RowsBody> = {}) => {
  const query = new URLSearchParams(words).toString();
  node(`get/${product}${query && `?${query}`}`, { rows, provider: "yahoo", lapsed: null, lost: 0, ...more });
};
/** The refusal of the read last asked on the socket, but the quote a followed symbol's stream opens with. */
const refuse = (reason: string) => act(async () => live().frame({ type: "error", id: sent.findLast((one) => one.type === "get" && one.product !== "quotes")!.id, status: 422, error: { error: "bad_ask", reason } }));
const GAP = { fields: { gap_pct: { unit: "percent", doc: "The open over the prior close, less one." } } };
/** An implied move as the kernel derives it off a late chain, after the symbol's own settlement. */
const implied = (symbol: string, price: string) => [
  { symbol, ts_event: 1.7903e18, stat: "settlement", price: "181.5", provider: "yahoo", delayed: null, delay_s: null },
  { symbol, ts_event: 1.7904e18, stat: "implied_move", price, provider: "yahoo", delayed: true, delay_s: 900 },
];

function Host({ Body, answer, onParam }: { Body: typeof View; answer: boolean; onParam?: (name: string, value: unknown) => void }) {
  const layout = useNode<{ panes: { paneId: number; props: unknown }[]; answers: { pane_id: number; props: unknown }[] }>(LAYOUT).data;
  const props = answer ? layout?.answers[0]?.props : layout?.panes[0]?.props;
  return <Body deskId="d" chart={CHART} place="d/7" paneId={7} props={props} active maximized={false} onMaximize={null} onParam={onParam} linked={false} />;
}
/** The view drawn and its reads answered; `unread`, some never are. */
async function mount(props: ViewProps, { Body = View as typeof View, answer = false, unread = false, shown = true, provider = undefined as string | undefined, onParam = undefined as ((name: string, value: unknown) => void) | undefined } = {}) {
  node(LAYOUT, answer ? { panes: [], answers: [{ pane_id: 7, kind: "taji.view", props, provider }] } : { panes: [{ paneId: 7, kind: "taji.view", props, provider }], answers: [] });
  const host = await mountIn(
    <QueryClientProvider client={queryClient}>
      <PaneShown value={shown}>
        <Host Body={Body} answer={answer} onParam={onParam} />
      </PaneShown>
    </QueryClientProvider>,
  );
  if (!unread) await answered(queryClient);
  return host;
}
const root = (node: ViewNode): ViewProps => ({ root: node });
/** The stream of `item`'s quote, once asked. */
async function streamOf(item: string) {
  const asked = () => sent.findLast((one) => one.type === "stream" && one.symbols!.includes(item));
  await until(() => asked() !== undefined);
  return asked()!.id;
}
const gets = (product: string) => sent.filter((one) => one.type === "get" && one.product === product).length;
/** Why each part marked so is only the last known. */
const lapses = (host: HTMLElement) => [...host.querySelectorAll('[data-eid="view.off"]')].map((chip) => chip.getAttribute("data-tip"));
const eid = (host: HTMLElement, name: string) => host.querySelector<HTMLInputElement>(`[data-eid="${name}"]`)!;
const stat = (host: HTMLElement, label: string) => [...host.querySelectorAll(".vw-stat")].find((one) => one.querySelector("dt")!.textContent === label)!.querySelector(".vw-stat-v")!.textContent;
/** The line under each part that says whose it is. */
const whose = (host: HTMLElement) => [...host.querySelectorAll('[data-eid="view.by"]')].map((line) => line.textContent);
/** The paragraph that begins so. */
const said = (host: HTMLElement, start: string) => [...host.querySelectorAll("p")].map((p) => p.textContent!).find((text) => text.startsWith(start));
const curves = (host: HTMLElement) => [...host.querySelectorAll("path[aria-label]")].map((path) => path.getAttribute("aria-label"));
/** The control moved to `to` and let go. */
async function set(input: HTMLInputElement, to: number) {
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, String(to));
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
  await press(input, "Enter");
}
/** The day's quote of the one symbol streamed. */
async function quote(symbol: string, last: string, own: Record<string, string> = {}) {
  await until(() => sent.some((one) => one.type === "stream"));
  await tick(sent.findLast((one) => one.type === "stream")!.id, symbol, last, own);
}
async function tick(id: string, symbol: string, last: string, own: Record<string, string> = {}) {
  const day = { symbol, last, as_of: 1_790_000_000, prev_close: null, change: null, change_pct: null, session: "regular", session_change: null, session_change_pct: null, next: null, bid: null, ask: null, bid_size: null, ask_size: null, ...own } as const;
  await act(async () => live().frame({ type: "rows", id, history: false }, dayQuotesArrow([day as never])));
}
/** `body` on the tests' own clock, moved by `later`; what it left waiting there runs before the real one is back. */
async function clocked(body: (later: (ms: number) => Promise<void>) => Promise<void>) {
  const later = (ms: number) => act(async () => void jest.advanceTimersByTime(ms));
  fakeTimers(NOW * 1000);
  try {
    await body(later);
  } finally {
    await later(1);
    jest.useRealTimers();
    setSystemTime(NOW * 1000);
  }
}

test("UC1: a gamma desk's figure, streamed price, levels high to low and profile, each off its own read", async () => {
  serve("taji-gex.levels", { symbols: "index:$SPX" }, [{ net: 1 }, { net: "1840000000", call_wall: 6100, put_wall: 5900 }]);
  serve("taji-gex.strikes", { symbols: "index:$SPX" }, [{ price: [5900, 6000, 6100], puts: [3, 2, 1], calls: [1, 2, 3] }]);
  const host = await mount(GAMMA);
  await quote("$SPX", "6000.25");
  expect(stat(host, "Net GEX")).toBe("+$1.84B");
  expect(whose(host)).toEqual(["alpaca · 10:13 AM, Yahoo Finance"]);
  expect(host.querySelector(".tick")!.textContent).toBe("6,000.25");
  expect([...host.querySelectorAll('[data-eid="stock.levels.row"]')].map((row) => [...row.children].map((cell) => cell.textContent))).toEqual([
    ["Call wall", "+99.75", "6,100.00"],
    ["Put wall", "−100.25", "5,900.00"],
  ]);
  expect(host.querySelectorAll(".pf-row")).toHaveLength(3);
});

test("a price whose feed lapsed says so beside the last known figure, and no order starts from it", async () => {
  const host = await mount(root({ type: "card", title: "QRV", children: [{ type: "tick", value: { product: "quotes", words: { symbols: "equity:QRV" }, column: "last" } }], action: { type: "stage_draft", symbol: "equity:QRV", side: "buy" } }));
  await quote("QRV", "10.25");
  expect(eid(host, "view.off")).toBeNull();
  const id = sent.findLast((one) => one.type === "stream")!.id;
  await act(async () => live().frame({ type: "status", id, symbol: "equity:QRV", provider: "yahoo", liveness: "disconnected", error: "the feed closed" }));
  expect(host.querySelector(".tick")!.textContent).toBe("10.25");
  expect(eid(host, "view.off").getAttribute("data-tip")).toBe("the feed closed");
  await press(eid(host, "view.stage_draft"));
  expect(posts).toEqual([]);
});

test("a figure of a symbol nobody lists says so, never a wait with no end", async () => {
  const host = await mount(root({ type: "stat", label: "Last", format: "price", value: { product: "quotes", words: { symbols: "equity:ZLM" }, column: "last" } }));
  await until(() => sent.some((one) => one.type === "get" && one.product === "quotes"));
  await act(async () => live().frame({ type: "status", id: sent.findLast((one) => one.type === "stream")!.id, symbol: "equity:ZLM", provider: "yahoo", liveness: "live", delay_s: null }));
  await act(async () => live().frame({ type: "error", id: sent.findLast((one) => one.type === "get" && one.product === "quotes")!.id, status: 502, error: { error: "vendor", reason: "yahoo answered no quote for ZLM" } }));
  // The sentence reads who else serves it.
  await answered(queryClient);
  expect([...host.querySelectorAll(".unserved p")].map((line) => line.textContent)).toEqual(["Last could not be read", "Yahoo answered no quote for ZLM"]);
});

test("UC5: two names side by side, each its move, its gaps in bins and its smile", async () => {
  for (const symbols of ["equity:NVDA", "equity:AMD"]) {
    serve("statistics", { symbols, ...REPORT }, implied(symbols.slice(7), "0.075"));
    serve("taji.sessions", { symbols }, [-2, -1, 0, 1, 1.5, null].map((gap_pct) => ({ gap_pct })), GAP);
  }
  const host = await mount(EARNINGS);
  expect(host.querySelectorAll(".vw-grid article")).toHaveLength(2);
  expect(stat(host, "Implied move")).toBe("7.50%");
  expect(host.textContent).toContain("The open over the prior close, less one, 5 sessions");
  expect(host.querySelectorAll(".chart-tile")).toHaveLength(10);
  expect(host.textContent).toContain("Implied volatility by strike, Oct 23 · 15d");
  expect(curves(host)).toEqual(["Spot 501.25", "Oct 23 · 15d", "Spot 501.25", "Oct 23 · 15d"]);
  expect(reads).toContain("options/surface?symbols=equity%3ANVDA");
});

const DCF = { symbols: "equity:RKLB", growth: "12", margin: "20", discount: "9.5" };
const valued = () => {
  serve("mine.dcf", DCF, [{ fair: 40 }, { fair: "41.5", upside: 12.25 }]);
  serve("mine.dcf", { ...DCF, growth: "15" }, [{ fair: "52.5", upside: -3 }]);
};

test("UC6: a slider let go posts the pane's whole props with its param, and the figures are the new words'", async () => {
  valued();
  const host = await mount(VALUATION);
  expect([stat(host, "Fair value"), host.querySelector(".vw-stat-d")!.textContent, curves(host)]).toEqual(["41.5", "+12.25%", ["Fair"]]);
  await set(eid(host, "view.param.growth"), 15);
  await until(() => posts.length === 1);
  expect(posts).toEqual([{ path: `${LAYOUT}/set_props`, body: { pane: 7, props: { ...VALUATION, params: { ...VALUATION.params, growth: { ...VALUATION.params!.growth!, default: 15 } } } } }]);
  expect(stat(host, "Fair value")).toBe("52.5");
  await set(eid(host, "view.param.discount"), 8);
  await until(() => posts.length === 2);
  expect((posts[1]!.body.props as ViewProps).params).toMatchObject({ growth: { default: 15 }, discount: { default: 8 } });
});

test("a param the kernel refuses goes back, control and figures, and the view says why until the next is set", async () => {
  valued();
  refusals.set(`${LAYOUT}/set_props`, { status: 400, body: { error: "bad_props", reason: "15 is outside min and max" } });
  const host = await mount(VALUATION);
  await set(eid(host, "view.param.growth"), 15);
  await until(() => host.querySelector('.stv [role="alert"]')!.textContent !== "");
  await answered(queryClient);
  expect(host.querySelector('.stv [role="alert"]')!.textContent).toContain("15 is outside min and max");
  // The refused read is asked again, which this kernel does not answer: the patch alone was undone.
  expect(eid(host, "view.param.growth").value).toBe("12");
  expect(stat(host, "Fair value")).toBe("41.5");
  refusals.clear();
  await set(eid(host, "view.param.margin"), 25);
  await until(() => posts.length === 2);
  expect(host.querySelector('.stv [role="alert"]')!.textContent).toBe("");
});

test("two params set before either is drawn both stand", async () => {
  const host = await mount(CONDOR);
  await act(async () => {
    eid(host, "view.param.wide").click();
    eid(host, "view.set_param").click();
  });
  await until(() => posts.length === 2);
  expect((posts[1]!.body.props as ViewProps).params).toMatchObject({ wide: { default: true }, iv: { default: 0 } });
});

test("an answer's param is set on the answer, in no layout yet", async () => {
  valued();
  const host = await mount(VALUATION, { answer: true });
  await set(eid(host, "view.param.growth"), 15);
  await until(() => posts.length === 1);
  expect(stat(host, "Fair value")).toBe("52.5");
});

test("in a view still being written the controls set, posting nothing, and what acts past it is off", async () => {
  valued();
  listed();
  const set_: unknown[] = [];
  const onParam = (name: string, value: unknown) => set_.push([name, value]);
  const host = await mount({ ...VALUATION, root: { type: "stack", children: [VALUATION.root, LIKE_THIS.root] } }, { onParam });
  await set(eid(host, "view.param.growth"), 15);
  expect({ set_, posts }).toEqual({ set_: [["growth", 15]], posts: [] });
  const off = (one: Element) => one.closest("[inert]") !== null;
  expect(off(eid(host, "view.param.growth"))).toBe(false);
  const acts = [...host.querySelectorAll('[data-eid="view.set_symbol"],[data-eid="view.ask_draft"],[data-eid="view.stage_draft"],[data-eid="stock.view.eject_answer"],table')];
  expect(acts.length).toBeGreaterThan(4);
  expect(acts.filter((one) => !off(one)).map((one) => one.getAttribute("data-eid"))).toEqual([]);

  const whole = await mount(LIKE_THIS);
  expect(whole.querySelector("[inert]")).toBeNull();
});

test("UC9: the payoff under its what-if, the surface by strike and by expiry, and each control", async () => {
  const host = await mount(CONDOR);
  await until(() => curves(host).length >= 6);
  expect(reads.filter((path) => path.startsWith("options/payoff"))[0]).toContain("what_if=7%3A-8");
  expect(curves(host).slice(0, 5)).toEqual(["At expiry", "Now", "+5d, IV 0 pts", "0d, IV +10 pts", "0d, IV −10 pts"]);
  expect([stat(host, "Max gain"), stat(host, "Max loss"), stat(host, "Break-even")]).toEqual(["+$50.00", "−$450.00", "499.5"]);
  expect(host.textContent).toContain("Indicative prices, not the market");
  // The surface asks again for the expiries the first answer lists.
  await until(() => reads.some((path) => path.includes("expiries=2026-10-16%2C2026-10-23")));
  expect(curves(host)).toContain("At the money");
  await press([...host.querySelectorAll('[aria-label="root"] *')].find((one) => one.textContent === "equity:QQQ")!);
  await press(host.querySelector('[data-eid="view.param.wide"]')!);
  await press(eid(host, "view.set_param"));
  await until(() => posts.length === 3);
  expect((posts[2]!.body.props as ViewProps).params).toMatchObject({ root: { default: "equity:QQQ" }, wide: { default: true }, iv: { default: 0 } });
});

const MOVERS = [{ symbol: "equity:QRV", last: "412.30" }, { symbol: "equity:ZLM", last: "9.5" }];
const listed = () => {
  serve("taji.sessions", { symbols: "equity:SPY" }, [{ gap_pct: 1 }, { gap_pct: 3 }, { gap_pct: 2 }]);
  serve("movers", {}, MOVERS);
  serve("acme.flow", {}, [{ net: 5 }]);
};

test("UC11: a sorted table, a card a row, and a sort posted as the view's own props", async () => {
  listed();
  const host = await mount(LIKE_THIS);
  expect([...host.querySelectorAll("tbody tr")].map((tr) => tr.querySelector("td")!.textContent)).toEqual(["+3.00%", "+2.00%", "+1.00%"]);
  expect([...host.querySelectorAll("article")].map((card) => stat(card, "Last"))).toEqual(["412.30", "9.5"]);
  expect(stat(host, "Flow")).toBe("5");
  await press(host.querySelector("th button")!);
  await until(() => posts.length === 1);
  const props = posts[0]!.body.props as ViewProps;
  expect(props.params).toEqual(LIKE_THIS.params);
  expect((props.root as { children: { sort?: unknown }[] }).children[0]!.sort).not.toEqual({ column: "gap_pct", dir: "desc" });
  expect((props.root as { children: unknown[] }).children.slice(1)).toEqual((LIKE_THIS.root as { children: unknown[] }).children.slice(1));
});

test("a table's row moves the chart to the item its ticker names of those asked; a ticker nobody asked is no button", async () => {
  const words = { symbols: "equity:QRV,equity:ZLM", timeframe: "D" };
  serve("bars", words, ["QRV", "ZLM", "AMD"].map((symbol) => ({ symbol, start_dt: NOW - 300, close: "9.55" })));
  const host = await mount(root({ type: "table", source: { product: "bars", words }, columns: [{ column: "close" }] }));
  const rows = [...host.querySelectorAll("tbody tr")];
  expect(rows.map((row) => [row.querySelector("td")!.textContent, row.querySelector("button.row-go") !== null])).toEqual([["QRV", true], ["ZLM", true], ["AMD", false]]);
  await press(rows[1]!.querySelector("button.row-go")!);
  await until(() => posts.length === 1);
  expect([posts[0]!.path, posts[0]!.body.symbol]).toEqual([`${CHART}/set_symbol`, "equity:ZLM"]);
});

test("the actions move the chart, draft a question with its row and fill the ticket; none places an order", async () => {
  listed();
  const host = await mount(LIKE_THIS);
  await quote("ZLM", "9.55");
  const card = [...host.querySelectorAll<HTMLElement>("article")][1]!;
  await press(eid(card, "view.set_symbol"));
  await until(() => posts.length === 1);
  expect([posts[0]!.path, posts[0]!.body.symbol]).toEqual([`${CHART}/set_symbol`, "equity:ZLM"]);
  await press(eid(card, "view.ask_draft"));
  await until(() => asked.length === 1);
  expect(asked).toEqual([["Why is this moving?", JSON.stringify([MOVERS[1]])]]);
  expect(eid(card, "view.stage_draft").textContent).toBe("Draft buy 100 ZLM");
  await press(eid(card, "view.stage_draft"));
  await until(() => notes.length === 1);
  expect(notes).toEqual(["ZLM is in your ticket, not sent"]);
  expect(posts[1]).toMatchObject({ path: "trading/sim_1/draft/stage", body: { symbol: "equity:ZLM", side: "buy", qty: "100", price: "9.55", spot: "9.55", live: false } });
  expect(posts.filter((post) => post.path.includes("place"))).toEqual([]);
});

test("a draft's own price stands, a refused one says why, and a question your draft left out says so", async () => {
  refusals.set("trading/sim_1/draft/stage", { status: 409, body: { error: "locked", reason: "The vault is locked." } });
  composer = "kept";
  const host = await mount(root({ type: "stack", children: [{ type: "card", children: [], action: { type: "stage_draft", symbol: "equity:ZLM", side: "sell", price: "12.5" } }, { type: "card", children: [], action: { type: "ask_draft", text: "Why?" } }] }));
  await press(eid(host, "view.stage_draft"));
  await until(() => notes.length === 1);
  expect(posts[0]!.body).toMatchObject({ price: "12.5", side: "sell" });
  expect(posts[0]!.body).not.toHaveProperty("track");
  expect(notes[0]).toBe("refused: The vault is locked.");
  await press(eid(host, "view.ask_draft"));
  await until(() => notes.length === 2);
  expect(notes[1]).toBe("refused: Your own draft stands: the question was not added");
});

const SPY = { symbols: "equity:SPY" };
const gaps = (rows: (number | null)[]) => rows.map((gap_pct, i) => ({ ts_utc: 1_790_000_000 + i * 86_400, gap_pct }));
const HISTOGRAM = root({ type: "histogram", source: { product: "taji.sessions", words: SPY }, column: "gap_pct" });
const tiles = (host: HTMLElement) => [...host.querySelectorAll(".chart-tile")].map((tile) => tile.getAttribute("aria-label"));
/** What the axes print: the count's, then the values'. */
const axes = (host: HTMLElement) => [...host.querySelectorAll('[data-eid="view.axis"]')].map((axis) => [...axis.children].map((tick) => tick.textContent));

test("one line under every chart and table says who served it, from when, how late and what is missing", async () => {
  const late = { ts_utc: 1_790_000_000, delayed: true, delay_s: 900 };
  const missing = { missing: [{ symbol: "equity:AMD", reason: "Nobody states it" }] };
  serve("taji.sessions", SPY, [{ gap_pct: 1, ...late, ts_utc: 1_780_000_000 }, { gap_pct: 2, ...late }], missing);
  serve("a.strikes", SPY, [{ price: [1, 2], calls: [1, 2], ...late }], missing);
  const of = { product: "taji.sessions", words: SPY };
  const host = await mount(
    root({ type: "stack", children: [{ type: "table", source: of, columns: [] }, { type: "paths", source: of, columns: [{ column: "gap_pct" }] }, { type: "histogram", source: of, column: "gap_pct" }, { type: "profile", source: { product: "a.strikes", words: SPY }, columns: ["calls"] }] }),
  );
  expect(whose(host)).toEqual(Array(4).fill("Yahoo Finance · 10:13 AM · 15 min late Not served: AMD"));
  expect(host.querySelector("tbody [data-tip]")!.getAttribute("data-tip")).not.toContain("yahoo");
});

test("an options answer's line carries its own time: the surface's as_of, the payoff's newest leg", async () => {
  const host = await mount(root({ type: "stack", children: [{ type: "smile", source: { product: "options/surface", words: SPY } }, { type: "payoff", source: { product: "options/payoff", words: SPY } }] }));
  expect(whose(host)).toEqual(["TradeStation · Indicative prices, not the market · Oct 8", "TradeStation · Indicative prices, not the market · Oct 8 · delayed"]);
});

test("a payoff and a smile are read again as their price moves, 15 s after or a minute off a late feed, once for the parts that share one, and never in a still market", async () => {
  const leg = { symbols: "spread:buy:1:SPY261016P00500000" };
  const smile: ViewNode = { type: "smile", source: { product: "options/surface", words: SPY } };
  const host = await mount(root({ type: "stack", children: [{ type: "payoff", source: { product: "options/payoff", words: leg } }, smile, smile] }));
  const streamed = () => sent.findLast((one) => one.type === "stream" && one.symbols!.includes("equity:SPY"));
  await until(() => streamed() !== undefined);
  const { id } = streamed()!;
  const asked = () => ["options/payoff", "options/surface"].map((route) => reads.filter((path) => path.startsWith(route)).length);
  await clocked(async (later) => {
    await later(600_000);
    expect(asked()).toEqual([1, 1]);
    await tick(id, "equity:SPY", "500.10");
    await later(14_999);
    await tick(id, "equity:SPY", "500.20");
    expect(asked()).toEqual([1, 1]);
    await later(1);
    expect(asked()).toEqual([1, 2]);
    await later(45_000);
    expect(asked()).toEqual([2, 2]);
    // A read that fails leaves the last answer up, under its own time.
    routes.delete("options/payoff");
    await tick(id, "equity:SPY", "500.30");
    await later(60_000);
    expect(asked()).toEqual([3, 3]);
    expect(curves(host)).toContain("At expiry");
    await later(600_000);
    expect(asked()).toEqual([3, 3]);
  });
});

test("a figure of a moving product keeps its value when a reread is refused", async () => {
  const words = { symbols: "equity:NVDA", ...REPORT };
  serve("statistics", words, implied("NVDA", "0.075"));
  const [first] = (EARNINGS.root as { children: { children: ViewNode[] }[] }).children;
  const host = await mount(root(first!.children[0]!));
  await until(() => sent.some((one) => one.type === "stream"));
  const { id } = sent.findLast((one) => one.type === "stream")!;
  await clocked(async (later) => {
    await tick(id, "equity:NVDA", "181.5");
    await later(60_000);
    expect(sent.filter((one) => one.type === "get" && one.product === "statistics")).toHaveLength(1);
    await refuse("the vendor is out");
    await later(1);
    expect([stat(host, "Implied move"), lapses(host)]).toEqual(["7.50%", ["The vendor is out"]]);
    expect(host.querySelector(".vw-stat-by")!.textContent).toContain("Yahoo Finance · Sep 26");
    await act(async () => serve("statistics", words, implied("NVDA", "0.08")));
    await later(1);
    expect([stat(host, "Implied move"), lapses(host)]).toEqual(["8.00%", []]);
  });
});

test("a part whose reread fails is marked with why, and its card says the older time until the next answer", async () => {
  const words = { symbols: "spread:buy:1:SPY261016P00500000" };
  const { legs, ...payoff } = routes.get("options/payoff") as { legs: { row: object }[] };
  const from = (ts: string) => ({ ...payoff, legs: legs.map((leg) => ({ ...leg, row: { ...leg.row, ts } })) });
  routes.set("options/payoff", from("2026-09-21T16:30:00Z"));
  routes.set("options/surface", { ...(routes.get("options/surface") as object), as_of: "2026-09-21T16:45:00Z" });
  const parts: ViewNode[] = [{ type: "payoff", source: { product: "options/payoff", words } }, { type: "smile", source: { product: "options/surface", words: SPY } }];
  const host = await mount(root({ type: "card", children: parts }));
  const foot = () => whose(host).at(-1);
  const by = "TradeStation · Indicative prices, not the market";
  const id = await streamOf("equity:SPY");
  await clocked(async (later) => {
    expect([foot(), lapses(host)]).toEqual([`${by} · 12:45 PM · delayed`, []]);
    const answer = routes.get("options/payoff");
    routes.delete("options/payoff");
    await tick(id, "equity:SPY", "500.10");
    await later(60_000);
    await later(1);
    expect(curves(host)).toContain("At expiry");
    expect([foot(), lapses(host)]).toEqual([`${by} · 12:30 PM · delayed`, ["Not found"]]);
    routes.set("options/payoff", answer);
    await tick(id, "equity:SPY", "500.20");
    await later(60_000);
    await later(1);
    expect([foot(), lapses(host)]).toEqual([`${by} · 12:45 PM · delayed`, []]);
  });
});

test("levels with no line of their own say when a price is only the last known", async () => {
  const words = { symbols: "equity:LVL" };
  serve("a.walls", words, [{ call_wall: 11, ts_utc: NOW }]);
  const host = await mount(root({ type: "levels", price: { product: "quotes", words, column: "last" }, levels: [{ label: "Wall", tone: "up", value: { product: "a.walls", words, column: "call_wall" } }] }));
  const id = await streamOf("equity:LVL");
  await clocked(async (later) => {
    await tick(id, "equity:LVL", "10.25");
    expect(lapses(host)).toEqual([]);
    await later(15_000);
    await refuse("the plugin stopped");
    await later(1);
    expect([lapses(host), host.querySelectorAll('[data-eid="stock.levels.row"]').length]).toEqual([["The plugin stopped"], 1]);
  });
});

test("a chain off a delayed feed says how late in every part and is read again each minute; an indicative one is named", async () => {
  const words = { symbols: "equity:CHN" };
  const fed = (feed: string, delay_s?: number) => ({ feed: { "equity:CHN": feed }, ...(delay_s && { delay_s: { "equity:CHN": delay_s } }) });
  const row = { contract: "CHN261016P00010000", bid: "1.70", snapshot_dt: NOW - 60 };
  serve("chains", words, [row], fed("delayed", 900));
  const source = { product: "chains", words };
  const parts: ViewNode[] = [{ type: "table", source, columns: [{ column: "bid" }] }, { type: "histogram", source, column: "bid" }, { type: "stat", label: "Bid", value: { ...source, column: "bid" } }];
  const host = await mount(root({ type: "stack", children: parts }));
  expect(whose(host)).toEqual(Array(3).fill("Yahoo Finance · 12:59 PM · 15 min late"));
  const id = await streamOf("equity:CHN");
  await clocked(async (later) => {
    await tick(id, "equity:CHN", "10.25");
    await later(59_999);
    expect(gets("chains")).toBe(0);
    await later(1);
    expect(gets("chains")).toBe(1);
    await refuse("the vendor is out");
  });
  serve("chains", words, [row], fed("indicative"));
  expect(whose(await mount(root({ type: "stack", children: parts })))).toEqual(Array(3).fill("Yahoo Finance · Indicative prices, not the market · 12:59 PM"));
});

test("a spread's quote says its legs' feed and its own time", async () => {
  const words = { symbols: "spread:buy:1:SPY261016P00500000,sell:1:SPY261016P00495000" };
  const leg = { provider: "yahoo", feed: "delayed", net_mid: "0.5", net_ts: NOW - 900 };
  serve("quotes", words, [leg, leg], { provider: null });
  const host = await mount(root({ type: "stat", label: "Net", value: { product: "quotes", words, column: "net_mid" } }));
  expect(whose(host)).toEqual(["Yahoo Finance · 12:45 PM · delayed"]);
});

test("a quote asked for at an instant is that one, never the streamed price", async () => {
  const words = { symbols: "equity:PST", at: "2026-09-21T14:00:00Z" };
  serve("quotes", words, [{ symbol: "PST", last: "9.75", ts: NOW - 10_800, provider: "yahoo" }]);
  const host = await mount(root({ type: "stat", label: "At 10:00", value: { product: "quotes", words, column: "last" }, format: "price" }));
  expect([stat(host, "At 10:00"), whose(host)]).toEqual(["9.75", ["Yahoo Finance · 10:00 AM"]]);
  expect(sent.filter((one) => one.type === "stream")).toEqual([]);
});

test("a card of two streamed prices is dated by the older", async () => {
  const last = (symbols: string): ViewNode => ({ type: "tick", value: { product: "quotes", words: { symbols }, column: "last" } });
  const host = await mount(root({ type: "card", children: [last("equity:QRV"), last("equity:ZLM")] }));
  const at = async (item: string, as_of: number) => tick(await streamOf(item), item, "10.25", { as_of } as never);
  await at("equity:QRV", NOW);
  await at("equity:ZLM", NOW - 7200);
  expect(whose(host)).toEqual(["alpaca · 11:00 AM"]);
});

test("a table of bars is read again as its price moves, and one of a span that ended is not", async () => {
  const [open, past] = [{ symbols: "equity:BRS", timeframe: "1D" }, { symbols: "equity:OLD", timeframe: "1D", to: "2026-09-18" }];
  for (const words of [open, past]) serve("bars", words, [{ start_dt: NOW - 86_400, close: "10" }]);
  await mount(root({ type: "stack", children: [open, past].map((words): ViewNode => ({ type: "table", source: { product: "bars", words }, columns: [{ column: "close" }] })) }));
  const id = await streamOf("equity:BRS");
  expect(sent.some((one) => one.type === "stream" && one.symbols!.includes("equity:OLD"))).toBe(false);
  await clocked(async (later) => {
    await tick(id, "equity:BRS", "10.25");
    await later(15_000);
    expect(sent.filter((one) => one.type === "get" && one.product === "bars").map((one) => new URLSearchParams(one.query).get("symbols"))).toEqual(["equity:BRS"]);
    await refuse("the vendor is out");
  });
});

test("a payoff follows the item the kernel says its legs are on", async () => {
  routes.set("options/payoff", { ...(routes.get("options/payoff") as object), underlying: "index:$SPX" });
  await mount(root({ type: "payoff", source: { product: "options/payoff", words: { symbols: "spread:buy:1:SPXW261016P06000000" } } }));
  const id = await streamOf("index:$SPX");
  expect(sent.filter((one) => one.type === "stream").flatMap((one) => one.symbols)).not.toContain("equity:SPY");
  await clocked(async (later) => {
    await tick(id, "index:$SPX", "6000.25");
    await later(60_000);
    expect(reads.filter((path) => path.startsWith("options/payoff"))).toHaveLength(2);
  });
});

/** How often the surface read of `symbols` was asked for no expiry, and for those it listed. */
const surfaced = (symbols: string) => [reads.filter((path) => path === `options/surface?${new URLSearchParams({ symbols })}`).length, reads.filter((path) => path.includes("expiries=")).length];

test("a surface reads its list of expiries again every 5 minutes at most", async () => {
  await mount(root({ type: "surface", source: { product: "options/surface", words: { symbols: "equity:SRF" } } }));
  await until(() => surfaced("equity:SRF")[1] === 1);
  const id = await streamOf("equity:SRF");
  await clocked(async (later) => {
    for (let i = 0; i < 20; i++) {
      await tick(id, "equity:SRF", `10.${10 + i}`);
      await later(14_999);
      expect(surfaced("equity:SRF")[0]).toBe(1);
      await later(1);
    }
    expect(surfaced("equity:SRF")).toEqual([2, 21]);
  });
});

test("a smile beside a surface is read again as soon as one alone, though both draw one answer", async () => {
  const source = { product: "options/surface", words: { symbols: "equity:SRG" } };
  await mount(root({ type: "stack", children: [{ type: "surface", source }, { type: "smile", source }] }));
  await until(() => surfaced("equity:SRG")[1] === 1);
  const id = await streamOf("equity:SRG");
  await clocked(async (later) => {
    await tick(id, "equity:SRG", "11.50");
    await later(14_999);
    expect(surfaced("equity:SRG")[0]).toBe(1);
    await later(1);
    expect(surfaced("equity:SRG")[0]).toBe(2);
  });
});

test("a read of symbols nobody streams a quote of is asked again each minute, once for the parts that share it, and never while hidden", async () => {
  const [pair, mixed] = [{ symbols: "forex:EUR/USD", timeframe: "5m" }, { symbols: "forex:EUR/USD,equity:SPY", timeframe: "5m" }];
  for (const words of [pair, mixed]) serve("bars", words, [{ symbol: "forex:EUR/USD", start_dt: NOW - 300, open: "1.08", high: "1.09", low: "1.07", close: "1.085" }]);
  const table = (words: Record<string, string>): ViewNode => ({ type: "table", source: { product: "bars", words }, columns: [{ column: "close" }] });
  const view = root({ type: "stack", children: [{ type: "candles", source: { product: "bars", words: pair } }, table(pair), table(mixed)] });
  const asked = () => sent.filter((one) => one.type === "get" && one.product === "bars").map((one) => new URLSearchParams(one.query).get("symbols"));
  await clocked(async (later) => {
    await mount(view, { shown: false, unread: true });
    await later(120_000);
    expect(asked()).toEqual([]);
    await mount(view, { unread: true });
    await later(59_999);
    expect(asked()).toEqual([]);
    await later(1);
    expect(asked()).toEqual([pair.symbols]);
    await refuse("the vendor is out");
    await later(60_000);
    expect(asked()).toEqual([pair.symbols, pair.symbols]);
  });
});

test("a hidden view follows no price", async () => {
  await mount(root({ type: "smile", source: { product: "options/surface", words: SPY } }), { shown: false });
  expect(sent.filter((one) => one.type === "stream")).toEqual([]);
});

test("a span that has ended follows no price", async () => {
  const past = { symbols: "equity:NVDA", ...REPORT, to: "2026-09-18" };
  serve("statistics", past, implied("NVDA", "0.075"));
  await mount(root({ type: "stat", label: "Then", value: { product: "statistics", words: past, column: "price" } } as ViewNode));
  expect(sent.filter((one) => one.type === "stream")).toEqual([]);
});

test("a figure off a late row says who and how late, and an implied move nobody could state is no other statistic", async () => {
  const [first] = (EARNINGS.root as { children: { children: ViewNode[] }[] }).children;
  const only = root(first!.children[0]!);
  const words = { symbols: "equity:NVDA", ...REPORT };
  serve("statistics", words, implied("NVDA", "0.075"));
  const host = await mount(only);
  expect(host.querySelector(".vw-stat-by")!.textContent).toBe("Yahoo Finance · Sep 26 · 15 min late");
  serve("statistics", words, implied("NVDA", "0.075").slice(0, 1));
  expect(stat(await mount(only), "Implied move")).toBe("—");
});

test("a column with no format prints in its unit under its name in words", async () => {
  serve("taji.sessions", SPY, [{ gap_pct: 1.25, net: "1840000000", open: "412.3", n: 9 }], { fields: { ...GAP.fields, net: { unit: "usd" }, open: { unit: "price" } } });
  const host = await mount(root({ type: "table", source: { product: "taji.sessions", words: SPY }, columns: [] }));
  expect([...host.querySelectorAll("th")].map((th) => th.textContent)).toEqual(["Gap %", "Net", "Open", "N"]);
  expect([...host.querySelectorAll("tbody td")].map((td) => td.textContent)).toEqual(["1.25%", "$1.84B", "412.30", "9"]);
});

test("a histogram's bins are round with 0 on an edge, its axes print the unit and label the tallest bar", async () => {
  serve("taji.sessions", SPY, gaps([-2.4, -1.2, -0.3, 0, 0.3, 0.4, 0.9, 1.7, 3.1, null]), GAP);
  const host = await mount(HISTOGRAM);
  expect(tiles(host)).toEqual(["Range −3% to −2%, Rows 1", "Range −2% to −1%, Rows 1", "Range −1% to 0%, Rows 1", "Range 0% to 1%, Rows 4", "Range 1% to 2%, Rows 1", "Range 3% to 4%, Rows 1"]);
  expect(axes(host)).toEqual([["0", "1", "2", "3", "4"], ["−2%", "0%", "2%", "4%"]]);
  const [a, b] = [...host.querySelectorAll<HTMLElement>(".chart-tile")].map((tile) => ({ from: Number.parseFloat(tile.style.left), wide: Number.parseFloat(tile.style.width) }));
  expect(b!.from - a!.from - a!.wide).toBeCloseTo(2);
});

test("a histogram two percent a bin still names three of its edges", async () => {
  serve("taji.sessions", SPY, gaps([-5.8, -3, -1, -0.5, 0.2, 0.4, 1, 1.5, 2.5, 5.9]), GAP);
  expect(axes(await mount(HISTOGRAM))[1]).toEqual(["−4%", "0%", "4%"]);
});

test("lines name their first and last times, and the middle one where there is one", async () => {
  const paths = root({ type: "paths", source: { product: "taji.sessions", words: SPY }, columns: [{ column: "gap_pct" }] });
  serve("taji.sessions", SPY, gaps([1, 2, 3, 4, 5, 6]), GAP);
  expect(axes(await mount(paths))[1]).toEqual(["Sep 21", "Sep 26"]);
  serve("taji.sessions", SPY, gaps([1, 2, 3, 4, 5]), GAP);
  expect(axes(await mount(paths))[1]).toEqual(["Sep 21", "Sep 23", "Sep 25"]);
});

test("a histogram whose product states no meaning is captioned by the column in words", async () => {
  serve("mine.gaps", SPY, gaps([1, 2]));
  const host = await mount(root({ type: "histogram", source: { product: "mine.gaps", words: SPY }, column: "gap_pct" }));
  expect(host.textContent).toContain("Gap %, 2 rows");
});

test("a reread keeps the old drawing, dimmed, until the new words are answered; a refusal replaces it", async () => {
  valued();
  const host = await mount(VALUATION);
  const dim = () => [host.querySelector(".vw-stat")!.classList.contains("vw-held"), host.querySelector(".vw-drawn")?.getAttribute("aria-busy") ?? null];
  expect(dim()).toEqual([false, null]);
  await set(eid(host, "view.param.discount"), 8);
  await until(() => sent.some((one) => one.type === "get" && one.query!.includes("discount=8")));
  expect([stat(host, "Fair value"), curves(host), dim()]).toEqual(["41.5", ["Fair"], [true, "true"]]);
  await refuse("discount is under growth");
  await answered(queryClient);
  expect([host.querySelector(".vw-stat"), curves(host)]).toEqual([null, []]);
  expect(host.textContent).toContain("Discount is under growth");
});

test("a symbol in any other word keeps nothing of the last one's either", async () => {
  const beta = (against: string) => ({ symbols: "equity:SPY", against });
  serve("mine.beta", beta("equity:NVDA"), [{ symbol: "equity:SPY", beta: "1.75" }]);
  const view: ViewProps = { params: { sym: { type: "symbol", default: "equity:NVDA" } }, root: { type: "stack", children: [{ type: "symbol_input", param: "sym" }, { type: "stat", label: "Beta", value: { product: "mine.beta", words: beta("$sym"), column: "beta" } }] } };
  const host = await mount(view);
  expect(stat(host, "Beta")).toBe("1.75");
  picks.push("equity:AMD");
  await press(picker(host));
  await until(() => picker(host).textContent === "AMD");
  expect(stat(host, "Beta")).toBe("…");
});

test("words that change the symbol keep nothing of the last one's", async () => {
  serve("taji.sessions", SPY, gaps([1, 2]), GAP);
  const picked = (symbols: string): ViewProps => ({ params: { of: { type: "select", default: symbols, options: [{ value: "equity:SPY" }, { value: "equity:NVDA" }] } }, root: { type: "stack", children: [{ type: "segmented", param: "of" }, { type: "histogram", source: { product: "taji.sessions", words: { symbols: "$of" } }, column: "gap_pct" }] } });
  const host = await mount(picked("equity:SPY"));
  expect(tiles(host).length).toBeGreaterThan(0);
  await press([...host.querySelectorAll('[aria-label="of"] *')].find((one) => one.textContent === "equity:NVDA")!);
  await until(() => sent.some((one) => one.type === "get" && one.query!.includes("NVDA")));
  expect(tiles(host)).toEqual([]);
  // The first read stands at the chart's own height.
  expect(host.querySelector<HTMLElement>('.stv [role="status"]')!.style.minHeight).toContain("180px");
});

/** The pane `props` ejects as, run on the window's own parts. */
function ejected(props: ViewProps): typeof View {
  const js = new Bun.Transpiler({ loader: "tsx", tsconfig: { compilerOptions: { jsx: "react", jsxFactory: "h" } } }).transformSync(ejectViewToTsx(props));
  const body = js.replace(/import (\{[^}]*\}) from ("[^"]*");/g, "const $1 = modules[$2];").replace("export default", "return");
  return (new Function("h", "modules", body)(createElement, modules) as { panes: { Body: typeof View }[] }).panes[0]!.Body;
}
const YEAR = { timeframe: "D", limit: "120" };
/** `symbol`'s bars and high in `HIGH`, no figure of one symbol another's. */
const yearOf = (symbol: string, high: string, closes: string[]) => {
  serve("bars", { symbols: symbol, ...YEAR }, closes.map((close, i) => ({ symbol, start_dt: 1_789_948_800 - (closes.length - 1 - i) * 86_400, open: close, high: close, low: close, close, provider: "yahoo" })));
  serve("details", { symbols: symbol }, [{ symbol, high_52w: high, provider: "yahoo" }]);
};
const picker = (host: HTMLElement) => eid(host, "view.param.sym");
const sentence = (host: HTMLElement) => [...host.querySelectorAll("p")].find((line) => line.textContent!.includes("last traded"))!.textContent!;
/** All `host` says and draws at each change from here on. */
function watched(host: HTMLElement) {
  const all: { on: string; told: string }[] = [];
  const observer = new MutationObserver(() => all.push({ on: picker(host).textContent!, told: `${sentence(host)} ${host.textContent} ${tiles(host).join()} ${host.querySelectorAll('[data-eid="view.candles.line"]').length}` }));
  observer.observe(host, { subtree: true, childList: true, characterData: true, attributes: true });
  return { all, stop: () => observer.disconnect() };
}
const NVDA_FIGURES = /187\.4|1\.23|212\.19|150\.25/;

for (const [how, Body] of [["the view", View], ["the pane it ejects as", ejected(HIGH)]] as const)
  test(`a symbol picked is the sentence's, the candles' and the level's at once, and no figure of the last one's is under its name: ${how}`, async () => {
    yearOf("equity:NVDA", "212.19", ["149", "150.25"]);
    const host = await mount(HIGH, { Body, unread: true });
    await tick(await streamOf("equity:NVDA"), "NVDA", "187.40", { change_pct: "1.2316" });
    expect(sentence(host)).toBe("NVDA last traded at 187.40. The day's change is +1.23%.");
    expect([tiles(host).length, eid(host, "view.candles.level").textContent]).toEqual([2, "52-week high 212.19"]);
    const seen = watched(host);
    // Dismissed, then the same symbol: nothing is set.
    await press(picker(host));
    picks.push("equity:NVDA");
    await press(picker(host));
    expect([posts, seen.all]).toEqual([[], []]);
    picks.push("equity:AMD");
    await press(picker(host));
    await until(() => picker(host).textContent === "AMD");
    expect(sentence(host)).toBe("AMD last traded at …. The day's change is ….");
    expect([tiles(host), host.querySelector('[data-eid^="view.candles"]')]).toEqual([[], null]);
    await tick(await streamOf("equity:AMD"), "AMD", "161.80", { change_pct: "-1.5635" });
    await act(async () => yearOf("equity:AMD", "186.65", ["158", "159.5", "160"]));
    await until(() => tiles(host).length === 3);
    seen.stop();
    expect(sentence(host)).toBe("AMD last traded at 161.80. The day's change is −1.56%.");
    expect(eid(host, "view.candles.level").textContent).toBe("52-week high 186.65");
    expect(seen.all.length).toBeGreaterThan(1);
    expect(seen.all.filter(({ told }) => told.startsWith("AMD") && NVDA_FIGURES.test(told))).toEqual([]);
    if (Body === View) expect(posts).toEqual([{ path: `${LAYOUT}/set_props`, body: { pane: 7, props: { ...HIGH, params: { sym: { type: "symbol", default: "equity:AMD" } } } } }]);
  });

test("a symbol the kernel refuses goes back, the button never naming one symbol over another's sentence", async () => {
  yearOf("equity:NVDA", "212.19", ["149", "150.25"]);
  refusals.set(`${LAYOUT}/set_props`, { status: 409, body: { error: "changed", reason: "the view was written since" } });
  const host = await mount(HIGH, { unread: true });
  await tick(await streamOf("equity:NVDA"), "NVDA", "187.40", { change_pct: "1.2316" });
  const seen = watched(host);
  const answer = Promise.withResolvers<void>();
  const kernel = globalThis.fetch;
  globalThis.fetch = (async (...ask: Parameters<typeof fetch>) => (await answer.promise, kernel(...ask))) as typeof fetch;
  picks.push("equity:AMD");
  await press(picker(host));
  await until(() => sentence(host).startsWith("AMD"));
  globalThis.fetch = kernel;
  answer.resolve();
  await until(() => host.querySelector('.stv [role="alert"]')!.textContent !== "" && picker(host).textContent === "NVDA");
  seen.stop();
  expect(sentence(host)).toStartWith("NVDA last traded at");
  expect(seen.all.some(({ on }) => on === "AMD")).toBe(true);
  expect(seen.all.filter(({ on, told }) => !told.startsWith(on))).toEqual([]);
});

test("a sentence in a repeat reads its row, and a figure nobody serves is bracketed with the rest of the sentence standing", async () => {
  serve("movers", {}, [{ symbol: "equity:QRV", last: "412.30" }, { symbol: "equity:ZLM", last: "9.5" }]);
  const last = { value: { column: "last" }, format: "price" } as const;
  const host = await mount(root({ type: "repeat", source: { product: "movers" }, template: { type: "text", text: "It trades at {last}, under {hi}.", figures: { last, hi: { value: { product: "details", words: SPY, column: "high_52w" } } } } }), { unread: true });
  await until(() => gets("details") > 0);
  await refuse("no linked provider serves details");
  await until(() => host.textContent!.includes("[no"));
  expect([...host.querySelectorAll("p")].map((line) => line.textContent).filter((line) => line!.startsWith("It"))).toEqual(["It trades at 412.30, under [no high 52w].", "It trades at 9.50, under [no high 52w]."]);
  expect(host.querySelector("[data-tip]")!.getAttribute("data-tip")).toBe("No linked provider serves details");
});

test("a sum that names its symbol in its formula alone keeps nothing of the last one's, and dims the same symbol's while its words change", async () => {
  const sized = (symbols: string, risk: number) => ({ calc: `size = floor(${risk} / quotes[symbols=${symbols}].last)` });
  serve("calc", sized("equity:SPY", 500), [{ size: 48 }], { fields: { size: { unit: "shares" } } });
  const view: ViewProps = {
    params: { of: { type: "select", default: "equity:SPY", options: [{ value: "equity:SPY" }, { value: "equity:NVDA" }] }, risk: { type: "number", default: 500 } },
    root: { type: "stack", children: [{ type: "segmented", param: "of" }, { type: "number_input", param: "risk" }, { type: "stat", label: "Shares", value: { product: "calc", words: { calc: "size = floor($risk / quotes[symbols=$of].last)" }, column: "size" } }] },
  };
  const host = await mount(view);
  const shown = () => [stat(host, "Shares"), host.querySelector(".vw-stat")!.classList.contains("vw-held")];
  const calcs = () => sent.filter((one) => one.type === "get" && one.product === "calc").map((one) => new URLSearchParams(one.query).get("calc"));
  expect(shown()).toEqual(["48", false]);
  await set(eid(host, "view.param.risk"), 900);
  await until(() => calcs().includes(sized("equity:SPY", 900).calc));
  expect(shown()).toEqual(["48", true]);
  await press([...host.querySelectorAll('[aria-label="of"] *')].find((one) => one.textContent === "equity:NVDA")!);
  await until(() => calcs().includes(sized("equity:NVDA", 900).calc));
  expect(shown()).toEqual(["…", false]);
});

const late = { ts_utc: NOW - 900, delayed: true, delay_s: 900 };
const of = (product: string) => ({ product, words: SPY });

test("a card draws one line for all its parts, a provider once, and keeps what is missing by its part", async () => {
  serve("a.quote", SPY, [{ last: 5, ...late }]);
  serve("taji.sessions", SPY, gaps([1, 2]).map((row, i) => ({ ...row, ts_utc: NOW - (9 - i) * 86_400 })), { missing: [{ symbol: "equity:AMD", reason: "Nobody states it" }] });
  serve("b.rates", SPY, [{ rate: 4, ts_utc: NOW - 5 * 86_400 }], { provider: "fred" });
  const parts: ViewNode[] = [
    { type: "table", source: of("b.rates"), columns: [] },
    { type: "stat", label: "Last", value: { ...of("a.quote"), column: "last" } },
    { type: "histogram", source: of("taji.sessions"), column: "gap_pct" },
  ];
  const card = await mount(root({ type: "card", title: "SPY", children: parts }));
  expect(whose(card)).toEqual(["Not served: AMD", "Yahoo Finance · 12:45 PM · 15 min late, FRED · Sep 16"]);
  expect(card.querySelector(".vw-card-in")!.lastElementChild!.getAttribute("data-eid")).toBe("view.by");
  expect(card.querySelector(".vw-stat-by")).toBeNull();
  expect(whose(await mount(root({ type: "stack", children: parts })))).toEqual(["FRED · Sep 16", "Yahoo Finance · 12:45 PM · 15 min late", "Yahoo Finance · Sep 13 Not served: AMD"]);
});

test("a read cut at its page says so once: at a card's foot for all its parts, under a part on its own", async () => {
  serve("news", SPY, [{ headline: "Up", ts_utc: NOW - 60 }], { cut: 5_000 });
  const table: ViewNode = { type: "table", source: { product: "news", words: SPY }, columns: [{ column: "headline" }] };
  const host = await mount(root({ type: "stack", children: [{ type: "card", children: [table, { type: "stat", label: "Newest", value: { ...table.source, column: "headline" } }] }, table] }));
  const line = "Yahoo Finance · 12:59 PM · Only the first 5,000 rows: ask for fewer";
  expect(whose(host)).toEqual([line, line]);
});

test("a card's line stands while its parts are read, and a row's card with nothing to say has none", async () => {
  const host = await mount(root({ type: "card", children: [{ type: "histogram", source: of("taji.sessions"), column: "gap_pct" }] }), { unread: true });
  expect(whose(host)).toEqual([""]);
  // The next test's reads are its own.
  await refuse("Nobody serves it");
  await answered(queryClient);
  expect(whose(host)).toEqual([]);
  serve("movers", {}, [{ symbol: "equity:QRV", last: 1 }]);
  const repeat = await mount(root({ type: "repeat", source: { product: "movers" }, template: { type: "card", children: [{ type: "stat", label: "Last", value: { column: "last" } }] } }));
  expect(repeat.querySelectorAll("article [data-eid='view.by']")).toHaveLength(0);
});

test("the late mark is one piece, a streamed quote's its provider's", async () => {
  const host = await mount(root({ type: "card", children: [{ type: "tick", value: { product: "quotes", words: { symbols: "equity:QRV" }, column: "last" } }] }));
  await quote("QRV", "10.25");
  await act(async () => live().frame({ type: "status", id: sent.findLast((one) => one.type === "stream")!.id, symbol: "equity:QRV", provider: "yahoo", liveness: "delayed", delay_s: 900, error: null }));
  expect(whose(host)).toEqual(["Yahoo Finance · 10:13 AM · 15 min late"]);
  expect([eid(host, "view.delayed").textContent, eid(host, "view.delayed").getAttribute("data-tip")]).toEqual(["15 min late", "Delayed data: Yahoo Finance is 15 min delayed"]);
});

test("a stat's last price is the one its day's change is of, the extended price and move under it", async () => {
  const last = (column: string) => ({ product: "quotes", words: { symbols: "equity:QRV" }, column });
  const host = await mount(root({ type: "card", children: [{ type: "stat", label: "Last", format: "price", value: last("last"), delta: last("change_pct"), delta_format: "percent" }] }));
  await quote("QRV", "136.25", { session: "pre", session_close: "141.44", change: "0.22", change_pct: "0.16", session_change: "-5.19", session_change_pct: "-3.67" });
  expect([...host.querySelectorAll(".vw-stat dd")].map((one) => one.textContent)).toEqual(["141.44", "+0.16%", "Pre-market 136.25 −3.67%"]);
  await quote("QRV", "142.10", { session: "regular", change: "0.66", change_pct: "0.47" });
  expect([...host.querySelectorAll(".vw-stat dd")].map((one) => one.textContent)).toEqual(["142.10", "+0.47%"]);
});

test("late figures are marked above what is drawn: beside a card's title, and over repeated rows", async () => {
  serve("a.quote", SPY, [{ last: 5, ...late }]);
  const stat: ViewNode = { type: "stat", label: "Last", value: { ...of("a.quote"), column: "last" } };
  const marks = (host: Element) => [...host.querySelectorAll(".chip.delayed")].map((one) => [one.getAttribute("data-eid"), one.getAttribute("data-tip")]);
  const words = "Delayed data: Yahoo Finance is 15 min delayed";
  const card = await mount(root({ type: "card", title: "SPY", children: [stat, stat] }));
  expect(marks(card.querySelector(".vw-head")!)).toEqual([["view.card.delayed", words]]);
  serve("movers", {}, [{ symbol: "equity:QRV", last: 1, ...late }, { symbol: "equity:AMD", last: 2, ...late }]);
  const repeat: ViewNode = { type: "repeat", source: { product: "movers" }, template: { type: "card", children: [{ type: "stat", label: "Last", value: { column: "last" } }] } };
  expect(marks(await mount(root(repeat)))).toEqual([["view.rows.delayed", words]]);
  expect(marks(await mount(root({ type: "card", title: "Movers", children: [repeat] })))).toEqual([["view.card.delayed", words]]);
  serve("a.now", SPY, [{ last: 5, ts_utc: NOW }]);
  expect(marks(await mount(root({ type: "card", title: "SPY", children: [{ ...stat, value: { ...of("a.now"), column: "last" } }] })))).toEqual([]);
});

test("only a direction carries a plus, and every minus is the price axis's", async () => {
  serve("a.quote", SPY, [{ move: 0.0714, change: -1.5, open: "-3.25", net: -2_500_000 }]);
  const at = (column: string, format?: "fraction" | "percent" | "price" | "dollars"): ViewNode => ({ type: "stat", label: column, value: { ...of("a.quote"), column }, format });
  const host = await mount(root({ type: "stack", children: [at("move", "fraction"), at("change", "fraction"), at("change", "percent"), at("open", "price"), at("open"), at("net", "dollars")] }));
  expect([...host.querySelectorAll(".vw-stat-v")].map((one) => one.textContent)).toEqual(["7.14%", "−150.00%", "−1.50%", "−3.25", "−3.25", "−$2.50M"]);
});

/** A served price, the item it is of and how it prints: at a future's own decimals, a pair's six figures and a stock's cents, one
 *  worked out (an average) never at its whole tail. */
const PRICED = [
  ["future:6EZ26", "1.08525", "1.08525"],
  ["future:6EZ26", "1.0852833333", "1.08528"],
  ["future:6JZ26", "-0.0067935", "−0.0067935"],
  ["future:ZNZ26", "110.515625", "110.515625"],
  ["continuous:@ES", "6023.25", "6,023.25"],
  ["future:ESZ26", 6023.416666666667, "6,023.42"],
  ["crypto:SHIB/USD", "0.00001234", "0.00001234"],
  ["crypto:BTC/USD", "50000.0955", "50,000.10"],
  ["forex:EUR/USD", "1.08525", "1.08525"],
  ["equity:QRV", "333.630001", "333.63"],
  ["equity:QRV", "0.1234", "0.1234"],
  ["equity:QRV", 0, "0.0000"],
  ["index:$SPX", "6000.2549", "6,000.25"],
  ["option:SPY261016P00500000", "2.125", "2.13"],
] as const;

test("a price prints at its instrument's own decimals: in a stat, a table's rows and a line's points", async () => {
  for (const [item, last, text] of PRICED) {
    const words = { symbols: item };
    serve("a.quote", words, [{ last }], { fields: { last: { unit: "price" } } });
    const at = (format?: "price"): ViewNode => ({ type: "stat", label: format ?? "unit", value: { product: "a.quote", words, column: "last" }, format });
    const host = await mount(root({ type: "stack", children: [at("price"), at(), { type: "paths", source: { product: "a.quote", words }, columns: [{ column: "last", format: "price" }] }] }));
    expect([item, stat(host, "price"), stat(host, "unit")]).toEqual([item, text, text]);
    expect(host.querySelector(".chart-dot")!.getAttribute("aria-label")).toContain(text);
  }
  // A row names its item, or the text of one asked.
  serve("movers", {}, PRICED.map(([symbol, last]) => ({ symbol, last })));
  serve("a.quote", { symbols: "equity:QRV,future:6EZ26" }, [{ symbol: "6EZ26", last: "1.08525" }, { symbol: "QRV", last: "412.30" }]);
  const cells = async (source: { product: string; words?: Record<string, string> }) => [...(await mount(root({ type: "table", source, columns: [{ column: "last", format: "price" }] }))).querySelectorAll("tbody td:last-child")].map((td) => td.textContent);
  expect(await cells({ product: "movers" })).toEqual(PRICED.map(([, , text]) => text));
  expect(await cells({ product: "a.quote", words: { symbols: "equity:QRV,future:6EZ26" } })).toEqual(["1.08525", "412.30"]);
  const each = await mount(root({ type: "repeat", source: { product: "a.quote", words: { symbols: "equity:QRV,future:6EZ26" } }, template: { type: "stat", label: "Last", value: { column: "last" }, format: "price" } }));
  expect([each.textContent!.includes("1.08525"), each.textContent!.includes("412.30")]).toEqual([true, true]);
});

test("levels print at one precision, their prices' finest, and so does each distance", async () => {
  const levels = async (symbols: string, last: string, one: string, two: string) => {
    const words = { symbols };
    serve("a.levels", words, [{ last, one, two }]);
    const value = (column: string) => ({ product: "a.levels", words, column });
    const host = await mount(root({ type: "levels", price: value("last"), levels: [{ label: "R1", tone: "up", value: value("one") }, { label: "S1", tone: "down", value: value("two") }] }));
    return [...host.querySelectorAll("tbody tr")].map((tr) => [...tr.querySelectorAll("td")].map((td) => td.textContent));
  };
  expect(await levels("future:6EZ26", "1.08525", "1.0881", "1.0822")).toEqual([["+0.00285", "1.08810"], ["−0.00305", "1.08220"]]);
  expect(await levels("equity:QRV", "0.1234", "0.1267", "0.119")).toEqual([["+0.0033", "0.1267"], ["−0.0044", "0.1190"]]);
  expect(await levels("equity:QRV", "412.3", "415.333333", "410")).toEqual([["+3.03", "415.33"], ["−2.30", "410.00"]]);
});

test("a smile's spot is a price at its item's own decimals", async () => {
  routes.set("options/surface", { ...(routes.get("options/surface") as object), spot: "1.08525" });
  const host = await mount(root({ type: "smile", source: { product: "options/surface", words: { symbols: "future:6EZ26" } } }));
  expect(host.textContent).toContain("Spot 1.08525");
});

test("a price axis names its round values to their own last digit", async () => {
  const words = { symbols: "crypto:SHIB/USD" };
  serve("bars", words, ["0.000012", "0.000014", "0.000018"].map((close, i) => ({ start_dt: NOW - (3 - i) * 86_400, close })));
  const host = await mount(root({ type: "paths", source: { product: "bars", words }, columns: [{ column: "close", format: "price" }] }));
  expect(axes(host)[0]).toEqual(["0.000012", "0.000014", "0.000016", "0.000018"]);
});

test("a card titled with an item reads its symbol, any other title as written", async () => {
  const host = await mount(root({ type: "stack", children: ["equity:NVDA", "index:$SPX", "Rates: high", "note:this"].map((title): ViewNode => ({ type: "card", title, children: [] })) }));
  expect([...host.querySelectorAll("h3")].map((one) => one.textContent)).toEqual(["NVDA", "$SPX", "Rates: high", "note:this"]);
});

test("a stat in a card is large, and one in a grid inside it a small tile, by the tree alone", async () => {
  serve("a.quote", SPY, [{ last: 5 }]);
  const at = (label: string): ViewNode => ({ type: "stat", label, value: { ...of("a.quote"), column: "last" } });
  const host = await mount(root({ type: "stack", children: [at("bare"), { type: "grid", children: [at("loose"), { type: "card", children: [at("large"), { type: "grid", children: [at("tile"), { type: "card", children: [at("nested")] }] }] }] }] }));
  const css = readFileSync(join(import.meta.dir, "../../../packages/kit/ui/view/view.css"), "utf8");
  const matched = (rule: RegExp) => [...host.querySelectorAll(rule.exec(css)?.[1] ?? "none")].map((one) => (one.closest(".vw-stat") ?? one).querySelector("dt")!.textContent);
  expect(matched(/^([^@{}\n]+)\{font-size:var\(--fs-quote\)/m)).toEqual(["large", "tile", "nested"]);
  expect(matched(/^([^@{}\n]+)\{[^}]*background:var\(--well\);[^}]*\}/m)).toEqual(["tile"]);
});

test("a table of the one symbol asked has no Symbol column, and one of others keeps it", async () => {
  const heads = (host: HTMLElement) => [...host.querySelectorAll("th")].map((th) => th.textContent);
  serve("taji.sessions", SPY, [{ symbol: "SPY", n: 1 }, { symbol: "SPY", n: 2 }]);
  expect(heads(await mount(root({ type: "table", source: of("taji.sessions"), columns: [{ column: "symbol" }, { column: "n" }] })))).toEqual(["N"]);
  serve("constituents", SPY, [{ symbol: "NVDA", n: 1 }, { symbol: "AMD", n: 2 }]);
  expect(heads(await mount(root({ type: "table", source: of("constituents"), columns: [] })))).toEqual(["Symbol", "N"]);
});

test("dates at one clock time print the day alone, a daily bar's the day it is stamped; any other its time too", async () => {
  const cells = async (start: number[]) => {
    serve("bars", SPY, start.map((start_dt) => ({ start_dt })));
    return [...(await mount(root({ type: "table", source: of("bars"), columns: [{ column: "start_dt", format: "date" }] }))).querySelectorAll("tbody td")].map((td) => td.textContent);
  };
  const midnight = Date.UTC(2026, 8, 21) / 1000;
  expect(await cells([midnight - 3 * 86_400, midnight])).toEqual(["Sep 18", "Sep 21"]);
  expect(await cells([NOW - 86_400, NOW])).toEqual(["Sep 20", "Sep 21"]);
  expect(await cells([NOW - 400 * 86_400, NOW])).toEqual(["Aug 17, 2025", "Sep 21"]);
  expect(await cells([NOW - 86_460, NOW])).toEqual(["Sun, Sep 20 · 12:59 PM", "Mon, Sep 21 · 1:00 PM"]);
});

test("a daily bar's date in a stat, a tick and a sentence is the day it is stamped, a repeated row's by every row's", async () => {
  const day = Date.UTC(2026, 8, 21) / 1000;
  serve("bars", SPY, [{ start_dt: day - 3 * 86_400 }, { start_dt: day }]);
  serve("a.closes", SPY, [{ symbol: "SPY", at: NOW - 86_400 }, { symbol: "SPY", at: NOW }]);
  const value = { ...of("bars"), column: "start_dt" };
  const host = await mount(root({ type: "stack", children: [
    { type: "stat", label: "Bar", value, format: "date" },
    { type: "tick", value, format: "date" },
    { type: "text", text: "The last bar is {day}.", figures: { day: { value, format: "date" } } },
    { type: "repeat", source: of("a.closes"), template: { type: "stat", label: "At", value: { column: "at" }, format: "date" } },
  ] }));
  expect([stat(host, "Bar"), host.querySelector(".tick")!.textContent, said(host, "The last bar is")]).toEqual(["Sep 21", "Sep 21", "The last bar is Sep 21."]);
  expect([...host.querySelectorAll(".vw-stat-v")].slice(1).map((one) => one.textContent)).toEqual(["Sep 20", "Sep 21"]);
});

test("a line of daily closes says what it is over which days, dotted at its last alone", async () => {
  const midnight = Date.UTC(2026, 8, 21) / 1000;
  serve("bars", SPY, Array.from({ length: 40 }, (_, i) => ({ start_dt: midnight - (39 - i) * 86_400, knowable: midnight - (39 - i) * 86_400 + 72_000, provider: "yahoo", close: String(180 + i) })), { provider: null });
  const host = await mount(root({ type: "paths", source: of("bars"), columns: [{ column: "close", format: "price" }] }));
  expect(host.querySelector(".vw-drawn p")!.textContent).toBe("Close, Aug 13 to Sep 21");
  expect(axes(host)).toEqual([["180", "190", "200", "210", "220"], ["Aug 13", "Sep 2", "Sep 21"]]);
  const seen = [...host.querySelectorAll(".chart-dot")].map((dot) => !/, 0\)$|\/ 0\)$|00$/.test(dot.getAttribute("fill")!));
  expect([seen.length, seen.filter(Boolean).length, seen.at(-1)]).toEqual([40, 1, true]);
  // Today's bar is known at the close, still to come.
  expect(whose(host)).toEqual(["Yahoo Finance · Sep 20"]);
});

test("two lines over more rows than a chart draws are the newest that fit, and say so", async () => {
  const start = Date.UTC(2026, 8, 1) / 1000;
  const minutes = (n: number) => serve("bars", SPY, Array.from({ length: n }, (_, i) => ({ start_dt: start + i * 60, high: String(100 + i), low: String(99 + i) })));
  const paths = root({ type: "paths", source: of("bars"), columns: [{ column: "high" }, { column: "low" }] });
  const drawn = (host: HTMLElement) => [host.querySelector(".chart-said")?.textContent, curves(host), /The latest .* rows/.exec(host.textContent!)?.[0]];
  minutes(5_000);
  const host = await mount(paths);
  expect(drawn(host)).toEqual([undefined, ["High", "Low"], "The latest 4,999 of 5,000 rows"]);
  expect(host.querySelector(".vw-drawn p")!.textContent).toBe("Aug 31 to Sep 4");
  minutes(4_999);
  expect(drawn(await mount(paths))).toEqual([undefined, ["High", "Low"], undefined]);
});

test("a refused chart and a refused list each name themselves as one thing", async () => {
  const parts = [{ type: "paths", source: of("bars"), columns: [{ column: "close" }] }, { type: "repeat", source: of("movers"), template: { type: "stat", label: "Last", value: { column: "last" } } }] satisfies ViewNode[];
  const heads: (string | null)[] = [];
  for (const part of parts) {
    const host = await mount(root(part), { unread: true });
    await until(() => gets(part.source.product) === 1);
    await refuse("Nobody serves it");
    await answered(queryClient);
    heads.push(host.querySelector(".unserved-head")!.textContent);
  }
  expect(heads).toEqual(["The chart could not be read", "The list could not be read"]);
});

test("a year of closes words its axis by month and year, short enough for a plot three abreast; its caption keeps the days", async () => {
  const closes = (to: number, days: number) => serve("bars", SPY, [days, days / 2, 0].map((ago) => ({ start_dt: to / 1000 - ago * 86_400, close: String(200 - ago) })));
  const paths = root({ type: "paths", source: of("bars"), columns: [{ column: "close", format: "price" }] });
  closes(Date.UTC(2026, 8, 21), 364);
  const year = await mount(paths);
  expect([year.querySelector(".vw-drawn p")!.textContent, axes(year)[1]]).toEqual(["Close, Sep 22, 2025 to Sep 21", ["Sep ’25", "Mar ’26", "Sep ’26"]]);
  closes(Date.UTC(2026, 0, 10), 60);
  expect(axes(await mount(paths))[1]).toEqual(["Nov 11", "Dec 11", "Jan 10"]);
});

test("a day served as text prints as a date does, and a table sorts it by the day", async () => {
  const rows = ["TBD", "2026-12-30", "2026-10-02", "2027-01-28"].map((expires) => ({ expires }));
  serve("a.dates", SPY, rows);
  const figure = await mount(root({ type: "stat", label: "Expires", format: "date", value: { ...of("a.dates"), column: "expires" } }));
  expect(stat(figure, "Expires")).toBe("Jan 28, 2027");
  const days = async (dir: "asc" | "desc") => [...(await mount(root({ type: "table", source: of("a.dates"), columns: [{ column: "expires", format: "date" }], sort: { column: "expires", dir } }))).querySelectorAll("tbody td")].map((td) => td.textContent);
  expect(await days("asc")).toEqual(["Oct 2", "Dec 30", "Jan 28, 2027", "TBD"]);
  expect(await days("desc")).toEqual(["TBD", "Jan 28, 2027", "Dec 30", "Oct 2"]);
});

test("a figure of a symbol's details is its one row's, by the source of that column", async () => {
  node(`get/details?${new URLSearchParams(SPY)}`, { rows: [{ symbol: "SPY", knowable_utc: NOW - 60, high_52w: "212.19", market_cap: "4560000000000", sources: [{ column: "high_52w", provider: "yahoo" }, { column: "market_cap", provider: "fred" }] }] });
  const at = (column: string, format: "price" | "dollars"): ViewNode => ({ type: "stat", label: column, format, value: { ...of("details"), column } });
  const host = await mount(root({ type: "stack", children: [at("high_52w", "price"), at("market_cap", "dollars")] }));
  expect([stat(host, "high_52w"), stat(host, "market_cap")]).toEqual(["212.19", "$4.56T"]);
  expect([...host.querySelectorAll(".vw-stat-by")].map((one) => one.textContent)).toEqual(["Yahoo Finance · 12:59 PM", "FRED · 12:59 PM"]);
});

/** How far two names stand off their highs, as Taji works it out: the answer's rows, whose quotes it read and who served what. */
const PAIR = { symbols: "equity:NVDA,equity:AMD", calc: "off_high = quotes.last / high_52w - 1" };
const OFF_HIGH = "quotes.last / high_52w - 1";
const summed = (more: Partial<RowsBody> = {}): Partial<RowsBody> => ({ provider: '{"equity:NVDA":["yahoo","tradestation"],"equity:AMD":["yahoo"]}', follows: ["equity:NVDA", "equity:AMD"], fields: { high_52w: { unit: "price", decimal: true }, off_high: { calc: OFF_HIGH } }, ...more });
const offHigh = () =>
  serve("details", PAIR, [
    { symbol: "NVDA", knowable_utc: NOW - 60, high_52w: "212.19", off_high: -0.0525, sources: [{ column: "high_52w", provider: "yahoo" }] },
    { symbol: "AMD", knowable_utc: NOW - 60, high_52w: "267.08", off_high: null, sources: [{ column: "high_52w", provider: "yahoo" }] },
  ], summed());
/** The words of each part of `host` that says `formula` on hover (`data-tip`), on focus and to a screen reader. */
const says = (host: HTMLElement, formula: string) =>
  [...host.querySelectorAll<HTMLElement>("[data-tip]")].filter((one) => one.dataset.tip === formula && one.tabIndex === 0 && one.getAttribute("aria-description") === formula).map((one) => one.textContent);

test("a sum's column head says its formula, a served column's says none, and the line under says who worked it out off whom", async () => {
  offHigh();
  const host = await mount(root({ type: "table", source: { product: "details", words: PAIR }, columns: [{ column: "high_52w", label: "High" }, { column: "off_high", label: "Off high", format: "fraction" }] }));
  expect([...host.querySelectorAll("tbody tr")].map((tr) => [...tr.querySelectorAll("td")].map((td) => td.textContent))).toEqual([["NVDA", "212.19", "−5.25%"], ["AMD", "267.08", ""]]);
  expect(says(host, OFF_HIGH)).toEqual(["Off high"]);
  expect([...host.querySelectorAll("thead [data-tip]")].map((one) => [one.tagName, one.textContent])).toEqual([["BUTTON", "Off high"]]);
  expect(whose(host)).toEqual(["Worked out by Taji · Yahoo Finance, TradeStation · 12:59 PM"]);
  // What a read under the sum warned of.
  serve("details", PAIR, [{ symbol: "NVDA", knowable_utc: NOW - 60, off_high: -0.0525 }, { symbol: "AMD", knowable_utc: NOW - 60, off_high: null }], summed({ delay_s: { "equity:NVDA": 900 }, gaps: { "equity:NVDA": [{ from_utc: NOW - 7200, to_utc: NOW - 3600 }] }, missing: [{ symbol: "equity:AMD", reason: "Yahoo asks for a pause" }] }));
  const warned = await mount(root({ type: "table", source: { product: "details", words: PAIR }, columns: [{ column: "off_high" }] }));
  expect(whose(warned)).toEqual(["Worked out by Taji · Yahoo Finance, TradeStation · Some bars missing · 12:59 PM · 15 min late Not served: AMD"]);
});

test("a stat, its change, a tick and a repeated row's figure say how each is worked out, one with no answer too; a served figure keeps its own line", async () => {
  offHigh();
  const of = { product: "details", words: PAIR };
  const [high, off]: { column: string }[] = [{ column: "high_52w" }, { column: "off_high" }];
  const host = await mount(
    root({
      type: "stack",
      children: [
        { type: "stat", label: "Off high", value: { ...of, ...off! }, format: "fraction" },
        { type: "stat", label: "High", value: { ...of, ...high! } },
        { type: "repeat", source: of, template: { type: "stack", children: [{ type: "stat", label: "Row", value: high!, delta: off, delta_format: "fraction" }, { type: "tick", value: off!, format: "fraction" }] } },
      ],
    }),
  );
  expect(says(host, OFF_HIGH)).toEqual(["—", "−5.25%", "−5.25%", "—"]);
  expect(stat(host, "High")).toBe("267.08");
  expect(whose(host)).toEqual(["Worked out by Taji · Yahoo Finance, TradeStation · 12:59 PM", "Yahoo Finance · 12:59 PM", "Worked out by Taji · Yahoo Finance, TradeStation · 12:59 PM"]);
});

test("sums alone follow the items whose quotes they read, 15 s after one moves and never in a still market; sums of no quote follow none", async () => {
  const [size, fixed] = [{ calc: "size = floor(500 / quotes[symbols=equity:SZE].last)" }, { calc: "risk = 50000 * 1%" }];
  serve("calc", size, [{ size: 48, knowable_utc: NOW - 60 }], { follows: ["equity:SZE"], fields: { size: { unit: "shares", calc: "floor(500 / quotes[symbols=equity:SZE].last)" } } });
  serve("calc", fixed, [{ risk: 500 }], { provider: null, fields: { risk: { calc: "50000 * 1%" } } });
  const host = await mount(root({ type: "stack", children: [{ type: "stat", label: "Shares", value: { product: "calc", words: size, column: "size" } }, { type: "stat", label: "Risk", value: { product: "calc", words: fixed, column: "risk" } }] }));
  expect([stat(host, "Shares"), stat(host, "Risk"), whose(host)]).toEqual(["48", "500", ["Worked out by Taji · Yahoo Finance · 12:59 PM", "Worked out by Taji"]]);
  const id = await streamOf("equity:SZE");
  expect(sent.filter((one) => one.type === "stream").flatMap((one) => one.symbols)).toEqual(["equity:SZE"]);
  await clocked(async (later) => {
    await later(600_000);
    expect(gets("calc")).toBe(0);
    await tick(id, "equity:SZE", "10.25");
    await later(14_999);
    expect(gets("calc")).toBe(0);
    await later(1);
    expect(sent.filter((one) => one.type === "get" && one.product === "calc").map((one) => new URLSearchParams(one.query).get("calc"))).toEqual([size.calc]);
    await refuse("the vendor is out");
  });
});

test("a sum over quotes moves the answer it is on, though the product itself stands for the day", async () => {
  offHigh();
  await mount(root({ type: "table", source: { product: "details", words: PAIR }, columns: [{ column: "off_high" }] }));
  const id = await streamOf("equity:AMD");
  await clocked(async (later) => {
    await tick(id, "equity:AMD", "251.10");
    await later(15_000);
    expect(gets("details")).toBe(1);
    await refuse("the vendor is out");
  });
});

test("details of several symbols are a row each, under the line of who stated them", async () => {
  const words = { symbols: "equity:NVDA,equity:AMD" };
  serve("details", words, [{ symbol: "NVDA", pe: "40.1", sources: [{ column: "pe", provider: "yahoo" }] }, { symbol: "AMD", pe: "90.2", sources: [{ column: "pe", provider: "fred" }] }], { provider: null });
  const host = await mount(root({ type: "table", source: { product: "details", words }, columns: [{ column: "pe" }] }));
  expect([...host.querySelectorAll("tbody tr")].map((tr) => tr.textContent)).toEqual(["NVDA40.1", "AMD90.2"]);
  expect(whose(host)).toEqual(["Yahoo Finance, FRED"]);
});

test("several curves are named over their plot, which a short pane cuts at its foot, and one is not", async () => {
  serve("a.lines", SPY, [1, 2, 3].map((n) => ({ start_dt: NOW - (4 - n) * 86_400, one: n, two: 2 * n, three: 3 * n })));
  const lines = (...columns: string[]): ViewNode => ({ type: "paths", source: of("a.lines"), columns: columns.map((column) => ({ column })) });
  /** Whether `name`'s key stands before the first plot's axis. */
  const over = (host: HTMLElement, name: string) => {
    const key = [...host.querySelectorAll("span")].find((one) => one.textContent === name)!;
    return Boolean(key.compareDocumentPosition(host.querySelector('[data-eid="view.axis"]')!) & Node.DOCUMENT_POSITION_FOLLOWING);
  };
  const three = await mount(root(lines("one", "two", "three")));
  expect(["One", "Two", "Three"].map((name) => over(three, name))).toEqual([true, true, true]);
  expect([...(await mount(root(lines("one")))).querySelectorAll("span")].filter((one) => one.textContent === "One")).toEqual([]);
  expect(over(await mount(root({ type: "payoff", source: { product: "options/payoff", words: SPY } })), "At expiry")).toBe(true);
});

test("a figure of a product served newest first is its newest row's, and a line of one ends at it", async () => {
  const at = (day: number) => Date.UTC(2026, 8, day) / 1000 + 50_000;
  const served: [product: string, rows: Record<string, unknown>[]][] = [
    ["ratings", [{ knowable_utc: at(18), n: "3" }, { knowable_utc: at(10), n: "2" }, { knowable_utc: at(1), n: "1" }]],
    ["earnings", [{ report_date: "2026-08-20", n: "3" }, { report_date: "2026-05-20", n: "2" }]],
    ["acme.days", [{ ts_utc: at(18), n: "3" }, { ts_utc: at(17), n: "2" }]],
    // Oldest first, as most are, and one whose rows no time puts in order.
    ["bars", [{ start_dt: at(17), n: "2" }, { start_dt: at(18), n: "3" }]],
    ["chains", [{ knowable_utc: at(18), n: "2" }, { knowable_utc: at(17), n: "3" }]],
  ];
  for (const [product, rows] of served) {
    serve(product, SPY, rows.map((row) => ({ symbol: "SPY", ...row })));
    const value = { ...of(product), column: "n" };
    const host = await mount(root({ type: "stack", children: [{ type: "stat", label: "N", value, delta: value }, { type: "text", text: "It is {n}.", figures: { n: { value } } }] }));
    expect([product, stat(host, "N"), host.querySelector(".vw-stat-d")?.textContent, said(host, "It is")]).toEqual([product, "3", "+3", "It is 3."]);
  }
  const line = await mount(root({ type: "paths", source: of("acme.days"), columns: [{ column: "n" }] }));
  expect(line.querySelector(".vw-drawn p")!.textContent).toBe("N, Sep 17 to Sep 18");
});

test("a figure of no format prints in its column's unit, else a decimal with separators and text as served", async () => {
  const fields = { market_cap: { unit: "usd", decimal: true }, float: { unit: "shares", decimal: true }, eps_ttm: { unit: "price", decimal: true }, enterprise_value: { decimal: true } } as const;
  const row = { symbol: "SPY", market_cap: "3318000123904", float: "24350000000", eps_ttm: "6.1", enterprise_value: "-3318000123904.0123456789", employees: 164000, cik: "0000320193", fiscal_year_end: "2026" };
  const at = (column: string): ViewNode => ({ type: "stat", label: column, value: { ...of("details"), column } });
  node(`get/details?${new URLSearchParams(SPY)}`, { rows: [{ ...row, knowable_utc: NOW - 60, sources: [] }], fields });
  const columns = Object.keys(row).filter((column) => column !== "symbol");
  const printed = ["$3.32T", "24.35B", "6.10", "−3,318,000,123,904.0123456789", "164,000", "0000320193", "2026"];
  const host = await mount(root({ type: "stack", children: columns.map(at) }));
  expect(columns.map((column) => stat(host, column))).toEqual(printed);
  // The same row's figures in a table and once per row.
  serve("a.sizes", SPY, [row], { fields });
  const table = await mount(root({ type: "table", source: of("a.sizes"), columns: columns.map((column) => ({ column })) }));
  expect([...table.querySelectorAll("tbody td")].map((td) => td.textContent)).toEqual(printed);
  const each = await mount(root({ type: "repeat", source: of("a.sizes"), template: { type: "stack", children: columns.map((column): ViewNode => ({ type: "stat", label: column, value: { column } })) } }));
  expect(columns.map((column) => stat(each, column))).toEqual(printed);
});

test("a ratio of no format keeps four decimals under 1, where a volatility's and a delta's digits are", async () => {
  const row = { iv: "0.3214", delta: "-0.0451", off_high: "-0.0421337", beta: "0.9", pe: "28.4312" };
  serve("a.ratios", SPY, [row], { fields: Object.fromEntries(Object.keys(row).map((column) => [column, { unit: "ratio", decimal: true as const }])) });
  const host = await mount(root({ type: "table", source: { product: "a.ratios", words: SPY }, columns: Object.keys(row).map((column) => ({ column })) }));
  expect([...host.querySelectorAll("tbody td")].map((td) => td.textContent)).toEqual(["0.3214", "−0.0451", "−0.0421", "0.90", "28.43"]);
});

test("a count of no format prints in full under 100,000 and in K, M and B from there", async () => {
  const row = { size: "0.0083", lots: "2.7", volume: "1234", oi: "99999.5", held: "-12345", past: "100000", float: "24350000000" };
  const units = { size: "shares", lots: "contracts", volume: "shares", oi: "contracts", held: "count", past: "count", float: "shares" } as const;
  serve("a.sizes", SPY, [row], { fields: Object.fromEntries(Object.entries(units).map(([column, unit]) => [column, { unit, decimal: true as const }])) });
  const host = await mount(root({ type: "table", source: { product: "a.sizes", words: SPY }, columns: Object.keys(row).map((column) => ({ column })) }));
  expect([...host.querySelectorAll("tbody td")].map((td) => td.textContent)).toEqual(["0.0083", "2.7", "1,234", "99,999.5", "−12,345", "100.00K", "24.35B"]);
});

test("a streamed figure of no format has its separators", async () => {
  const host = await mount(root({ type: "stat", label: "Last", value: { product: "quotes", words: { symbols: "index:$SPX" }, column: "last" } }), { unread: true });
  const id = await streamOf("index:$SPX");
  await tick(id, "index:$SPX", "6712.35");
  expect(stat(host, "Last")).toBe("6,712.35");
});

test("an empty answer names what was asked", async () => {
  serve("taji.sessions", { symbols: "equity:NVDA" }, []);
  serve("movers", {}, []);
  const of = { product: "taji.sessions", words: { symbols: "equity:NVDA" } };
  const host = await mount(root({ type: "stack", children: [{ type: "histogram", source: of, column: "gap_pct" }, { type: "table", source: of, columns: [] }, { type: "table", source: { product: "movers" }, columns: [] }] }));
  expect([...host.querySelectorAll('.stv [role="status"]')].map((line) => line.textContent)).toEqual(["No sessions for NVDA", "No sessions for NVDA", "No rows in movers"]);
});

test("a read nothing serves says so in the figure's place", async () => {
  const host = await mount(root({ type: "payoff", source: { product: "options/nothing" } }));
  expect(host.querySelector(".unserved")!.textContent).toContain("The payoff");
});

test("a repeat past its cap says how many it leaves out", async () => {
  serve("movers", {}, Array.from({ length: 30 }, (_, i) => ({ symbol: `equity:S${i}`, last: i })));
  const host = await mount(root({ type: "repeat", source: { product: "movers" }, template: { type: "stat", label: "Last", value: { column: "last" } } }));
  expect(host.querySelectorAll(".vw-stat")).toHaveLength(24);
  expect(host.textContent).toContain("The first 24 of 30 rows");
});

const LINES: ViewProps = {
  params: { n: { type: "number", default: 2, min: 1, max: 2, step: 1 } },
  root: { type: "stack", children: [{ type: "slider", param: "n" }, { type: "repeat", source: { product: "mine.lines", words: { n: "$n" } }, template: { type: "stat", label: "Line", value: { column: "line" } } }] },
};
for (const [how, Body] of [["the view", View], ["the pane it ejects as", ejected(LINES)]] as const)
  test(`a repeat's rows of one symbol and instant are a card each, and none of an old answer's stays: ${how}`, async () => {
    const rows = [NOW - 86_400, NOW].flatMap((ts_utc, i) => ["a", "b", "c"].map((line) => ({ symbol: "NVDA", ts_utc, line: `${line}${i + 1}` })));
    serve("mine.lines", { n: "2" }, rows);
    serve("mine.lines", { n: "1" }, rows.slice(3));
    const host = await mount(LINES, { Body });
    const drawn = () => [...host.querySelectorAll(".vw-stat-v")].map((one) => one.textContent);
    expect(drawn()).toEqual(["a1", "b1", "c1", "a2", "b2", "c2"]);
    await set(eid(host, "view.param.n"), 1);
    await answered(queryClient);
    expect(drawn()).toEqual(["a2", "b2", "c2"]);
  });

/** A table of a tape the kernel records only while it streams; a symbol a case, since two parts share a stream. */
const PRINTS = (symbols: string) => root({ type: "table", source: { product: "acme.prints", words: { symbols } }, columns: [{ column: "price", format: "price" }] });
for (const [how, Body, symbol] of [["the view", View, "equity:QQQ"], ["the pane it ejects as", ejected(PRINTS("equity:IWM")), "equity:IWM"]] as const)
  test(`a table of a live-only tape streams it: ${how}`, async () => {
    node("plugins", [{ id: "acme", products: [{ product: "acme.prints", shape: "marks", spans: ["live"] }] }]);
    serve("acme.prints", { symbols: symbol }, [{ symbol: symbol.slice(7), ts_utc: NOW - 60, price: "600.10" }]);
    const host = await mount(PRINTS(symbol), { Body });
    expect(host.querySelector("tbody td")!.textContent).toBe("600.10");
    expect(sent.filter((one) => one.type === "stream" && one.product === "acme.prints").map((one) => one.symbols)).toEqual([[symbol]]);
  });

test("Eject posts the view's TSX as a provisional pane on the desk, and says a refusal", async () => {
  const host = await mount(GAMMA, { Body: ViewTools as unknown as typeof View });
  await press(eid(host, "stock.view.eject"));
  await until(() => notes.length === 1);
  expect(posts[0]).toMatchObject({ path: "plugins/view-spx-gamma-7/provisional", body: { title: "SPX gamma", desk: "d", reads: ["quotes", "taji-gex.levels", "taji-gex.strikes"], trades: false } });
  expect(posts[0]!.body.tsx).toContain('id: "view-spx-gamma-7"');
  expect(notes[0]).toBe("Ejected to TSX: Keep stores it as a plugin");
  refusals.set("plugins/view-spx-gamma-7/provisional", { status: 409, body: { error: "busy", reason: "It is being written." } });
  await press(eid(host, "stock.view.eject"));
  await until(() => notes.length === 2);
  expect(notes[1]).toContain("It is being written.");
});

test("Eject takes the next free id once the last one was kept, and draws over a draft", async () => {
  const row = (id: string, head: number | null) => ({ id, source: "written", written: { head } });
  node("plugins", [row("view-spx-gamma-7", 1), row("view-spx-gamma-7-2", 3), row("view-spx-gamma-7-3", null)]);
  const host = await mount(GAMMA, { Body: ViewTools as unknown as typeof View });
  await press(eid(host, "stock.view.eject"));
  await until(() => notes.length === 1);
  expect(posts[0]!.path).toBe("plugins/view-spx-gamma-7-3/provisional");
  expect(posts[0]!.body.tsx).toContain('id: "view-spx-gamma-7-3"');
});

test("a pane with no props says so; view.css leaves the scrolling to the pane's body, whose padding goes with it, and carries Eject at an answer's foot alone", async () => {
  const host = await mountIn(
    <QueryClientProvider client={queryClient}>
      <View deskId="d" chart={null} place="d/7" paneId={7} active maximized={false} onMaximize={null} linked={false} />
    </QueryClientProvider>,
  );
  expect(host.textContent).toBe("No view yet: ask your agent for one");
  const css = readFileSync(join(import.meta.dir, "view.css"), "utf8");
  expect(/^\.stv\{[^}]*\}/m.exec(css)![0]).not.toContain("overflow");
  expect(css).toContain(".stv-foot{display:none}");
  expect(css).toContain(":is(.ans-frame,.ans-sheet) .stv-foot{display:flex}");
});

for (const [where, how] of [["an answer's foot", { answer: true, eject: "stock.view.eject_answer" }], ["its pane's head", { Body: ViewTools as unknown as typeof View, eject: "stock.view.eject" }]] as const)
  test(`Eject hands on the provider the pane is pinned to: from ${where}`, async () => {
    const { eject, ...at } = how;
    const host = await mount(HIGH, { ...at, provider: "yahoo", unread: true });
    await press(eid(host, eject));
    await until(() => posts.length === 1);
    expect(String(posts[0]!.body.tsx).match(/provider: "yahoo"/g)).toHaveLength(3);
  });

const ROWS: ViewProps = {
  params: { sym: { type: "symbol", default: "equity:NVDA" }, mode: { type: "select", default: "a", options: [{ value: "a" }, { value: "b", label: "Wide" }] }, on: { type: "toggle", default: false } },
  root: {
    type: "stack",
    children: [
      { type: "symbol_input", param: "sym", label: "Symbol" },
      { type: "segmented", param: "mode", label: "Width" },
      ...([["sym", "equity:AMD"], ["mode", "b"], ["on", true]] as const).map(([param, value]): ViewNode => ({ type: "card", children: [], action: { type: "set_param", param, value } })),
      ...(["set_symbol", "stage_draft"] as const).map((type): ViewNode => ({ type: "repeat", source: { product: "movers" }, template: { type: "card", children: [], action: { type, symbol: { column: "symbol" }, side: "buy" } as ViewAction } })),
    ],
  },
};

for (const [how, Body] of [["the view", View], ["the pane it ejects as", ejected(ROWS)]] as const)
  test(`a row with no symbol offers no act on it, and a button that sets a param says it as its control does: ${how}`, async () => {
    serve("movers", {}, [{ symbol: null }, { symbol: "equity:ZLM" }]);
    const host = await mount(ROWS, { Body });
    const said = (name: string) => [...host.querySelectorAll(`[data-eid="${name}"]`)].map((one) => one.textContent!.replace("  ", " "));
    expect([said("view.set_symbol"), said("view.stage_draft"), said("view.set_param")]).toEqual([["Show ZLM"], ["Draft buy ZLM"], ["Set Symbol to AMD", "Set Width to Wide", "Set on to on"]]);
  });
