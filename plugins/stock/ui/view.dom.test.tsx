// The view pane over the kernel's reference specs: every part drawn off the reads its words name, a param set by posting the
// pane's whole props and put back, with the kernel's words, where it refuses, the four actions and no order placed, and
// Eject's post.
import { afterAll, beforeAll, beforeEach, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { answered, mountIn, press, registerDom, until } from "@taji/kit/test/dom";
import type { ViewNode, ViewProps } from "./spec";
import { CONDOR, EARNINGS, GAMMA, LIKE_THIS, VALUATION } from "./view.fake";

registerDom();
const { act } = await import("react");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { useNode } = await import("@taji/plugin");
const { bindShell, dayQuotesArrow, fixture, install, live, queryClient, sent } = await import("@taji/plugin/test");
const { default: View, ViewTools } = await import("./View");

globalThis.ResizeObserver = class {
  constructor(private seen: ResizeObserverCallback) {}
  observe() {
    this.seen([{ contentRect: { width: 400, height: 160 } } as ResizeObserverEntry], this as unknown as ResizeObserver);
  }
  unobserve() {}
  disconnect() {}
};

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
  bindShell({ say: (note) => notes.push(note), ask: (_, text, rows) => (asked.push([text, rows]), composer as "drafted") });
});
afterAll(() => {
  globalThis.fetch = real;
});
beforeEach(() => {
  install();
  for (const list of [posts, reads, notes, asked, sent]) list.length = 0;
  composer = "drafted";
  refusals.clear();
  routes.clear();
  routes.set("options/payoff", fixture("wire/options-payoff.json"));
  routes.set("options/surface", fixture("wire/options-surface.json"));
  queryClient.clear();
  node("ui", { display_tz: "America/New_York", stage: "paper" });
  node("link", { accounts: [{ id: "sim_1", alias: "Sim", brokerage: "sim", bound: true, live: false, state: "bound", classes: ["equity"] }] });
  node(`${CHART}/view`, { symbol: "equity:QRV" });
});

const node = (path: string, body: unknown) => queryClient.setQueryData(["read", path], body);
/** `product`'s answer to `words`: its rows, served by Yahoo. */
const serve = (product: string, words: Record<string, string>, rows: Record<string, unknown>[]) => {
  const query = new URLSearchParams(words).toString();
  node(`get/${product}${query && `?${query}`}`, { rows, provider: "yahoo", lapsed: null, lost: 0 });
};

function Host({ Body, answer }: { Body: typeof View; answer: boolean }) {
  const layout = useNode<{ panes: { paneId: number; props: unknown }[]; answers: { pane_id: number; props: unknown }[] }>(LAYOUT).data;
  const props = answer ? layout?.answers[0]?.props : layout?.panes[0]?.props;
  return <Body deskId="d" chart={CHART} place="d/7" paneId={7} props={props} active maximized={false} onMaximize={null} linked={false} />;
}
async function mount(props: ViewProps, { Body = View as typeof View, answer = false } = {}) {
  node(LAYOUT, answer ? { panes: [], answers: [{ pane_id: 7, kind: "taji.view", props }] } : { panes: [{ paneId: 7, kind: "taji.view", props }], answers: [] });
  const host = await mountIn(
    <QueryClientProvider client={queryClient}>
      <Host Body={Body} answer={answer} />
    </QueryClientProvider>,
  );
  await answered(queryClient);
  return host;
}
const root = (node: ViewNode): ViewProps => ({ root: node });
const eid = (host: HTMLElement, name: string) => host.querySelector<HTMLInputElement>(`[data-eid="${name}"]`)!;
const stat = (host: HTMLElement, label: string) => [...host.querySelectorAll(".vw-stat")].find((one) => one.querySelector("dt")!.textContent === label)!.querySelector(".vw-stat-v")!.textContent;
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
async function quote(symbol: string, last: string) {
  await until(() => sent.some((one) => one.type === "stream"));
  const day = { symbol, last, as_of: 1_790_000_000, prev_close: null, change: null, change_pct: null, session: "regular", session_change: null, session_change_pct: null, next: null, bid: null, ask: null, bid_size: null, ask_size: null } as const;
  await act(async () => live().frame({ type: "rows", id: sent.findLast((one) => one.type === "stream")!.id, history: false }, dayQuotesArrow([day as never])));
}

test("UC1: a gamma desk's figure, streamed price, levels high to low and profile, each off its own read", async () => {
  serve("taji-gex.levels", { symbols: "index:$SPX" }, [{ net: 1 }, { net: "1840000000", call_wall: 6100, put_wall: 5900 }]);
  serve("taji-gex.strikes", { symbols: "index:$SPX" }, [{ price: [5900, 6000, 6100], puts: [3, 2, 1], calls: [1, 2, 3] }]);
  const host = await mount(GAMMA);
  await quote("$SPX", "6000.25");
  expect(stat(host, "Net GEX")).toBe("+$1.84B");
  expect(host.querySelector(".vw-stat-by")!.textContent).toBe("yahoo");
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

test("UC5: two names side by side, each its move, its gaps in bins and its smile", async () => {
  for (const symbols of ["equity:NVDA", "equity:AMD"]) {
    serve("statistics", { symbols }, [{ implied_move: "0.075" }]);
    serve("taji.sessions", { symbols }, [-2, -1, 0, 1, 1.5, null].map((gap_pct) => ({ gap_pct })));
  }
  const host = await mount(EARNINGS);
  await until(() => curves(host).length === 2);
  expect(host.querySelectorAll(".vw-grid article")).toHaveLength(2);
  expect(stat(host, "Implied move")).toBe("+7.50%");
  expect(host.textContent).toContain("gap_pct, 5 rows");
  expect(host.querySelectorAll(".chart-tile")).toHaveLength(8);
  expect(curves(host)).toEqual(["2026-10-23 SPY", "2026-10-23 SPY"]);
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

test("UC9: the payoff under its what-if, the surface by strike and by expiry, and each control", async () => {
  const host = await mount(CONDOR);
  await until(() => curves(host).length >= 6);
  expect(reads.filter((path) => path.startsWith("options/payoff"))[0]).toContain("what_if=7%3A-8");
  expect(curves(host).slice(0, 5)).toEqual(["At expiry", "Now", "+5d, IV 0 pts", "0d, IV +10 pts", "0d, IV -10 pts"]);
  expect([stat(host, "Max gain"), stat(host, "Max loss"), stat(host, "Break-even")]).toEqual(["+$50.00", "-$450.00", "499.5"]);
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
  expect(notes[0]).toContain("The vault is locked.");
  await press(eid(host, "view.ask_draft"));
  await until(() => notes.length === 2);
  expect(notes[1]).toBe("Your own draft stands: the question was not added");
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

test("a pane with no props says so; view.css scrolls the view and carries Eject at an answer's foot alone", async () => {
  const host = await mountIn(
    <QueryClientProvider client={queryClient}>
      <View deskId="d" chart={null} place="d/7" paneId={7} active maximized={false} onMaximize={null} linked={false} />
    </QueryClientProvider>,
  );
  expect(host.textContent).toBe("No view yet: ask your agent for one");
  const css = readFileSync(join(import.meta.dir, "view.css"), "utf8");
  expect(css).toContain(".stv-foot{display:none}");
  expect(css).toContain(":is(.ans-frame,.ans-sheet) .stv-foot{display:flex}");
});
