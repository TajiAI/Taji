// An index spread in the Strategy builder: its draft is on the index (`index:$SPX`), its legs on the index's own roots.
import { afterEach, beforeEach, expect, test } from "bun:test";
import { mountIn, press, quiet, registerDom, until } from "@taji/kit/test/dom";
import type { DraftNode, SpreadLeg } from "@taji/kit/trade/ticket";
import type { ChainBody, ChainRow } from "@taji/plugin";

registerDom("http://localhost/app/");
globalThis.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
} as unknown as typeof ResizeObserver;
const { QueryClientProvider } = await import("@tanstack/react-query");
const { install, queryClient } = await import("@taji/plugin/test");
const { chooseBook } = await import("@taji/plugin/window");
const { default: Builder } = await import("./Builder");
const { optionItem } = await import("./legs");

const ITEM = "index:$SPX";
const ACCOUNT = "taji_sim";
/** The third Friday lists both roots, the Monday after it the weekly alone. */
const [MONTHLY, WEEKLY, MONDAY] = [
  { expiry: "2026-11-20", root: "SPX", dte: 3, atm_strike: "6000" },
  { expiry: "2026-11-20", root: "SPXW", dte: 3, atm_strike: "6000" },
  { expiry: "2026-11-23", root: "SPXW", dte: 6, atm_strike: "6000" },
];
const EXPIRIES = [MONTHLY, WEEKLY, MONDAY];
type Listed = (typeof EXPIRIES)[number];
const occ = (on: Listed, strike: number) => `${on.root}${on.expiry.slice(2).replaceAll("-", "")}C${String(strike * 1000).padStart(8, "0")}`;
const leg = (on: Listed, strike: number, side: "Buy" | "Sell"): SpreadLeg => ({ instrument: optionItem({ root: on.root, expiry: on.expiry, strike: String(strike), right: "Call" }), side, ratio: 1 });
const VERTICAL = [leg(WEEKLY, 6000, "Buy"), leg(WEEKLY, 6010, "Sell")];
const DRAFT = { rev: "r1", symbol: ITEM, side: "Buy", qty: "1", legs: VERTICAL, net: { Debit: "4.00" } } as unknown as DraftNode;
const PRESET = { id: "long_call_spread", name: "Call debit spread", group: "directional", outlook: "bullish", legs: VERTICAL, net: "4.00", payoff: null, note: null };

let posts: { path: string; body: Record<string, unknown> }[] = [];
const realFetch = globalThis.fetch;
const chain = (rows: ChainRow[]): ChainBody => ({ spot: 6001.5, expiries: EXPIRIES, snapshot: 1, rows });
beforeEach(() => {
  install();
  posts = [];
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    if (!init?.method) return new Promise<Response>(() => {});
    posts.push({ path: String(input), body: JSON.parse(String(init.body ?? "{}")) as Record<string, unknown> });
    return Response.json({});
  }) as typeof fetch;
  const symbols = encodeURIComponent(ITEM);
  queryClient.setQueryData(["read", "ui"], { stage: "paper" });
  queryClient.setQueryData(["read", "link"], { accounts: [{ id: ACCOUNT, brokerage: "sim", alias: "Simulated", tail: "", live: false, bound: true, state: "bound", classes: ["equity", "option"] }] });
  queryClient.setQueryData(["read", `trading/${ACCOUNT}/draft`], null);
  queryClient.setQueryData(["read", `options/presets?symbols=${symbols}`], { underlying: ITEM, provider: "one", feed: "opra", spot: "6001.50", expiry: WEEKLY.expiry, presets: [PRESET] });
  queryClient.setQueryData(["data", `get/chains?symbols=${symbols}&strikes=0`], chain([]));
  for (const on of EXPIRIES)
    queryClient.setQueryData(
      ["data", `get/chains?symbols=${symbols}&expiry=${on.expiry}&root=${on.root}&strikes=all`],
      chain([6000, 6010].map((strike) => ({ contract: occ(on, strike), root: on.root, expiry: on.expiry, strike: String(strike), right: "call", computed: [] }) as unknown as ChainRow)),
    );
  chooseBook(ACCOUNT, "paper");
});
afterEach(() => {
  globalThis.fetch = realFetch;
  queryClient.clear();
});

const $ = (selector: string) => document.querySelector<HTMLElement>(selector);
const all = (selector: string) => [...document.querySelectorAll<HTMLElement>(selector)];
const eid = (id: string) => `[data-eid="${id}"]`;
const builder = () =>
  mountIn(
    <QueryClientProvider client={queryClient}>
      <Builder underlying={ITEM} onUnderlying={() => {}} />
    </QueryClientProvider>,
  );
const held = () => queryClient.setQueryData(["read", `trading/${ACCOUNT}/draft`], DRAFT);
/** Each leg's Expiration in the editor, once the draw settles: none outside it. */
const expirations = async () => {
  await quiet(() => document.body.innerHTML);
  return all('[aria-label="Expiration"]');
};

test("a held SPXW spread opens in the editor, whose expiry menu lists both roots and moves a leg to either", async () => {
  held();
  await builder();
  const menus = await expirations();
  expect(menus.map((one) => one.textContent)).toEqual(["Nov 20 SPXW", "Nov 20 SPXW"]);
  await press(menus[1]!);
  await until(() => all('[role="option"]').length > 0);
  expect(all('[role="option"]').map((one) => one.textContent)).toEqual(["Nov 20 SPX", "Nov 20 SPXW", "Nov 23"]);
  await press(all('[role="option"]')[0]!);
  await until(() => posts.length > 0);
  expect(posts).toEqual([{ path: expect.stringContaining(`${ACCOUNT}/draft/edit`), body: { rev: "r1", legs: [VERTICAL[0], leg(MONTHLY, 6010, "Sell")], live: false } }]);
});

test("a preset stages its SPXW legs on the index, and the draft it makes opens in the editor", async () => {
  await builder();
  await press($(eid("options.builder.create"))!);
  await press($(eid("options.builder.card"))!);
  await until(() => posts.length > 0);
  expect(posts).toEqual([{ path: expect.stringContaining(`${ACCOUNT}/draft/stage`), body: expect.objectContaining({ symbol: ITEM, spot: "6001.50", legs: VERTICAL, live: false }) }]);
  held();
  expect(await expirations()).toHaveLength(2);
});

test("a spread from scratch takes SPXW legs and is staged on the index", async () => {
  await builder();
  await press($(eid("options.builder.create"))!);
  await press($(eid("options.builder.scratch"))!);
  await press($(eid("options.builder.add"))!);
  const days = () => all("[data-expiry]");
  await until(() => days().length === 3);
  await press(days()[1]!);
  const size = (strike: number, side: string) => $(`[data-occ="${occ(WEEKLY, strike)}"] .ob-sl.${side}`);
  await until(() => size(6000, "long") !== null);
  await press(size(6000, "long")!);
  await press(size(6010, "short")!);
  await press($(eid("edit-option-positions-dialog.apply"))!);
  await until(() => posts.length > 0);
  expect(posts).toEqual([{ path: expect.stringContaining(`${ACCOUNT}/draft/stage`), body: expect.objectContaining({ symbol: ITEM, spot: "6001.50", legs: VERTICAL, qty: "1", live: false }) }]);
  held();
  expect(await expirations()).toHaveLength(2);
});
