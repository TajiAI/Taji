import { afterEach, beforeEach, expect, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { registerDom, until } from "@taji/kit/test/dom";
import { bindShell, install } from "@taji/plugin/test";
import { chooseBook, queryClient } from "@taji/plugin/window";
import { Refused, type ChainBody, type ChainRow, type PaneProps } from "@taji/plugin";
import { setTransport } from "../../../packages/plugin/state/transport";
import chain from "./plugin";

// `fork.tsx` is typed against the frame API by the kernel's check, not this tsconfig (it excludes it): a path tsc does not follow.
const FORK = "./fork";
const fork: typeof chain = (await import(FORK)).default;

registerDom();
globalThis.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
} as unknown as typeof ResizeObserver;
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const roots: ReturnType<typeof createRoot>[] = [];
afterEach(async () => {
  await act(async () => roots.splice(0).forEach((root) => root.unmount()));
  document.body.innerHTML = "";
});

const CHART = "desk/d/chart/2";
const ITEM = "equity:SPY";
const EXPIRY = { expiry: "2026-11-20", root: "SPY", dte: 3 };
const row = (strike: number, right: "call" | "put") =>
  ({ contract: `SPY261120${right === "call" ? "C" : "P"}${strike}`, root: "SPY", expiry: "2026-11-20", strike: String(strike), right, listed: true, bid: "1.10", ask: "1.20", last: "1.15", delta: "0.5", iv: "0.2", volume: 10, open_interest: 100, computed: [] }) as unknown as ChainRow;

async function drawn(node: React.ReactNode, client = new QueryClient()) {
  install();
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  roots.push(root);
  await act(async () => root.render(<QueryClientProvider client={client}>{node}</QueryClientProvider>));
  return host;
}

const PAPER = "alpaca_paper_0000000";
const CALL = "SPY261120C00600000";
const occ = (strike: number, right: "call" | "put") => `SPY261120${right === "call" ? "C" : "P"}${String(strike * 1000).padStart(8, "0")}`;
const quote = (strike: number, right: "call" | "put") => ({ ...row(strike, right), contract: occ(strike, right), bid: "1.00", ask: "1.10", mid: "1.05" }) as unknown as ChainRow;

let reads: Record<string, unknown> = {};
let posts: { path: string; body: Record<string, unknown>; headers: unknown }[] = [];
const realFetch = globalThis.fetch;
beforeEach(() => {
  reads = {
    ui: { stage: "paper" },
    link: { accounts: [{ id: PAPER, brokerage: "alpaca", alias: "Alpaca paper ····0000", tail: "0000", live: false, bound: true, state: "bound", classes: ["equity", "option"] }] },
  };
  posts = [];
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const path = String(input);
    if (!init?.method) return path.slice("/read/".length) in reads ? Response.json(reads[path.slice("/read/".length)]) : new Promise<Response>(() => {});
    posts.push({ path, body: JSON.parse(String(init.body ?? "{}")) as Record<string, unknown>, headers: init.headers });
    return Response.json({});
  }) as typeof fetch;
  chooseBook(PAPER, "paper");
});
afterEach(() => {
  globalThis.fetch = realFetch;
  queryClient.clear();
});

/** The fork's pane, linked to a chart on SPY, over the window's own store with the kernel's nodes seated. */
async function pane() {
  install();
  for (const [path, node] of Object.entries(reads)) queryClient.setQueryData(["read", path], node);
  const symbols = encodeURIComponent(ITEM);
  queryClient.setQueryData(["read", `${CHART}/view`], { symbol: ITEM });
  queryClient.setQueryData(["data", `get/chains?symbols=${symbols}&strikes=0`], { spot: 600.5, expiries: [EXPIRY], rows: [], snapshot: null } satisfies ChainBody);
  const rows = [599, 600, 601].flatMap((strike) => [quote(strike, "call"), quote(strike, "put")]);
  queryClient.setQueryData(["data", `get/chains?symbols=${symbols}&expiry=2026-11-20&root=SPY`], { spot: 600.5, expiries: [EXPIRY], rows, snapshot: null } satisfies ChainBody);
  const Body = fork.panes![0]!.Body;
  const host = await drawn(<Body {...({ chart: CHART, linked: true } as PaneProps)} />, queryClient);
  await until(() => host.querySelector(".ox-row") !== null);
  return host;
}
const cell = (host: HTMLElement, q: "bid" | "ask") => host.querySelector<HTMLButtonElement>(`[data-eid="options.${q}"][data-occ="${CALL}"]`)!;

test("the fork says above its table, outside it, that a bid or ask stages in the ticket and sending is the person's", async () => {
  const host = await pane();
  const note = host.querySelector('[data-eid="options.fork.note"]') as HTMLElement;
  expect(note.textContent).toBe("Bid and Ask stage in your ticket; sending is yours there.");
  expect(note.classList.contains("oxs")).toBe(true);
  const table = host.querySelector('[data-eid="options.table"]')!;
  expect(table.contains(note)).toBe(false);
  expect(note.compareDocumentPosition(table) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
});

test("an Ask stages a one-leg buy on the picked option account and says so; a Bid a sell; nothing is placed", async () => {
  const host = await pane();
  await act(async () => cell(host, "ask").click());
  await until(() => host.textContent!.includes("Staged in your ticket"));
  await act(async () => cell(host, "bid").click());
  await until(() => posts.length === 2);
  expect(posts.map((one) => one.path)).toEqual([`/verb/trading/${PAPER}/draft/stage`, `/verb/trading/${PAPER}/draft/stage`]);
  expect(posts.map((one) => [one.body.side, one.body.symbol, one.body.price, one.body.live])).toEqual([
    ["buy", `option:${CALL}`, "1.10", false],
    ["sell", `option:${CALL}`, "1.00", false],
  ]);
  expect(posts.some((one) => one.path.endsWith("/draft/place"))).toBe(false);
});

test("with no account at the stage that trades options, a Bid or Ask says so and posts nothing", async () => {
  reads.link = { accounts: [{ id: "alpaca_paper_1", brokerage: "alpaca", alias: "Stocks", tail: "0001", live: false, bound: true, state: "bound", classes: ["equity"] }] };
  const host = await pane();
  await act(async () => cell(host, "ask").click());
  await until(() => host.textContent!.includes("No paper account trades options"));
  expect(posts).toEqual([]);
});

test("a symbol the linked chart refuses is said in the kernel's words on the host's note", async () => {
  const said: string[] = [];
  const quiet = { read: () => new Promise(() => {}), openSocket: () => ({ send() {}, close() {} }), picked: () => () => {} };
  setTransport({
    ...quiet,
    pickSymbol: async () => "equity:NOPE",
    setChartSymbol: async () => Promise.reject(new Refused(`${CHART}/set_symbol`, 404, { error: "unknown_symbol", reason: "no provider lists NOPE" })),
    say: (note: string) => void said.push(note),
  } as never);
  try {
    const host = await pane();
    await act(async () => host.querySelector<HTMLElement>('[data-eid="options.underlying"]')!.click());
    await until(() => said.length > 0);
    expect(said).toEqual(["404 · unknown_symbol: no provider lists NOPE"]);
  } finally {
    setTransport(null);
  }
});

test("each mode renders on the kernel's nodes: Builder, Finder, Volatility and Volume under the mode switch", async () => {
  const host = await pane();
  const modes = [...host.querySelectorAll<HTMLElement>('[data-eid^="options.mode."]')].map((one) => one.textContent);
  expect(modes).toEqual(["Chain", "Strategy builder", "Strategy finder", "Volatility", "Volume"]);
  const open = async (mode: string, eid: string) => {
    await act(async () => host.querySelector<HTMLElement>(`[data-eid="options.mode.${mode}"]`)!.click());
    await until(() => host.querySelector(`[data-eid="${eid}"]`) !== null);
    expect(host.querySelector('[data-eid="options.fork.note"]') === null).toBe(mode !== "chain");
  };
  await open("builder", "options.builder");
  await open("finder", "options.finder");
  await open("volatility", "options.volatility");
  await open("volume", "options.volume");
  await open("chain", "options.fork.note");
});

test("in a window with no composer, the Fork act says to open the Agent panel", async () => {
  const said: string[] = [];
  const unbind = bindShell({ say: (note: string) => void said.push(note) } as never);
  try {
    const Tools = chain.panes![0]!.Tools!;
    const host = await drawn(<Tools {...({ chart: null, linked: false } as PaneProps)} />);
    await act(async () => (host.querySelector('[data-eid="options.fork"]') as HTMLElement).click());
    await until(() => said.length > 0);
    expect(said).toEqual(["Open the Agent panel to ask."]);
  } finally {
    unbind();
  }
});
