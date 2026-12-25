// The table's acts: a head's click posts the pane's whole props with the new sort and draws it before the answer; a
// row's symbol sets the followed chart's; a cell takes focus and carries its stamps; a stored table is read off its route;
// a column a Desk custom computed says "yours"; a column head's menu adds it to the watchlist.
import { afterAll, beforeAll, beforeEach, expect, jest, test } from "bun:test";
import { fakeTimers } from "@taji/kit/test/clock";
import { answered, mountIn, press, quiet, registerDom, until } from "@taji/kit/test/dom";
import type { StoredTable } from "@taji/kit/state/study";
import type { TableProps } from "./Table";

registerDom();
const { act, useState } = await import("react");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { invalidate, useNode } = await import("@taji/plugin");
const { bindShell, install, live, queryClient, ROW_ARROWS, sent } = await import("@taji/plugin/test");
const { asOfIn } = await import("@taji/kit/state/time");
const { default: StockTable } = await import("./Table");
const { default: Card } = await import("./Card");

const NOW = 1_796_398_200;
const STORED: StoredTable = {
  id: "t1",
  spec: { as: null, universe: { list: ["equity:QRV", "equity:ZLM"] }, columns: ["last"], where: null, timeframe: null },
  rank: null,
  title: "Two names",
  computed_utc: NOW,
  due: "close",
  columns: [{ name: "last", label: "Last", unit: "price", how: "bars' last close knowable by computed_utc.", origin: null }],
  rows: [
    { symbol: "equity:QRV", cells: [{ value: 412.3, provider: "yahoo", at_utc: NOW - 60 }] },
    { symbol: "equity:ZLM", cells: [{ value: 9.5, provider: null, at_utc: NOW - 120 }] },
  ],
  filtered: 0,
  gaps: [],
  assumed: [],
  reading: null,
};
const SAID = "Read tilt@2, written on this desk: untested";
/** Ranked by `score`, its middle column a Desk custom's. */
const RANKED: StoredTable = {
  ...STORED,
  id: "t2",
  rank: { as: null, of: "t2", weights: { tilt: 1 } },
  title: "Tilt, ranked",
  columns: [
    STORED.columns[0]!,
    { name: "tilt", label: "Tilt", unit: null, how: "tilt@2's last plot knowable by computed_utc.", origin: { origin: "yours", name: "tilt@2", badge: { tested: false, text: "untested", study: null, at_utc: null }, lead: "Read tilt@2, written on this desk: ", said: SAID, reach: null } },
    { name: "score", label: "Score", unit: "fraction", how: "The weighted mean of each row's percentile.", origin: null },
  ],
  rows: [
    { symbol: "equity:QRV", cells: [{ value: 412.3, provider: "yahoo", at_utc: NOW - 60 }, { value: 0.8, provider: null, at_utc: NOW - 60 }, { value: 1, provider: null, at_utc: NOW }] },
    { symbol: "equity:ZLM", cells: [{ value: 9.5, provider: null, at_utc: NOW - 120 }, { value: 0.2, provider: null, at_utc: NOW - 120 }, { value: 0.5, provider: null, at_utc: NOW }] },
  ],
};
const PROPS: TableProps = { source: { table: "t1" }, columns: [], sort: null };
const LAYOUT = "desk/d/layout";
const CHART = "desk/d/chart/1";

/** `GET /read/plugins` as far as the table reads it: a product's shape and the spans its sources read it at. */
const PLUGINS = [
  { id: "taji-orderflow", products: [{ product: "taji-orderflow.prints", shape: "marks", spans: ["live"] }] },
  { id: "taji", products: [{ product: "taji.sessions", shape: "values", spans: ["history"] }] },
];

const posts: { path: string; body: unknown }[] = [];
/** Verbs answered with this status and body; every other `{}`. */
const refusals = new Map<string, { status: number; body: unknown }>();
const reads: string[] = [];
/** `t3`'s read, a table still running. */
let running: { status: number; body: unknown } = { status: 200, body: null };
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
    reads.push(url);
    if (url === "/read/desk/d/tables/t1") return Response.json(STORED);
    if (url === "/read/desk/d/tables/t2") return Response.json(RANKED);
    if (url === "/read/desk/d/tables/t3") return Response.json(running.body, { status: running.status });
    if (url === "/read/plugins") return Response.json(PLUGINS);
    return url === "/read/ui/settings" ? Response.json({}) : Response.json({ error: "not_found" }, { status: 404 });
  }) as typeof fetch;
});
afterAll(() => {
  globalThis.fetch = real;
});
beforeEach(() => {
  posts.length = 0;
  reads.length = 0;
  refusals.clear();
  queryClient.clear();
  queryClient.setQueryData(["read", "ui"], { display_tz: "America/New_York" });
  queryClient.setQueryData(["read", `${CHART}/view`], { symbol: "equity:QRV" });
  queryClient.setQueryData(["read", LAYOUT], { panes: [{ paneId: 7, kind: "taji.table", props: PROPS }] });
});

/** The pane as the canvas hands it its props: off its layout row, so a patch to the row redraws it. */
function Host() {
  const props = useNode<{ panes: { paneId: number; props?: unknown }[] }>(LAYOUT).data?.panes.find((one) => one.paneId === 7)?.props;
  return <StockTable deskId="d" chart={CHART} place="d/7" paneId={7} props={props} active maximized={false} onMaximize={null} linked={false} />;
}
async function mount(props: TableProps = PROPS) {
  queryClient.setQueryData(["read", LAYOUT], { panes: [{ paneId: 7, kind: "taji.table", props }] });
  const host = await mountIn(
    <QueryClientProvider client={queryClient}>
      <Host />
    </QueryClientProvider>,
  );
  await until(() => host.querySelector("tbody tr td") !== null);
  await answered(queryClient);
  return host;
}
const order = (host: HTMLElement) => [...host.querySelectorAll("tbody tr")].map((tr) => tr.querySelector("td")!.textContent);
const head = (host: HTMLElement, name: string) => [...host.querySelectorAll("th")].find((th) => th.textContent === name)!;
const RANKED_PROPS: TableProps = { source: { table: "t2" }, columns: [], sort: null };
/** The `name` column head's menu opened, its Add to watchlist pressed. */
async function addToWatchlist(host: HTMLElement, name: string) {
  await press(host.querySelector(`[aria-label="${name} column menu"]`)!);
  await until(() => document.querySelector('[data-eid="stock.table.add_to_watchlist"]') !== null);
  await press(document.querySelector('[data-eid="stock.table.add_to_watchlist"]')!);
}

test("the stored table is read off its route on the desk", async () => {
  const host = await mount();
  expect(reads).toContain("/read/desk/d/tables/t1");
  expect(order(host)).toEqual(["QRV", "ZLM"]);
});

test("a sort of the table over a card is this look's alone: the card's props are never posted over", async () => {
  const card = { study: "s1", table: "t1" };
  const host = await mountIn(
    <QueryClientProvider client={queryClient}>
      <Card deskId="d" chart={CHART} place="d/7" paneId={7} props={card} active maximized={false} onMaximize={null} linked={false} />
    </QueryClientProvider>,
  );
  await until(() => order(host).length === 2);
  await answered(queryClient);
  await press(head(host, "Last").querySelector("button.th-sort")!);
  expect(head(host, "Last").getAttribute("aria-sort")).toBe("ascending");
  expect(order(host)).toEqual(["ZLM", "QRV"]);
  expect(posts).toEqual([]);
});

/** `t3` as its run left it after `done` of 8 symbols, the kernel's `changed` frame heard. */
async function readTo(done: number, stored = false) {
  const names = ["QRV", "ZLM", "ABK", "CDL", "EFM", "GHN", "IJP", "KLQ"];
  const rows = names.slice(0, done).map((name) => ({ symbol: `equity:${name}`, cells: STORED.rows[0]!.cells }));
  const gaps = [{ symbol: "equity:ZLM", why: "no filing states it", tried: [], need: null, would: [] }] as unknown as StoredTable["gaps"];
  running = { status: 200, body: { ...STORED, id: "t3", rows, gaps, reading: stored ? null : { done, of: 8 } } satisfies StoredTable };
  await act(async () => invalidate("desk/d/tables/t3"));
}
const READING_PROPS: TableProps = { source: { table: "t3" }, columns: [], sort: null };
const headLine = (host: HTMLElement) => host.querySelector('[data-eid="stock.table.head"]')?.textContent;

test("a running table draws its rows as they land under how far it has read, its caveats once every row is in", async () => {
  await readTo(0);
  const host = await mount(READING_PROPS);
  const [line, region] = [host.querySelector('[data-eid="stock.table.head"]')!, host.querySelector("table")!];
  expect(headLine(host)).toBe("0 of 8 read");
  expect(host.querySelector("tbody")!.textContent).toBe("");
  await readTo(1);
  await until(() => order(host).length === 1 && order(host)[0] === "QRV");
  expect(headLine(host)).toBe("1 of 8 read");
  await readTo(3);
  await until(() => order(host).length === 3);
  expect(order(host)).toEqual(["QRV", "ZLM", "ABK"]);
  expect(headLine(host)).toBe("3 of 8 read");
  expect(host.querySelector(".stk-caveats")).toBeNull();
  await readTo(8, true);
  await until(() => order(host).length === 8);
  expect(headLine(host)).toBe(`8 rows · Computed ${asOfIn("America/New_York")(NOW)}`);
  expect(host.querySelector(".stk-caveats")).not.toBeNull();
  // Compared here: a miss would print the document.
  expect(host.querySelector('[data-eid="stock.table.head"]') === line && host.querySelector("table") === region).toBe(true);
});

test("a running table that fails says why in the kernel's words, not how far it had read", async () => {
  await readTo(3);
  const host = await mount(READING_PROPS);
  const reason = "no node at desk/d/tables/t3: the disk is full";
  running = { status: 404, body: { error: "no_node", reason } };
  await act(async () => invalidate("desk/d/tables/t3"));
  await until(() => host.querySelector('[data-eid="stock.table.unserved"]') !== null);
  // The sentence reads who else serves it.
  await answered(queryClient);
  expect(host.querySelector('[data-eid="stock.table.unserved"]')!.textContent).toContain("the disk is full");
  expect(headLine(host)).toBeUndefined();
});

test("a stored table never computed draws the pending line, not a time from 0", async () => {
  queryClient.setQueryData(["read", "desk/d/tables/t0"], { ...STORED, id: "t0", computed_utc: 0, rows: [] });
  const host = await mountIn(
    <QueryClientProvider client={queryClient}>
      <StockTable deskId="d" chart={CHART} place="d/7" paneId={7} props={{ ...PROPS, source: { table: "t0" } }} active maximized={false} onMaximize={null} linked={false} />
    </QueryClientProvider>,
  );
  await until(() => host.querySelector('[data-eid="stock.table.pending"]') !== null);
  expect(host.querySelector('[data-eid="stock.table.pending"]')?.textContent).toBe("Not computed yet");
  expect(host.querySelector('[data-eid="stock.table.head"]')).toBeNull();
});

test("a head's click posts the whole props with the new sort, drawn before the kernel answers; the third clears it", async () => {
  const host = await mount();
  const button = head(host, "Last").querySelector("button.th-sort")!;
  await press(button);
  await until(() => order(host)[0] === "ZLM");
  expect(order(host)).toEqual(["ZLM", "QRV"]);
  expect(head(host, "Last").getAttribute("aria-sort")).toBe("ascending");
  await until(() => posts.length === 1);
  expect(posts[0]).toEqual({ path: "desk/d/layout/set_props", body: { pane: 7, props: { ...PROPS, sort: { column: "last", dir: "asc" } } } });
  await press(button);
  await until(() => posts.length === 2);
  expect(posts[1]!.body).toEqual({ pane: 7, props: { ...PROPS, sort: { column: "last", dir: "desc" } } });
  expect(order(host)).toEqual(["QRV", "ZLM"]);
  await press(button);
  await until(() => posts.length === 3);
  expect(posts[2]!.body).toEqual({ pane: 7, props: PROPS });
  expect(head(host, "Last").getAttribute("aria-sort")).toBeNull();
});

test("a row's symbol is its button: it sets the followed chart's symbol, and the chart's row is the current one", async () => {
  const host = await mount();
  const rows = host.querySelectorAll("tbody tr");
  expect(rows[0]!.getAttribute("aria-current")).toBe("true");
  await press(rows[1]!.querySelector("button.row-go")!);
  await until(() => posts.length === 1);
  expect(posts[0]).toEqual({ path: `${CHART}/set_symbol`, body: { symbol: "equity:ZLM" } });
  expect(host.querySelectorAll("tbody tr")[1]!.getAttribute("aria-current")).toBe("true");
});

test("a cell takes focus and carries who served it, when it was known and how the column is computed", async () => {
  const host = await mount();
  const asOf = asOfIn("America/New_York");
  const [first, second] = [...host.querySelectorAll<HTMLElement>("tbody .stk-cell")];
  first!.focus();
  expect(document.activeElement).toBe(first!);
  expect(first!.getAttribute("data-tip")).toBe(["From yahoo", `Known at ${asOf(NOW - 60)}`, "bars' last close knowable by computed_utc."].join("\n"));
  expect(second!.getAttribute("data-tip")?.split("\n")[0]).toBe("Worked out by Taji");
});

test("a row's Ask mentions the row under its pane's path with its cells and stamps as text, and sets no symbol", async () => {
  const host = await mount();
  const asked: [string, string, string][] = [];
  const unbind = bindShell({ mention: (path, name, text) => void asked.push([path, name, text]) });
  try {
    await press(host.querySelectorAll("tbody tr")[1]!.querySelector<HTMLElement>('[data-eid="stock.table.ask"]')!);
  } finally {
    unbind();
  }
  const [path, name, text] = asked[0]!;
  expect(asked).toHaveLength(1);
  expect(path).toBe("desk/d/layout/panes/7/rows/equity:ZLM");
  expect(name).toBe("ZLM · table row");
  expect(JSON.parse(text)).toEqual({
    symbol: "equity:ZLM",
    cells: [{ column: "Last", value: "9.50", stamps: ["Worked out by Taji", `Known at ${asOfIn("America/New_York")(NOW - 120)}`, "bars' last close knowable by computed_utc."] }],
  });
  expect(posts).toEqual([]);
});

test("a column a Desk custom computed wears the word yours in its head, its said among each cell's stamps", async () => {
  const host = await mount(RANKED_PROPS);
  const tilt = head(host, "Tilt yours");
  expect(tilt.querySelector(".stk-yours")!.textContent).toBe("yours");
  expect(tilt.querySelector("button.th-sort")!.textContent).toBe("Tilt");
  const cell = host.querySelectorAll("tbody tr")[0]!.querySelectorAll<HTMLElement>(".stk-cell")[1]!;
  expect(cell.getAttribute("data-tip")!.split("\n")).toContain(SAID);
});

test("a column with no origin wears nothing beside its words", async () => {
  const host = await mount(RANKED_PROPS);
  for (const name of ["Last", "Score"]) expect(head(host, name).querySelector(".stk-yours")).toBeNull();
  const last = host.querySelectorAll("tbody tr")[0]!.querySelector<HTMLElement>(".stk-cell")!;
  expect(last.getAttribute("data-tip")).not.toContain("written on this desk");
});

test("Add to watchlist posts the stored table's column as `add`, without reading the watchlist; the score column adds rank", async () => {
  const host = await mount(RANKED_PROPS);
  await addToWatchlist(host, "Tilt");
  await until(() => posts.length === 1);
  expect(posts[0]).toEqual({ path: "desk/d/watchlist/set", body: { add: [{ tool: { table: "t2", column: "tilt" } }] } });
  expect(reads).not.toContain("/read/desk/d/watchlist");
  await addToWatchlist(host, "Score");
  await until(() => posts.length === 2);
  expect(posts[1]!.body).toEqual({ add: [{ tool: { table: "t2", column: "rank" } }] });
});

test("a refused Add to watchlist says the kernel's sentence", async () => {
  refusals.set("desk/d/watchlist/set", { status: 400, body: { error: "too_many", reason: "a watchlist adds at most six columns" } });
  const host = await mount(RANKED_PROPS);
  await addToWatchlist(host, "Last");
  await until(() => host.querySelector(".stk-said")?.textContent !== "");
  expect(host.querySelector(".stk-said")!.textContent).toBe("A watchlist adds at most six columns");
});

const TAPE: TableProps = { source: { product: "taji-orderflow.prints", words: { symbols: "future:NQZ26" } }, columns: [], sort: null };
const BODY = { rows: [{ ts_utc: NOW, ts_ms: 0, symbol: "future:NQZ26", price: "101.5", size: 3, side: 1 }], provider: null, lapsed: null, lost: 0 };
const gets = (product: string) => sent.filter((one) => one.type === "get" && (one as { product?: string }).product === product);
const streams = () => sent.filter((one) => one.type === "stream");
const frame = (header: object, arrow?: Uint8Array) => act(async () => live().frame(header, arrow));

/** The table over `props` on a real-looking socket: its first read answered with `BODY`; `hide` unmounts it. */
async function shown(props: TableProps, body: object = BODY) {
  install();
  sent.length = 0;
  function Shown() {
    const [on, set] = useState(true);
    return (
      <>
        <button data-eid="hide" onClick={() => set(false)} />
        {on && <StockTable deskId="d" chart={CHART} place="d/7" paneId={7} props={props} active maximized={false} onMaximize={null} linked={false} />}
      </>
    );
  }
  const host = await mountIn(
    <QueryClientProvider client={queryClient}>
      <Shown />
    </QueryClientProvider>,
  );
  const product = (props.source as { product: string }).product;
  await until(() => gets(product).length > 0);
  await frame({ type: "json", id: gets(product).at(-1)!.id, body });
  await until(() => host.querySelector("tbody tr td") !== null);
  return host;
}

test("a table of a live tape asks its stream once, rereads after a push at most once a second, and stops the stream when unmounted", async () => {
  const host = await shown(TAPE);
  await quiet(() => String(streams().length));
  expect(streams().map((one) => [one.product, one.symbols])).toEqual([["taji-orderflow.prints", ["future:NQZ26"]]]);
  const id = streams()[0]!.id;
  const push = () => frame({ type: "rows", id, history: false }, ROW_ARROWS["get/trades"]({ rows: [{ symbol: "NQZ26", price: "101.5", size: "1" }] }));
  expect(gets("taji-orderflow.prints")).toHaveLength(1);
  // The once-a-second throttle runs on the test's clock.
  fakeTimers(NOW * 1000);
  try {
    await push();
    expect(gets("taji-orderflow.prints")).toHaveLength(2);
    for (let i = 0; i < 5; i++) await push();
    await act(async () => void jest.advanceTimersByTime(999));
    expect(gets("taji-orderflow.prints")).toHaveLength(2);
    await act(async () => void jest.advanceTimersByTime(1));
    expect(gets("taji-orderflow.prints")).toHaveLength(3);
  } finally {
    jest.useRealTimers();
  }
  await press(host.querySelector('[data-eid="hide"]')!);
  await until(() => sent.some((one) => one.type === "unsubscribe" && one.id === id));
});

test("three rows of one symbol, two in one second, are asked about under three paths", async () => {
  const row = (ts_utc: number) => ({ ts_utc, ts_ms: 0, symbol: "future:NQZ26", price: "101.5", size: 3, side: 1 });
  const host = await shown(TAPE, { ...BODY, rows: [row(NOW), row(NOW), row(NOW + 1)] });
  const asked: string[] = [];
  const unbind = bindShell({ mention: (path) => void asked.push(path) });
  try {
    for (const tr of host.querySelectorAll("tbody tr")) await press(tr.querySelector<HTMLElement>('[data-eid="stock.table.ask"]')!);
  } finally {
    unbind();
  }
  expect(asked).toHaveLength(3);
  expect(new Set(asked).size).toBe(3);
});

test("a table of a product with history asks no stream", async () => {
  await shown({ source: { product: "taji.sessions", words: { symbols: "future:NQZ26" } }, columns: [], sort: null });
  await quiet(() => String(streams().length));
  expect(streams()).toEqual([]);
});

test("a product's row served with its ticker alone moves the chart to the item asked", async () => {
  const row = (symbol: string) => ({ symbol, start_dt: NOW, close: "9.55" });
  const host = await shown({ source: { product: "bars", words: { symbols: "equity:QRV,equity:ZLM", timeframe: "D" } }, columns: [{ column: "close" }], sort: null }, { ...BODY, rows: [row("QRV"), row("ZLM")] });
  const rows = host.querySelectorAll("tbody tr");
  expect(rows[0]!.getAttribute("aria-current")).toBe("true");
  await press(rows[1]!.querySelector("button.row-go")!);
  await until(() => posts.length === 1);
  expect(posts[0]).toEqual({ path: `${CHART}/set_symbol`, body: { symbol: "equity:ZLM" } });
});
