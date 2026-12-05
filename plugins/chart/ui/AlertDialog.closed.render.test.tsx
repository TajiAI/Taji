import { expect, mock, test } from "bun:test";
import { registerDom } from "@taji/kit/test/dom";

registerDom();
const { act, createElement: h } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const data = await import("./data");
const realSession = data.useSession;
const reads: (string | null)[] = [];
mock.module("./data", () => ({ ...data, useSession: (chart: string | null) => (reads.push(chart), realSession(chart)) }));
mock.module("./focus", () => ({ useFocused: () => ({ chart: "desk/d/chart/1", timeframe: "5m" }) }));
const { default: AlertDialog } = await import("./AlertDialog");

test("the closed alert dialog reads no chart session", async () => {
  const root = createRoot(document.body.appendChild(document.createElement("div")));
  await act(async () => root.render(h(QueryClientProvider, { client: new QueryClient() }, h(AlertDialog))));
  expect(reads.length).toBeGreaterThan(0);
  expect(reads.every((chart) => chart === null)).toBe(true);
});
