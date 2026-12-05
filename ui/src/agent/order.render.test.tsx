// An order card's stage line: a row whose `live` the kernel could not read says so rather than reading as non-live.
import { mountIn, registerDom } from "@taji/kit/test/dom";
import { expect, test } from "bun:test";
import type { CardOrder } from "./transcript";

registerDom("http://localhost/app/");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { OrderCard } = await import("./Agent");

const ORDER: CardOrder = {
  act: "place",
  account: "schwab_live_0000",
  live: null,
  routed: false,
  legs: [{ side: "buy", qty: "100", symbol: "MSFT", effect: null, type: "limit", limit: "410", stop: null, trail: null, offset: null, notional: null }],
  net: null,
  exits: [],
  filled: false,
  tif: "day",
  session: null,
  constraints: [],
  chase: null,
  to: null,
  replaces: [],
  withdraws: null,
  item: null,
  said: null,
};
const client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: Infinity } } });
client.setQueryData(["read", "link"], { accounts: [{ id: "schwab_live_0000", brokerage: "schwab", alias: "Schwab", tail: "0000" }] });
const stage = async (live: boolean | null) => {
  const mount = await mountIn(
    <QueryClientProvider client={client}>
      <OrderCard order={{ ...ORDER, live }} />
    </QueryClientProvider>,
  );
  return mount.querySelector(".cp-order-to")?.textContent ?? "";
};

test("the order card names the stage, and says when it is unknown", async () => {
  expect(await stage(null)).toContain("Stage unknown");
  expect(await stage(true)).toContain("Live, real money");
  expect(await stage(false)).toContain("Paper, no real money");
});
