// The symbol tab's Working table cancels a working order, a queued market order (no chart line) included.
import { afterEach, expect, test } from "bun:test";
import { registerDom } from "@taji/kit/test/dom";

registerDom();
globalThis.fetch = (() => new Promise<Response>(() => {})) as unknown as typeof fetch;

const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { bookPath } = await import("@taji/plugin");
const { cancelOrder } = await import("@taji/plugin/window");
const { cancelConfirm } = await import("@taji/kit/book/rows");
const { order } = await import("@taji/kit/book/trades");
const { default: SymbolScope } = await import("./SymbolScope");

const ACCOUNT = "alpaca_paper_1";
const LINK = { vault: { state: "unlocked" }, accounts: [{ id: ACCOUNT, brokerage: "alpaca", live: false, alias: "", tail: "1", state: "bound", bound: true, approved: true, kind: "paper", reason: null, classes: ["equity"] }], venues: {} };
const NIO = { instrument: { Equity: { symbol: "NIO" } }, side: "Sell", qty: "1", entry: "Market", tif: "Day" };
const queued = { account: ACCOUNT, intent_id: "i-queued", item: "equity:NIO", line_state: "WORKING", state: "Acked", resting_qty: "1", price_now: null, answer: "QUEUED SELL MKT · Mon 09:30 ET", intent: { kind: { Order: NIO } } };
const done = { account: ACCOUNT, intent_id: "i-done", item: "equity:NIO", line_state: null, state: "Filled", resting_qty: "0", price_now: null, intent: { kind: { Order: NIO } } };

let cleanup: (() => Promise<void>)[] = [];
afterEach(async () => {
  for (const one of cleanup.splice(0).reverse()) await one();
  document.body.innerHTML = "";
});

async function scope(rows: unknown[], asked: unknown[][]): Promise<HTMLElement> {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false, staleTime: Infinity } } });
  client.setQueryData(["read", bookPath("paper", "orders", { item: "equity:NIO" })], { rows, rows_total: rows.length });
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  await act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        <SymbolScope stage="paper" item="equity:NIO" symbol="NIO" link={LINK as never} book={undefined} refused={null} zone="America/New_York" onAsk={(...args) => void asked.push(args)} />
      </QueryClientProvider>,
    ),
  );
  cleanup.push(async () => act(async () => root.unmount()));
  return host;
}

const working = (host: HTMLElement) => host.querySelector('[data-eid="trading.symbol.working"]')!;

test("a queued market order's row draws a Cancel button that asks the Orders tab's confirm and posts the cancel at its account", async () => {
  const asked: unknown[][] = [];
  const host = await scope([queued], asked);
  const button = working(host).querySelector<HTMLButtonElement>('button[aria-label="Cancel NIO sell"]')!;
  expect(button.getAttribute("data-tip")).toBe("Cancel NIO sell");
  await act(async () => button.click());
  expect(asked).toHaveLength(1);
  const [asking, row, post] = asked[0] as [unknown, { acct: { id: string }; symbol: string }, unknown];
  expect(asking).toEqual(cancelConfirm(order(queued)));
  expect(row.acct.id).toBe(ACCOUNT);
  expect(row.symbol).toBe("NIO");
  expect(post).toEqual(cancelOrder(ACCOUNT, "i-queued"));
});

test("a row that is not working draws no Cancel button", async () => {
  const host = await scope([done], []);
  expect(working(host).querySelectorAll("tbody tr")).toHaveLength(1);
  expect(working(host).querySelector("button")).toBeNull();
});
