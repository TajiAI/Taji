import { expect, test } from "bun:test";
import { setProviders } from "@taji/kit/link/forms";
import { Refused } from "../state/wire";
import { unservedWords, type Coverage } from "./Unserved";

const row = (product: string, extend: { link: string; kinds?: string[] }[]) => ({ product, extend });
const coverage: Coverage = { rows: [row("bars", [{ link: "alpaca" }]), row("earnings", [{ link: "robinhood-agentic" }]), row("fundamentals", [{ link: "robinhood-agentic" }, { link: "schwab" }])] };

setProviders([
  { id: "robinhood-agentic", name: "Robinhood Agentic" },
  { id: "schwab", name: "Schwab" },
  { id: "massive", name: "Massive" },
  { id: "edgar", name: "SEC EDGAR" },
]);

test("a product's providers are its coverage row's unlinked ones, by their names", () => {
  expect(unservedWords("Fundamentals", null, "fundamentals", coverage)).toEqual({ head: "Fundamentals is not served by your linked providers", reason: null, by: "Served by: Robinhood Agentic, Schwab" });
  expect(unservedWords("Earnings", null, "earnings", coverage).by).toBe("Served by: Robinhood Agentic");
  expect(unservedWords("Statistics", null, null, coverage).by).toBeNull();
  expect(unservedWords("Statistics", null, "statistics", coverage).by).toBeNull();
  expect(unservedWords("News", null, "news", undefined).by).toBeNull();
});

test("a class none of whose providers read the product says so, with neither the kernel's reason nor a provider to link", () => {
  const crypto: Coverage = { rows: [row("bars", [{ link: "alpaca" }])] };
  const notServed = new Refused("get/news", 501, { error: "not_served", reason: "alpaca: reads no crypto news" });
  expect(unservedWords("News", notServed, "news", crypto, undefined, "crypto")).toEqual({ head: "News is not served on crypto by any provider", reason: null, by: null });
  expect(unservedWords("News", null, "news", undefined, undefined, "crypto").head).toBe("News is not served by your linked providers");
});

test("a kind's providers are the product's whose kinds hold it", () => {
  const kinded: Coverage = {
    rows: [
      row("fundamentals", [
        { link: "robinhood-agentic", kinds: ["analyst", "float"] },
        { link: "massive", kinds: ["income", "balance", "ratios"] },
        { link: "edgar", kinds: ["income", "balance", "cash_flow", "ratios"] },
        { link: "schwab", kinds: [] },
      ]),
    ],
  };
  expect(unservedWords("The balance sheet", null, "fundamentals", kinded, "balance").by).toBe("Served by: Massive, SEC EDGAR");
  expect(unservedWords("The cash flow statement", null, "fundamentals", kinded, "cash_flow").by).toBe("Served by: SEC EDGAR");
  expect(unservedWords("Analyst rating", null, "fundamentals", kinded, "analyst").by).toBe("Served by: Robinhood Agentic");
  expect(unservedWords("Float", null, "fundamentals", kinded, "short_volume").by).toBeNull();
  expect(unservedWords("Fundamentals", null, "fundamentals", kinded).by).toBe("Served by: Robinhood Agentic, Massive, SEC EDGAR, Schwab");
});

test("a not_served refusal says the kernel's reason; any other refusal or failure says it could not be read, with its words", () => {
  const notServed = new Refused("get/news", 501, { error: "not_served", product: "news", skipped: [], reason: "alpaca: reads no equity news" });
  expect(unservedWords("News", notServed, null, undefined)).toMatchObject({ head: "News is not served by your linked providers", reason: "Alpaca: reads no equity news" });
  expect(unservedWords("News", new Refused("get/news", 501, { error: "not_served", skipped: [], reason: "" }), null, undefined).reason).toBeNull();
  const held = new Refused("get/news", 409, { error: "fetch_first", reason: "fetch it first" });
  expect(unservedWords("News", held, null, undefined)).toMatchObject({ head: "News could not be read", reason: "Fetch it first" });
  expect(unservedWords("News", new Error("read get/news: 502"), null, undefined)).toMatchObject({ head: "News could not be read", reason: "read get/news: 502" });
});
