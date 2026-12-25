import { afterEach, expect, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { registerDom } from "@taji/kit/test/dom";
import { install } from "@taji/plugin/test";
import type { SpreadLeg } from "@taji/kit/trade/ticket";
import BuilderChart from "./BuilderChart";
import BuilderEditor from "./BuilderEditor";
import { Chart } from "./FinderDetails";
import { BASE_WHAT_IFS, occOf, optionItem, payoffPath, type PayoffAnswer } from "./legs";

if (!("document" in globalThis)) registerDom();
globalThis.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
} as unknown as typeof ResizeObserver;
Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");

afterEach(() => {
  document.body.innerHTML = "";
});

const leg: SpreadLeg = { instrument: optionItem({ root: "XYZ", expiry: "2026-12-18", strike: "3", right: "Call" }), side: "Buy", ratio: 1 };
/** A long 3 call on a $3 underlying with $0.50 strikes, ten shares a contract. */
const answer = {
  feed: "opra",
  spot: "3.1",
  quote: { bid: "0.2", ask: "0.3", mid: "0.25", theo: null },
  net: "0.25",
  net_cost: "2.5",
  qty: "1",
  multiplier: "10",
  legs: [],
  payoff: { max_gain: null, max_loss: "2.5", breakevens: ["3.25"], vertices: [["2.5", "-2.5"], ["3", "-2.5"], ["4", "7.5"]], current: [], what_ifs: [], probability: [], probability_above: [], win_rate: null },
} as unknown as PayoffAnswer;

test("the builder's lot size sentence is the contract's multiplier", () => {
  install();
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
  client.setQueryData(["read", payoffPath([leg], new Set(), null, null, BASE_WHAT_IFS, null)], answer);
  const door = { stage: null, account: null, why: "Paper or Live is still loading", post: async () => null };
  const html = renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <BuilderEditor underlying="equity:XYZ" legs={[leg]} draft={null} door={door} name="Long call" description={null} onBack={() => {}} onCancelled={() => {}} />
    </QueryClientProvider>,
  );
  expect(html).toContain('data-tip="Options contracts lot size is 10"');
  expect(html).not.toContain("lot size is 100");
});

test("the builder names who quoted its legs, once with the chain it reads: delayed, how late; a leg's figure the kernel worked out, Taji", () => {
  const drawn = (priced: PayoffAnswer, computed: string[] = []) => {
    install();
    const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
    client.setQueryData(["read", payoffPath([leg], new Set(), null, null, BASE_WHAT_IFS, null)], priced);
    const row = { contract: occOf(leg), root: "XYZ", expiry: "2026-12-18", strike: "3", right: "call", delta: "0.5", computed };
    client.setQueryData(["data", `get/chains?symbols=${encodeURIComponent("equity:XYZ")}&expiry=2026-12-18&root=XYZ&strikes=all`], { spot: 3.1, expiries: [], rows: [row], provider: priced.provider, snapshot: 1 });
    const door = { stage: null, account: null, why: "Paper or Live is still loading", post: async () => null };
    return renderToStaticMarkup(
      <QueryClientProvider client={client}>
        <BuilderEditor underlying="equity:XYZ" legs={[leg]} draft={null} door={door} name="Long call" description={null} onBack={() => {}} onCancelled={() => {}} />
      </QueryClientProvider>,
    );
  };
  const late = drawn({ ...answer, provider: "yahoo", feed: "delayed", delayed: true, delay_s: 900 });
  expect(late).toContain("Delayed 15m");
  const live = { ...answer, provider: "tradestation", delayed: false, delay_s: null };
  expect(drawn(live, ["breakeven"])).toMatch(/data-eid="options\.builder\.source"[^>]*>tradestation<\/span>/);
  expect(drawn(live, ["delta"])).toMatch(/data-eid="options\.builder\.source"[^>]*>tradestation and Taji<\/span>/);
});

test("the builder's hover reads the underlying to the cent", async () => {
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  await act(async () => root.render(<BuilderChart answer={answer} whatIfs={[]} greek={null} height={240} eid="t" />));
  const svg = host.querySelector("svg")!;
  // The plot runs from 60px across 488px (560 wide, 12px right margin) over 2.5..4; 3.25 sits at half of it.
  await act(async () => svg.dispatchEvent(new PointerEvent("pointermove", { bubbles: true, clientX: 60 + 488 / 2 })));
  expect(host.querySelector(".ob-tip-mid b")?.textContent).toBe("3.25");
  await act(async () => root.unmount());
});

test("the finder chart's underlying ticks are round steps, none repeated, on a $3 underlying", () => {
  const html = renderToStaticMarkup(<Chart answer={answer} spot={3.1} range={[-10, 10]} />);
  const labels = [...html.matchAll(/<text class="ox-ax"[^>]*text-anchor="middle">([^<]+)<\/text>/g)].map((m) => m[1]!);
  expect(labels.length).toBeGreaterThan(2);
  expect(new Set(labels).size).toBe(labels.length);
  expect(labels).toContain("3");
  expect(labels.some((l) => l.includes("."))).toBe(true);
});
