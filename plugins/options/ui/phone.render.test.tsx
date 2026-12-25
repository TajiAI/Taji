// The chain on the phone: an Ask stages a buy and a Bid a sell through the chain's own draft posts, a second tap on a
// staged cell drops its leg, and Review opens the leg ticket in the kit sheet, its Submit the one commit.
import { afterEach, beforeEach, expect, test } from "bun:test";
import { registerDom, until } from "@taji/kit/test/dom";

registerDom();
// The phone: a touch screen under 700px wide, or `onSide`.
let onSide = false;
window.matchMedia = ((media: string) => ({ media, matches: media.includes("max-width") || (onSide && media.includes("max-height")), addEventListener() {}, removeEventListener() {} })) as unknown as typeof window.matchMedia;
globalThis.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
} as unknown as typeof ResizeObserver;
// happy-dom has no visual viewport, which the open sheet follows.
Object.defineProperty(globalThis, "visualViewport", { value: Object.assign(new EventTarget(), { height: 844, offsetTop: 0 }), configurable: true });

const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { install } = await import("@taji/plugin/test");
const { queryClient } = await import("@taji/plugin/window");
const { chooseBook } = await import("@taji/plugin/window");
const { default: ChainMode } = await import("./ChainMode");

const PAPER = "alpaca_paper_0000000";
const ITEM = "equity:SPY";
const EXPIRY = { expiry: "2026-11-20", root: "SPY", dte: 3 };
const occ = (strike: number, right: "call" | "put") => `SPY261120${right === "call" ? "C" : "P"}${String(strike * 1000).padStart(8, "0")}`;
const row = (strike: number, right: "call" | "put") => ({ contract: occ(strike, right), root: "SPY", expiry: "2026-11-20", strike: String(strike), right, listed: true, computed: [], bid: "1.00", ask: "1.10", mid: "1.05" });
const CALL = occ(600, "call");
/** One call bought on the draft, as the chain's Ask stages it. */
const BOUGHT = { rev: "r1", symbol: `option:${CALL}`, price: "1.10", spot: "600.00", qty: "1", side: "Buy", order_type: "limit", trail: null, pairs: [], risk_budget: null, notional: null, tif: "DAY", session: "regular" };
/** A put credit spread on the draft: the kernel's net is its credit. */
const SPREAD = { ...BOUGHT, symbol: ITEM, legs: [{ instrument: `option:${occ(600, "put")}`, side: "Buy", ratio: 1 }, { instrument: `option:${occ(601, "put")}`, side: "Sell", ratio: 1 }], net: { Credit: "0.42" } };

let reads: Record<string, unknown> = {};
let posts: { path: string; body: Record<string, unknown> }[] = [];
beforeEach(() => {
  reads = {
    ui: { stage: "paper" },
    link: { accounts: [{ id: PAPER, brokerage: "alpaca", alias: "Alpaca paper ····0000", tail: "0000", live: false, bound: true, state: "bound", classes: ["equity", "option"] }] },
    [`trading/${PAPER}/draft`]: null,
  };
  posts = [];
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const path = String(input);
    if (!init?.method) return path.slice("/read/".length) in reads ? Response.json(reads[path.slice("/read/".length)]) : new Promise<Response>(() => {});
    posts.push({ path, body: JSON.parse(String(init.body ?? "{}")) as Record<string, unknown> });
    return Response.json({});
  }) as typeof fetch;
  chooseBook(PAPER, "paper");
});

let unmount = async () => {};
afterEach(async () => {
  await unmount();
  unmount = async () => {};
  document.body.innerHTML = "";
  queryClient.clear();
});

const cell = (strike: number, right: "call" | "put", q: "bid" | "ask") => document.querySelector<HTMLButtonElement>(`[data-eid="options.${q}"][data-occ="${occ(strike, right)}"]`)!;
const posted = () => posts.map((one) => [one.path.slice(`/verb/trading/${PAPER}/`.length), one.body.side ?? null]);

async function phone(computed: string[] = []) {
  install();
  for (const [path, node] of Object.entries(reads)) queryClient.setQueryData(["read", path], node);
  const symbols = encodeURIComponent(ITEM);
  queryClient.setQueryData(["data", `get/chains?symbols=${symbols}&strikes=0`], { spot: 600.5, expiries: [EXPIRY], rows: [], provider: "one" });
  const rows = [599, 600, 601, 602].flatMap((strike) => [{ ...row(strike, "call"), iv: "0.2", computed }, row(strike, "put")]);
  queryClient.setQueryData(["data", `get/chains?symbols=${symbols}&expiry=2026-11-20&root=SPY`], { spot: 600.5, expiries: [EXPIRY], rows });
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  await act(async () =>
    root.render(
      <QueryClientProvider client={queryClient}>
        <ChainMode underlying={ITEM} onUnderlying={() => {}} />
      </QueryClientProvider>,
    ),
  );
  await until(() => cell(600, "call", "ask") !== null);
  unmount = () => act(async () => root.unmount());
}

test("on the phone an Ask stages a buy and a Bid a sell, each through the chain's draft post", async () => {
  await phone();
  expect(document.querySelector('[data-eid="options.head"]')).not.toBeNull();
  expect(document.querySelector(".ox-h2")).toBeNull();
  await act(async () => cell(600, "call", "ask").click());
  await act(async () => cell(601, "put", "bid").click());
  expect(posted()).toEqual([
    ["draft/stage", "buy"],
    ["draft/stage", "sell"],
  ]);
  expect(posts[0]!.body.symbol).toBe(`option:${CALL}`);
});

test("a second tap on the staged cell drops its leg", async () => {
  reads[`trading/${PAPER}/draft`] = BOUGHT;
  await phone();
  expect(cell(600, "call", "ask").getAttribute("aria-pressed")).toBe("true");
  await act(async () => cell(600, "call", "ask").click());
  expect(posted()).toEqual([["draft/clear", null]]);
});

test("Review opens the leg ticket in the sheet, its Submit the commit; Close keeps the legs", async () => {
  reads[`trading/${PAPER}/draft`] = BOUGHT;
  await phone();
  expect(document.querySelector("dialog.ksheet")?.hasAttribute("open")).toBe(false);
  await act(async () => document.querySelector<HTMLButtonElement>('[data-eid="options.draft.review"]')!.click());
  const sheet = document.querySelector<HTMLDialogElement>("dialog.ksheet")!;
  expect(sheet.open).toBe(true);
  expect(sheet.querySelector('[data-eid="options.ticket"]')).not.toBeNull();
  expect(sheet.querySelector('[data-eid="options.ticket.submit"]')!.hasAttribute("data-commit")).toBe(true);
  await act(async () => sheet.querySelector<HTMLButtonElement>('[data-eid="ph.sheet.close"]')!.click());
  expect(sheet.open).toBe(false);
  expect(posts.filter((one) => one.path.endsWith("/draft/clear"))).toEqual([]);
});

test("the draft's line names the structure, its second line the legs and the kernel's net", async () => {
  reads[`trading/${PAPER}/draft`] = SPREAD;
  await phone();
  const line = document.querySelector('[data-eid="options.draft.open"] .oxp-line')!;
  expect(line.querySelector("b")!.textContent).toBe("SPY Put Credit Spread");
  expect(line.querySelector('[data-eid="options.draft.net"]')!.textContent).toBe("2 legs · 0.42 credit");
});

test("the phone's head names the chain's provider beside its picks, and Taji on its side, where the IV it worked out shows", async () => {
  const source = () => document.querySelector('.oxp-picks [data-eid="options.source"]')?.textContent;
  await phone(["iv"]);
  expect(source()).toBe("one");
  await unmount();
  document.body.innerHTML = "";
  onSide = true;
  try {
    await phone(["iv"]);
    expect(source()).toBe("one and Taji");
    expect(document.querySelector<HTMLElement>('[data-eid="options.cell.call.iv"]')!.dataset.tip).toBe("Worked out by Taji");
  } finally {
    onSide = false;
  }
});
