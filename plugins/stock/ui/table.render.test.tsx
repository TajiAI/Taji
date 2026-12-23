import { expect, test } from "bun:test";
import { answered, mountIn, registerDom } from "@taji/kit/test/dom";
import { setProviders } from "@taji/kit/link/forms";
import type { StoredTable } from "@taji/kit/state/study";
import type { TableProps } from "./Table";

registerDom();
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { asOfIn } = await import("@taji/kit/state/time");
const { default: StockTable } = await import("./Table");

setProviders([{ id: "one", name: "One Data" }]);
const NOW = 1_796_398_200;
const asOf = asOfIn("America/New_York");
const cell = (value: number, provider: string | null = "yahoo", at_utc = NOW - 60) => ({ value, provider, at_utc });
const STORED: StoredTable = {
  id: "t1",
  spec: { as: null, universe: { list: ["equity:QRV", "equity:ZLM"] }, columns: ["last"], where: null, timeframe: null },
  rank: null,
  title: "Value screen",
  computed_utc: NOW,
  due: "close",
  columns: [
    { name: "last", label: "Last", unit: "price", how: "bars' last close knowable by computed_utc.", origin: null },
    { name: "change", label: "Change", unit: "fraction", how: "The last close over the prior close, less one.", origin: null },
    { name: "pe", label: "P/E", unit: "ratio", how: "fundamentals' pe_ratio: its latest row knowable by computed_utc.", origin: null },
    { name: "volume", label: "Volume", unit: "count", how: "bars' last volume.", origin: null },
  ],
  rows: [
    { symbol: "equity:QRV", cells: [cell(412.3), cell(0.0123, null), cell(24.31, "edgar", NOW - 86_400), cell(1_234_567)] },
    { symbol: "equity:ZLM", cells: [cell(0.5), cell(-0.004), null, cell(0)] },
  ],
  filtered: 0,
  gaps: [],
  assumed: [],
  reading: null,
};

/** The pane drawn with `props`, the stored table `t1`, no installed plugins (a product source's tape check) and the product reads `reads` answered; `stored` null leaves `t1` to the wire. */
function draw(props: unknown, { stored = STORED as StoredTable | null, reads = {} as Record<string, unknown> } = {}) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, retryOnMount: false, staleTime: Infinity } } });
  client.setQueryData(["read", "ui"], { display_tz: "America/New_York" });
  client.setQueryData(["read", "plugins"], []);
  if (stored) client.setQueryData(["read", "desk/d/tables/t1"], stored);
  for (const [path, body] of Object.entries(reads)) client.setQueryData(["read", path], body);
  return { client, host: mountIn(
    <QueryClientProvider client={client}>
      <StockTable deskId="d" chart={null} place="d/7" paneId={7} props={props} active maximized={false} onMaximize={null} linked={false} />
    </QueryClientProvider>,
  ) };
}
const drawn = (props: unknown, more?: Parameters<typeof draw>[1]) => draw(props, more).host;
/** The data columns: the last is the row's Ask. */
const heads = (host: HTMLElement) => [...host.querySelectorAll("th")].slice(0, -1).map((th) => th.textContent);
const grid = (host: HTMLElement) => [...host.querySelectorAll("tbody tr")].map((tr) => [...tr.querySelectorAll("td")].slice(0, -1).map((td) => td.textContent));

test("a scan's head says how many names its filter left out", async () => {
  const host = await drawn({ source: { table: "t1" } } satisfies TableProps, { stored: { ...STORED, filtered: 6 } });
  expect(host.querySelector('[data-eid="stock.table.head"]')?.textContent).toBe(`2 rows · 6 filtered out · Computed ${asOf(NOW)}`);
});

test("pane props of null draw one line and no table", async () => {
  const host = await drawn(null);
  expect(host.querySelector('[data-eid="stock.table.empty"]')?.textContent).toBe("No table yet: ask your agent for one");
  expect(host.querySelector("table")).toBeNull();
});

test("a stored table: every served column in its unit's format, numbers right-aligned, the computed time in the head", async () => {
  const host = await drawn({ source: { table: "t1" } } satisfies TableProps);
  expect(host.querySelector('[data-eid="stock.table.head"]')?.textContent).toBe(`2 rows · Computed ${asOf(NOW)}`);
  expect(heads(host)).toEqual(["Symbol", "Last", "Change", "P/E", "Volume"]);
  expect(grid(host)).toEqual([
    ["QRV", "412.30", "+1.23%", "24.31", "1,234,567"],
    ["ZLM", "0.5000", "−0.40%", "", "0"],
  ]);
  const second = host.querySelectorAll("tbody tr")[1]!.querySelectorAll("td");
  expect([...second].map((td) => td.classList.contains("n"))).toEqual([false, true, true, true, true, false]);
  // An unsourced cell holds nothing at all; a sourced zero is a figure.
  expect(second[3]!.childNodes.length).toBe(0);
  expect(second[4]!.textContent).toBe("0");
});

test("a stored table says what it could not source and what Taji assumed, as the card does; none, it says neither", async () => {
  const gaps = [{ symbol: "equity:ZLM", why: "too few bars", tried: [{ provider: "yahoo", why: "empty" }], need: { product: "bars", span: "history" }, would: ["massive"] }];
  const host = await drawn({ source: { table: "t1" } } satisfies TableProps, { stored: { ...STORED, gaps, assumed: [{ param: "lookback", value: [5, 20] }] } });
  expect(host.querySelector('[data-eid="stock.table.gaps"]')?.textContent).toBe("Not measuredZLM: too few bars; tried yahoo (empty); massive would serve it.");
  expect(host.querySelector('[data-eid="stock.table.assumed"]')?.textContent).toBe("Assumed: lookback 5, 20.");
  const bare = await drawn({ source: { table: "t1" } } satisfies TableProps);
  expect(bare.querySelector('[data-eid="stock.table.gaps"]')).toBeNull();
  expect(bare.querySelector('[data-eid="stock.table.assumed"]')).toBeNull();
});

test("a row's Ask is the kit's icon act, named for its row", async () => {
  const host = await drawn({ source: { table: "t1" } } satisfies TableProps);
  const ask = host.querySelector<HTMLElement>('tbody tr [data-eid="stock.table.ask"]')!;
  expect(ask.classList.contains("glass-ui-button")).toBe(true);
  expect([ask.getAttribute("aria-label"), ask.dataset.tip]).toEqual(["Ask the agent about QRV", "Ask the agent about this row"]);
});

test("props' columns pick, relabel and reformat the served ones in their order; an unserved name draws empty", async () => {
  const host = await drawn({ source: { table: "t1" }, columns: [{ column: "pe", label: "PE ratio" }, { column: "change", format: "ratio" }, { column: "yield", format: "percent" }] } satisfies TableProps);
  expect(heads(host)).toEqual(["Symbol", "PE ratio", "Change", "yield"]);
  expect(grid(host)).toEqual([
    ["QRV", "24.31", "0.01", ""],
    ["ZLM", "", "−0.00", ""],
  ]);
});

test("props' sort orders the rows and marks its head", async () => {
  const host = await drawn({ source: { table: "t1" }, sort: { column: "last", dir: "asc" } } satisfies TableProps);
  expect(grid(host).map((row) => row[0])).toEqual(["ZLM", "QRV"]);
  expect(host.querySelector('th[aria-sort="ascending"]')?.textContent).toBe("Last");
});

test("a product's rows: its columns as served but the kernel's stamps, a decimal's exact text, a time in the display zone, stamps on each cell", async () => {
  const read = "get/taji.sessions?symbols=equity%3AQRV&bar=5m";
  const body = {
    rows: [
      { ts_utc: NOW - 86_400, symbol: "equity:QRV", open: "411.50", gap_pct: 1.25, knowable_utc: NOW - 86_000, version: 1, recorded: false, stated: false },
      { ts_utc: NOW, symbol: "equity:QRV", open: "412.05", gap_pct: null, knowable_utc: NOW + 300, version: 1, recorded: false, stated: false },
    ],
    provider: null,
    lapsed: null,
    lost: 0,
    computed_by: { plugin: "taji", version: "0.1.0" },
    model: "The gap off the session's first regular bar.",
  };
  const props = { source: { product: "taji.sessions", words: { symbols: "equity:QRV", bar: "5m" } }, columns: [{ column: "ts_utc" }, { column: "open", format: "price" }, { column: "gap_pct", label: "Gap", format: "percent" }] } satisfies TableProps;
  const host = await drawn(props, { reads: { [read]: body } });
  expect(host.querySelector('[data-eid="stock.table.head"]')?.textContent).toBe(`2 rows · Updated ${asOf(NOW + 300)}`);
  expect(heads(host)).toEqual(["Symbol", "ts_utc", "open", "Gap"]);
  expect(grid(host)).toEqual([
    ["QRV", asOf(NOW - 86_400), "411.50", "+1.25%"],
    ["QRV", asOf(NOW), "412.05", ""],
  ]);
  const tip = host.querySelector("tbody tr td:nth-child(3) [data-tip]")!.getAttribute("data-tip");
  expect(tip).toBe(["Computed by taji 0.1.0", `As of ${asOf(NOW - 86_400)}`, `Known at ${asOf(NOW - 86_000)}`, "The gap off the session's first regular bar."].join("\n"));

  const all = await drawn({ source: props.source }, { reads: { [read]: body } });
  expect(heads(all)).toEqual(["Symbol", "ts_utc", "open", "gap_pct"]);
  expect(grid(all)[0]).toEqual(["QRV", asOf(NOW - 86_400), "411.50", "1.25"]);
});

test("a figure Taji worked out says so, one a provider served names it, in a stored table and a product's rows", async () => {
  const tips = (host: HTMLElement) => [...host.querySelectorAll("tbody .stk-cell")].map((cell) => cell.getAttribute("data-tip")!.split("\n")[0]);
  const stored = { ...STORED, columns: STORED.columns.slice(0, 3), rows: [{ symbol: "equity:QRV", cells: [cell(412.3, "one"), cell(0.0123, null), cell(24.31, "taji")] }] };
  expect(tips(await drawn({ source: { table: "t1" } }, { stored }))).toEqual(["From One Data", "Worked out by Taji", "Worked out by Taji"]);
  const body = { rows: ["one", "taji"].map((provider) => ({ symbol: "equity:QRV", pe_ratio: 24.31, provider })) };
  const props = { source: { product: "fundamentals", words: { symbols: "equity:QRV" } }, columns: [{ column: "pe_ratio" }] };
  expect(tips(await drawn(props, { reads: { "get/fundamentals?symbols=equity%3AQRV": body } }))).toEqual(["From One Data", "Worked out by Taji"]);
});

test("a read refused draws the kernel's reason, never an empty table", async () => {
  const send = globalThis.fetch;
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) =>
    String(input) === "/read/desk/d/tables/t1" ? Response.json({ error: "table", reason: "No table t1 on this desk" }, { status: 404 }) : send(input, init)) as typeof fetch;
  const { client, host: mounted } = draw({ source: { table: "t1" } } satisfies TableProps, { stored: null });
  const host = await mounted;
  await answered(client);
  globalThis.fetch = send;
  expect(host.querySelector('[data-eid="stock.table.unserved"]')?.textContent).toContain("No table t1 on this desk");
  expect(host.querySelector("table")).toBeNull();
});

test("time and dollars formats: HH:MM:SS in the display zone, a signed compact amount", async () => {
  const read = "get/taji-orderflow.prints?symbols=future%3ANQZ26";
  const body = { rows: [{ ts_utc: 1_796_398_200, symbol: "future:NQZ26", net: "1840000000" }, { ts_utc: 1_796_398_260, symbol: "future:NQZ26", net: "-2500000" }], provider: null, lapsed: null, lost: 0 };
  const props = { source: { product: "taji-orderflow.prints", words: { symbols: "future:NQZ26" } }, columns: [{ column: "ts_utc", format: "time" }, { column: "net", format: "dollars" }] } satisfies TableProps;
  const host = await drawn(props, { reads: { [read]: body } });
  expect(grid(host)).toEqual([["NQZ26", "10:30:00", "+$1.84B"], ["NQZ26", "10:31:00", "−$2.50M"]]);
});

test("a price prints at its row's instrument's own decimals, the row naming its item or its text alone", async () => {
  const of = (symbols: string, rows: object[]) => ({ [`get/bars?${new URLSearchParams({ symbols })}`]: { rows, provider: null, lapsed: null, lost: 0 } });
  const closes = async (symbols: string, rows: object[]) => grid(await drawn({ source: { product: "bars", words: { symbols } }, columns: [{ column: "close", format: "price" }] } satisfies TableProps, { reads: of(symbols, rows) })).map((row) => row.at(-1));
  expect(await closes("future:6EZ26", [{ symbol: "6EZ26", close: "1.08525" }])).toEqual(["1.08525"]);
  expect(await closes("equity:QRV,crypto:SHIB/USD", [{ symbol: "equity:QRV", close: "412.3" }, { symbol: "crypto:SHIB/USD", close: "0.00001234" }])).toEqual(["412.30", "0.00001234"]);
});

test("a line: the running column over three rows from the regular open; none without line", async () => {
  const words = { symbols: "future:NQZ26" };
  const open = "get/taji.sessions?symbols=future%3ANQZ26&limit=1";
  const run = "get/taji-orderflow.delta?symbols=future%3ANQZ26&every=60&from=1796380200&running=1";
  const rows = (ds: number[]) => ({ rows: ds.map((delta, i) => ({ ts_utc: 1_796_380_200 + 60 * i, symbol: "future:NQZ26", delta })), provider: null, lapsed: null, lost: 0 });
  const reads = { [open]: { rows: [{ ts_utc: 1_796_380_200 }] }, [run]: rows([10, 30, 20]), "get/taji-orderflow.delta?symbols=future%3ANQZ26": rows([10]) };
  const props = { source: { product: "taji-orderflow.delta", words }, line: { product: "taji-orderflow.delta", words, column: "delta" } } satisfies TableProps;
  const host = await drawn(props, { reads });
  const svg = host.querySelector("svg.stk-line")!;
  expect(svg.getAttribute("aria-label")).toBe("delta, 20");
  expect(svg.querySelector(".stk-stroke")!.getAttribute("d")).toBe("M0.00 92.00L50.00 8.00L100.00 50.00");
  const bare = await drawn({ source: props.source }, { reads });
  expect(bare.querySelector("svg.stk-line")).toBeNull();
});
