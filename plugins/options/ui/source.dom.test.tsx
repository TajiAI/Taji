// A pane pinned to a provider reads every figure from it: the kernel's `options/*` reads name the pin, as its chain's do;
// the ticket alone, which the kernel prices with no pin, is read as Auto's.
import { afterEach, beforeEach, expect, test } from "bun:test";
import type { ReactNode } from "react";
import { mountIn, press, registerDom, until } from "@taji/kit/test/dom";
import type { DraftNode, SpreadLeg } from "@taji/kit/trade/ticket";
import type { AccountRow } from "@taji/plugin";

registerDom("http://localhost/app/");
globalThis.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
} as unknown as typeof ResizeObserver;

const fetched: string[] = [];
const posted: { path: string; body: unknown }[] = [];
/** What a route answers, by its path without the query; one with none stays asked. */
const answers: Record<string, () => Response> = {};
globalThis.fetch = ((url: string, init?: RequestInit) => {
  if (init?.method === "POST") {
    posted.push({ path: String(url).replace(/^.*?\/verb\//, ""), body: JSON.parse(String(init.body)) });
    return Promise.resolve(Response.json({}));
  }
  const path = String(url).replace(/^.*?\/read\//, "");
  fetched.push(path);
  const answer = answers[path.split("?")[0]!];
  return answer ? Promise.resolve(answer()) : new Promise<Response>(() => {});
}) as unknown as typeof fetch;

const { QueryClientProvider } = await import("@tanstack/react-query");
const { install, queryClient, sent } = await import("@taji/plugin/test");
const { PaneSource } = await import("@taji/plugin");
const { default: Builder } = await import("./Builder");
const { default: BuilderEditor } = await import("./BuilderEditor");
const { default: LegTicket } = await import("./LegTicket");
const { default: FinderMode } = await import("./FinderMode");
const { default: Volatility } = await import("./Volatility");
const { default: Volume } = await import("./Volume");
const { optionItem } = await import("./legs");

const ITEM = "equity:XYZ";
const LEG: SpreadLeg = { instrument: optionItem({ root: "XYZ", expiry: "2026-12-18", strike: "100", right: "Call" }), side: "Buy", ratio: 1 };
const CANDIDATE = {
  type: "long_call", name: "Long call", expiry: "2026-12-18", days: 2, legs: [LEG], formula: ["100C"], max_profit: null, max_loss: "100", reward_risk: null, breakevens: ["101"],
  theo: "1.2", bid: "1.1", ask: "1.3", spread_pct: "5", expected_payoff: "12", win_rate: null, max_loss_90: "90", max_loss_99: "99", vertices: [], moneyness: "otm",
};
const FOUND = { underlying: ITEM, provider: "one", feed: null, spot: "100", from: "2026-12-16", to: "2026-12-24", range: [-5, 5], candidates: [CANDIDATE], evaluated: 1, capped: false, cap: 100 };

beforeEach(() => {
  install();
  fetched.length = posted.length = sent.length = 0;
  for (const route of Object.keys(answers)) delete answers[route];
  answers["options/finder"] = () => Response.json(FOUND);
});
afterEach(() => queryClient.clear());

const $ = (eid: string) => document.querySelector<HTMLElement>(`[data-eid="${eid}"]`);
const told: (Error | null)[] = [];
const inPane = (provider: string | null, body: ReactNode) => {
  told.length = 0;
  return mountIn(
    <QueryClientProvider client={queryClient}>
      <PaneSource value={{ deskId: "d", paneId: 1, product: "chains", provider, tell: ({ refusal }) => void told.push(refusal) }}>{body}</PaneSource>
    </QueryClientProvider>,
  );
};
const door = { stage: "paper", account: "a", why: null, post: async () => null } as unknown as Parameters<typeof BuilderEditor>[0]["door"];
const editor = <BuilderEditor underlying={ITEM} legs={[LEG]} draft={null} door={door} name="Long call" description={null} onBack={() => {}} onCancelled={() => {}} />;

/** The `options/*` reads asked so far. */
const asked = () => fetched.filter((path) => path.startsWith("options/"));

/** Volatility and Volume ask one surface. */
const READS = [
  "options/surface?symbols=equity%3AXYZ&strikes=all",
  "options/presets?symbols=equity%3AXYZ",
  "options/finder?symbols=equity%3AXYZ&period=next_month&range=5:10",
  "options/payoff?symbols=spread%3Abuy%3A1%3AXYZ261218C00100000&what_if=none",
];
test.each([
  ["pinned to one", "one", "&provider=one"],
  ["on Auto", null, ""],
])("every figure of a pane %s reads from there", async (_, provider, words) => {
  await inPane(provider, <Volatility underlying={ITEM} onUnderlying={() => {}} />);
  await inPane(provider, <Volume underlying={ITEM} onUnderlying={() => {}} />);
  await press((await inPane(provider, <Builder underlying={ITEM} onUnderlying={() => {}} />)).querySelector('[data-eid="options.builder.create"]')!);
  await inPane(provider, <FinderMode underlying={ITEM} onUnderlying={() => {}} onEdited={() => {}} />);
  await until(() => $("options.finder.row") !== null);
  await press($("options.finder.row")!);
  await inPane(provider, editor);
  expect([...new Set(asked())]).toEqual(READS.map((path) => path + words));
});

test("Set prices reads the draft's net from the pin", async () => {
  await inPane("one", editor);
  fetched.length = 0;
  await press($("options.builder.adjust")!);
  expect(asked()).toHaveLength(1);
  expect(asked()[0]).toEndWith("&what_if=none&provider=one");
});

test("a pinned figure's refusal is told to the pane once, and an unpinned one's is not", async () => {
  answers["options/surface"] = () => Response.json({ error: "not_served", reason: "one serves no chains" }, { status: 501 });
  const drawn = async (provider: string | null) => {
    const host = await inPane(provider, <Volatility underlying={ITEM} onUnderlying={() => {}} />);
    await until(() => host.querySelector(".ox-said") !== null);
    return told.map((one) => one?.constructor.name ?? null);
  };
  expect(await drawn("one")).toEqual(["Refused"]);
  expect(await drawn(null)).toEqual([]);
});

test("a spread ticket's mark in a pinned pane is Auto's, who priced it: a pick there leads the ranking and pins no pane", async () => {
  const legs: SpreadLeg[] = [LEG, { ...LEG, instrument: optionItem({ root: "XYZ", expiry: "2026-12-18", strike: "105", right: "Call" }), side: "Sell" }];
  const draft = { rev: "r1", symbol: ITEM, price: "1.00", spot: "100", qty: "1", side: "Buy", tif: "DAY", legs, net: { Debit: "1.00" } } as unknown as DraftNode;
  const preview = { venue: null, fill: null, net: { mid: "1.00" }, natural: "1.20", payoff: null, contract: null, warnings: [], feed: null, greeks: { provider: "one", legs: [], net: {} } };
  const serves = (provider: string) => ({ provider, class: "option", linked: true, with_option: {}, reads: { history: [], live: ["chains"], realtime: [] } });
  answers["trading/a/ticket"] = () => Response.json({ staged: true, rev: "r1", can_send: true, route: { error: "", reason: "" }, preview });
  answers["data/coverage"] = () => Response.json({ data: ["one", "two", "three"].map(serves), economic: null });
  answers.link = () => Response.json({ accounts: [], data: {}, prefer: { products: {} } });
  await inPane("two", <LegTicket row={{ id: "a", brokerage: "sim", alias: "Paper", tail: "1", live: false } as unknown as AccountRow} stage="paper" draft={draft} legs={legs} rowOf={() => undefined} onDrop={() => {}} />);
  await until(() => $("options.ticket.source") !== null);
  expect($("options.ticket.source")!.textContent).toBe("one");
  await press($("options.ticket.source")!);
  await until(() => $("options.ticket.source.pick.three") !== null);
  const ticked = () => [...document.querySelectorAll('[data-eid="options.ticket.source.list"] [aria-checked="true"]')].map((one) => one.getAttribute("data-eid"));
  expect(ticked()).toEqual(["options.ticket.source.auto"]);
  await press($("options.ticket.source.pick.three")!);
  await until(() => posted.length > 0);
  expect(posted).toEqual([{ path: "link/prefer", body: { kind: "data", product: "chains", value: ["three"] } }]);
});
