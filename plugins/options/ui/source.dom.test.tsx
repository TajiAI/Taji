// A pane pinned to a provider reads every figure from it: the kernel's `options/*` reads name the pin, as its chain's do.
import { afterEach, beforeEach, expect, test } from "bun:test";
import type { ReactNode } from "react";
import { mountIn, press, registerDom, until } from "@taji/kit/test/dom";
import type { SpreadLeg } from "@taji/kit/trade/ticket";

registerDom("http://localhost/app/");
globalThis.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
} as unknown as typeof ResizeObserver;

const fetched: string[] = [];
/** What a route answers, by its path without the query; one with none stays asked. */
const answers: Record<string, () => Response> = {};
globalThis.fetch = ((url: string) => {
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
  fetched.length = sent.length = 0;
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
