import { afterEach, expect, test } from "bun:test";
import { dayQuotesArrow, fixture as kernel, install, live, sent } from "@taji/plugin/test";
import { registerDom } from "@taji/kit/test/dom";

registerDom();
globalThis.fetch = (async () => new Response("{}")) as unknown as typeof fetch;
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { queryClient } = await import("@taji/plugin/window");
const { default: Watchlist } = await import("./Watchlist");

const fixture = kernel<{ rows: { symbol: string; instrument: { item: string } }[] }>("wire/desk-watchlist.json");
const PATH = "desk/d/watchlist";
const tick = () => new Promise((wake) => setTimeout(wake, 5));

/** An equity row on the kernel's AAPL row, its change % the node's own `pct`. */
const equity = (ticker: string, pct: string) => ({
  ...fixture.rows[0]!,
  symbol: `equity:${ticker}`,
  instrument: { ...fixture.rows[0]!.instrument, item: `equity:${ticker}` },
  ext_change: null,
  ext_change_pct: null,
  change_pct: pct,
});
const node = (pcts: Record<string, string>) => ({
  ...fixture,
  columns: ["last", "change", "change_pct"],
  lists: [{ name: "Watchlist", symbols: Object.keys(pcts).length }],
  rows: Object.entries(pcts).map(([ticker, pct]) => equity(ticker, pct)),
});

/** One quote frame on `ticker`'s stream: its day's change % as `pct`, its last `last`. */
async function quote(ticker: string, pct: string, last = "10") {
  const ask = sent.find((one) => one.type === "stream" && one.symbols?.[0] === `equity:${ticker}`)!;
  const day = { symbol: ticker, last, prev_close: "10", change: "0", change_pct: pct, session: "regular", session_change: null, session_change_pct: null, next: null };
  await act(async () => {
    live().frame({ type: "rows", id: ask.id }, dayQuotesArrow([day]));
    await tick();
  });
}

let root: ReturnType<typeof createRoot> | null = null;
/** The panel mounted over the kernel's node with `pcts`' symbols and their change %. */
async function mount(pcts: Record<string, string>) {
  install();
  queryClient.setQueryData(["read", PATH], node(pcts));
  // Served up front: its fetch would answer after the mount's act, an update outside it.
  queryClient.setQueryData(["read", "link"], {});
  queryClient.setDefaultOptions({ queries: { staleTime: Infinity } });
  const host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  await act(async () =>
    root!.render(
      <QueryClientProvider client={queryClient}>
        <Watchlist deskId="d" chart={null} />
      </QueryClientProvider>,
    ),
  );
  // Past SymbolSearch's 150 ms pause, whose timer sets state: it starts at the commit above (an async act renders once
  // its callback returns), so it fires inside this act however slow the machine.
  await act(async () => void (await new Promise((wake) => setTimeout(wake, 200))));
}
afterEach(async () => {
  await act(async () => root?.unmount());
  root = null;
  document.body.innerHTML = "";
  queryClient.clear();
  sent.length = 0;
});

const order = () => [...document.querySelectorAll<HTMLElement>('[data-eid="watchlist.row"]')].map((row) => row.dataset.symbol!.replace("equity:", ""));
const head = () => [...document.querySelectorAll<HTMLButtonElement>(".wl-colname")].find((button) => button.textContent === "Chg%")!;
const click = (element: Element) => act(async () => (element as HTMLElement).click());

test("ticks change figures, never order: a sorted head holds its rows, says so, and a click on it re-sorts", async () => {
  await mount({ AAA: "3", BBB: "1", CCC: "2" });
  for (const [ticker, pct] of [["AAA", "3"], ["BBB", "1"], ["CCC", "2"]] as const) await quote(ticker, pct);
  await click(head());
  expect(order()).toEqual(["BBB", "CCC", "AAA"]);
  expect(head().hasAttribute("data-held")).toBe(false);
  await quote("AAA", "-5");
  expect(order()).toEqual(["BBB", "CCC", "AAA"]);
  expect(head().dataset.tip).toBe("Held as sorted: click to re-sort");
  expect(head().closest("[role=columnheader]")!.getAttribute("aria-sort")).toBe("ascending");
  await click(head());
  expect(order()).toEqual(["AAA", "BBB", "CCC"]);
  expect(head().hasAttribute("data-held")).toBe(false);
  expect(head().closest("[role=columnheader]")!.getAttribute("aria-sort")).toBe("ascending");
});

test("a day that comes after the click moves no row: the head goes stale and a click re-sorts", async () => {
  await mount({ AAA: "3", BBB: "1", CCC: "2" });
  await click(head());
  // The node's own figures order the rows until a day says otherwise.
  expect(order()).toEqual(["BBB", "CCC", "AAA"]);
  await quote("AAA", "0.5");
  expect(order()).toEqual(["BBB", "CCC", "AAA"]);
  expect(head().dataset.tip).toBe("Held as sorted: click to re-sort");
  await click(head());
  expect(order()).toEqual(["AAA", "BBB", "CCC"]);
  expect(head().hasAttribute("data-held")).toBe(false);
});

test("a symbol added under a held sort takes its sorted place and the other rows keep theirs", async () => {
  await mount({ AAA: "3", BBB: "1", CCC: "2" });
  for (const [ticker, pct] of [["AAA", "3"], ["BBB", "1"], ["CCC", "2"]] as const) await quote(ticker, pct);
  await click(head());
  await quote("AAA", "-5");
  expect(order()).toEqual(["BBB", "CCC", "AAA"]);
  await act(async () => {
    queryClient.setQueryData(["read", PATH], node({ AAA: "3", BBB: "1", CCC: "2", DDD: "1.5" }));
    await tick();
  });
  expect(order()).toEqual(["BBB", "DDD", "CCC", "AAA"]);
});

test("another list under the same sort starts fresh: the agent's pick carries no held order over", async () => {
  await mount({ AAA: "3", BBB: "1", CCC: "2" });
  for (const [ticker, pct] of [["AAA", "3"], ["BBB", "1"], ["CCC", "2"]] as const) await quote(ticker, pct);
  await click(head());
  await quote("AAA", "-5");
  expect(order()).toEqual(["BBB", "CCC", "AAA"]);
  await act(async () => {
    queryClient.setQueryData(["read", PATH], { ...node({ AAA: "3", BBB: "1", CCC: "2" }), name: "Other", lists: [{ name: "Other", symbols: 3 }] });
    await tick();
  });
  expect(order()).toEqual(["AAA", "BBB", "CCC"]);
  expect(head().hasAttribute("data-held")).toBe(false);
});

const picked = () => document.querySelector('[data-eid="watchlist.row"][aria-selected="true"]')?.getAttribute("data-symbol")?.replace("equity:", "");
const grid = () => document.querySelector<HTMLElement>('[role="grid"]')!;

test("Remove on the selected row selects the row that takes its place, else the one before, and the grid keeps the focus", async () => {
  await mount({ AAA: "3", BBB: "1", CCC: "2" });
  await click(document.querySelector('[data-symbol="equity:BBB"]')!);
  expect(picked()).toBe("BBB");
  await click(document.querySelector('[aria-label="Remove BBB"]')!);
  expect(order()).toEqual(["AAA", "CCC"]);
  expect(picked()).toBe("CCC");
  expect(document.activeElement).toBe(grid());
  await click(document.querySelector('[aria-label="Remove CCC"]')!);
  expect(order()).toEqual(["AAA"]);
  expect(picked()).toBe("AAA");
  expect(document.activeElement).toBe(grid());
});

const said = () => document.querySelector<HTMLElement>(".said-unseen")!;

test("a head click says the sort, a held head's re-sort says it again, and a tick says nothing", async () => {
  await mount({ AAA: "3", BBB: "1", CCC: "2" });
  for (const [ticker, pct] of [["AAA", "3"], ["BBB", "1"], ["CCC", "2"]] as const) await quote(ticker, pct);
  expect(said().textContent).toBe("");
  await click(head());
  expect(said().textContent).toBe("Sorted by Chg%, ascending");
  const line = said().firstChild;
  await quote("AAA", "-5");
  expect(said().firstChild).toBe(line);
  await click(head());
  expect(said().textContent).toBe("Sorted by Chg%, ascending");
  expect(said().firstChild).not.toBe(line);
  await click(head());
  expect(said().textContent).toBe("Sorted by Chg%, descending");
});

test("the grid says it multi-selects, and a row's Remove is no Tab stop (Delete is its key)", async () => {
  await mount({ AAA: "3", BBB: "1" });
  expect(grid().getAttribute("aria-multiselectable")).toBe("true");
  const removes = [...document.querySelectorAll('.wl-x[aria-label^="Remove "]')];
  expect(removes).toHaveLength(2);
  for (const one of removes) expect(one.getAttribute("tabindex")).toBe("-1");
});

const cue = (ticker: string) => document.querySelector<HTMLElement>(`[data-symbol="equity:${ticker}"] [data-col="last"] .tick`)?.dataset.tick;

test("a streamed last that moves cues its row's Last up or down; a frame that leaves it keeps the cue", async () => {
  await mount({ AAA: "1" });
  await quote("AAA", "1", "10");
  await quote("AAA", "1", "10.5");
  expect(cue("AAA")).toBe("up");
  await quote("AAA", "1", "10.25");
  expect(cue("AAA")).toBe("down");
  await quote("AAA", "2", "10.25");
  expect(cue("AAA")).toBe("down");
});
