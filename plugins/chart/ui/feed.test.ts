import { expect, test } from "bun:test";
import { CONNECT, feedLines, reasonParts } from "@taji/kit/chart/feed";
import { setProviders } from "@taji/kit/link/forms";
setProviders([
  { id: "tradovate", name: "Tradovate" },
  { id: "edgar", name: "SEC EDGAR" },
  { id: "massive", name: "Massive" },
]);

test("a reason's parts start only at a provider's word and colon: a why holding `; ` stays whole", () => {
  expect(reasonParts('massive: serves adjustment raw, split; pass one as "adjustment"')).toEqual([{ provider: "massive", why: 'serves adjustment raw, split; pass one as "adjustment"' }]);
  expect(reasonParts("tradovate: does not serve extended session bars; edgar: serves no equity bars").map((part) => part.provider)).toEqual(["tradovate", "edgar"]);
  expect(reasonParts("no linked provider serves equity")).toEqual([{ provider: null, why: "no linked provider serves equity" }]);
});

test("not_served names the providers that passed and points to Connections; any other refusal is the kernel's words, each provider by name", () => {
  expect(feedLines("tradovate: does not serve extended session bars", "not_served", "AAPL")).toEqual(["Tradovate serves no prices for AAPL.", CONNECT]);
  expect(feedLines("tradovate: does not serve extended session bars; edgar: serves no equity bars", "not_served", "AAPL")[0]).toBe("Tradovate and SEC EDGAR serve no prices for AAPL.");
  expect(feedLines("no linked provider serves equity", "not_served", "AAPL", "live prices")[0]).toBe("No linked source serves live prices for AAPL.");
  expect(feedLines('massive: serves adjustment raw, split; pass one as "adjustment"', null, "AAPL")).toEqual(['Massive: serves adjustment raw, split; pass one as "adjustment"']);
});
