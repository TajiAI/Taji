import { expect, test } from "bun:test";
import { setProviders } from "@taji/kit/link/forms";
import { FACT_WORDS, factLines, fillLine, nowLine, previewLines } from "./words";

setProviders([
  { id: "alpaca", name: "Alpaca" },
  { id: "tradestation", name: "TradeStation" },
]);

test("the Confirm's fill line names the price or that it rests", () => {
  const bar = { model: "touch", bar_utc: 1783348200 };
  expect(fillLine({ ...bar, verdict: "fills", price: "1850.5" })).toBe("would fill at 1,850.5");
  expect(fillLine({ ...bar, verdict: "rests", price: null })).toBe("rests");
  expect(fillLine({ ...bar, verdict: "expires", price: null })).toBe("would expire");
});

test("the Confirm draws a spread's net, payoff and every warning, and nothing for a venue that serves no preview", () => {
  expect(
    previewLines({
      venue: { unsupported: "taji_sim has no preview" },
      fill: { model: "net_mid", verdict: "fills", price: "-0.5", bar_utc: 1791469800 },
      net: { mid: "-0.5" },
      natural: "-0.40",
      payoff: { max_gain: "50", max_loss: "450", collateral: "450", premium: "50", breakevens: ["499.5"], vertices: [] },
      contract: { multiplier: "100" },
      warnings: ["multiplier unstated by tradestation: no payoff"],
    }),
  ).toEqual([
    "would fill at 0.5 credit",
    "net 0.5 credit · natural 0.40 credit",
    "max loss $450 · breakeven 499.5",
    "multiplier unstated by tradestation: no payoff",
  ]);
  expect(
    previewLines({ venue: null, fill: null, net: { mid: "1.38" }, natural: "1.49", payoff: null, contract: null, warnings: [], feed: "delayed" }),
  ).toEqual(["net 1.38 debit · natural 1.49 debit · delayed"]);
  expect(
    previewLines({ venue: null, fill: null, net: null, natural: null, payoff: null, contract: { multiplier: "2" }, warnings: [] }),
  ).toEqual(["$2 a point"]);
  expect(
    previewLines({ venue: null, fill: null, net: null, natural: null, payoff: null, contract: { multiplier: "1" }, warnings: [] }),
  ).toEqual([]);
});

test("an order's price now names each price the quote has and no other, at one precision, and a stale one Last", () => {
  const quote = { bid: 185.04, ask: 185.1, trade: { price: 185.05 } };
  for (const [item, said, line] of [
    ["equity:AAPL", quote, "Now 185.05 · Bid 185.04 · Ask 185.10"],
    ["equity:AAPL", { ...quote, stale: true as const }, "Last 185.05 · Bid 185.04 · Ask 185.10"],
    ["equity:AAPL", { ...quote, trade: null }, "Bid 185.04 · Ask 185.10"],
    ["equity:AAPL", { bid: null, ask: null, trade: { price: 185.05 } }, "Now 185.05"],
    ["equity:AAPL", { bid: null, ask: null, trade: null }, null],
    ["crypto:BTC-USD", { bid: 97123.4, ask: 97123.5, trade: { price: 97123.45 } }, "Now 97,123.45 · Bid 97,123.40 · Ask 97,123.50"],
  ] as const)
    expect([item, nowLine(item, said)]).toEqual([item, line]);
});

test("the facts block draws each leg's figures, its probabilities only where sent, and their net, a missing figure a dash", () => {
  const leg = { rho: "0.05", theo: "3.24", std_dev: "4.10" };
  expect(factLines(null)).toBeNull();
  expect(
    factLines({
      provider: "tradestation",
      legs: [
        {
          contract: "AAPL251017C00190000",
          iv: "0.28",
          delta: "0.62",
          gamma: "0.04",
          theta: "-0.08",
          vega: "0.11",
          ...leg,
          probability: { itm: "0.5606", otm: "0.4394", be: "0.3701", itm_iv: "0.5747", otm_iv: "0.4253", be_iv: null, be_short_iv: null },
        },
        { contract: "AAPL251017C00195000", iv: "0.27", delta: "0.45", gamma: "0.03", theta: null, vega: "0.08", ...leg, probability: null },
      ],
      net: { delta: "0.17", gamma: "0.01", theta: null, vega: "0.03", rho: "0.01" },
    }),
  ).toEqual({
    leg: [
      "IV 28.0%  Δ 0.62  Γ 0.04  Θ −0.08  V 0.11  Theo 3.24  σ 4.10",
      "IV 27.0%  Δ 0.45  Γ 0.03  Θ —  V 0.08  Theo 3.24  σ 4.10",
    ],
    odds: ["ITM 57.5%  BE —", null],
    net: "Δ 0.17  Γ 0.01  Θ —  V 0.03  ρ 0.01",
    by: "TradeStation's figures",
  });
});

test("the caption names the figures Taji modelled on any leg, in wire order", () => {
  const no = null;
  const leg = (computed: string[]) => ({
    contract: "AAPL251017C00190000",
    ...{ iv: "0.28", delta: "0.62", gamma: no, theta: no, vega: no, rho: no, theo: "3.24", std_dev: "4.10" },
    computed,
  });
  const net = { delta: no, gamma: no, theta: no, vega: no, rho: no };
  expect(factLines({ provider: "alpaca", legs: [leg([]), leg([])], net })!.by).toBe("Alpaca's figures");
  expect(factLines({ provider: "alpaca", legs: [leg(["probability", "theo"]), leg(["std_dev"])], net })!.by).toBe(
    "Alpaca's figures; Theo σ ITM BE modelled by Taji",
  );
});

test("every label of the facts block has its tooltip line", () => {
  const no = null;
  const facts = factLines({
    provider: "tradestation",
    legs: [
      {
        contract: "AAPL251017C00190000",
        ...{ iv: no, delta: no, gamma: no, theta: no, vega: no, rho: no, theo: no, std_dev: no },
        probability: { itm: no, otm: no, be: no, itm_iv: no, otm_iv: no, be_iv: no, be_short_iv: no },
      },
    ],
    net: { delta: no, gamma: no, theta: no, vega: no, rho: no },
  })!;
  const labels = [facts.leg[0]!, facts.odds[0]!, facts.net].flatMap((line) => line.split("  ").map((cell) => cell.split(" ")[0]!));
  expect(new Set([...labels, "Net", "by"])).toEqual(new Set(Object.keys(FACT_WORDS)));
});
