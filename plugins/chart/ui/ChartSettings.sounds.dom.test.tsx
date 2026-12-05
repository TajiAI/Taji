// The Sounds tab's Automations row draws only while a seat source runs (`busy` names something `running`).
import { expect, test } from "bun:test";
import { registerDom, mountIn } from "@taji/kit/test/dom";

registerDom();
const { createElement: h } = await import("react");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { act } = await import("react");
const { default: ChartSettings, openSettings } = await import("./ChartSettings");

const CHART = "desk/d/chart/1";

async function sounds(busy: string[]) {
  const client = new QueryClient();
  client.setQueryData(["read", `${CHART}/view`], { symbol: "equity:AAPL", timeframe: "5m", style: "candles" });
  client.setQueryData(["read", "ui/sounds"], []);
  client.setQueryData(["read", "busy"], { running: busy, held: [] });
  await mountIn(h(QueryClientProvider, { client }, h(ChartSettings)));
  await act(async () => openSettings(CHART, "sounds"));
  return document.body.textContent ?? "";
}

test("with nothing running the Sounds tab has no Automations row", async () => {
  const text = await sounds([]);
  expect(text).toContain("Your agent");
  expect(text).not.toContain("Automations");
});

test("with a seat source running the Sounds tab has the Automations row", async () => {
  expect(await sounds(["orb on Alpaca paper"])).toContain("Automations");
});
