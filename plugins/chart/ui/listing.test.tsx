import { expect, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { useListing } from "./listing";

function Title({ provider }: { provider: string | null }) {
  const { description, exchange } = useListing("equity:SPY", "equity", provider);
  return <>{`${description} · ${exchange}`}</>;
}

/** The legend's title over a search whose unscoped answer leads with the store's row (named off the corpus), as the hub's does. */
function title(provider: string | null, own: object[] = [{ symbol: "SPY", item: "equity:SPY", name: "State Street SPDR S&P 500 ETF Trust", exchange: "ARCA" }]) {
  const client = new QueryClient();
  client.setQueryData(["read", "get/search?class=equity&search=SPY"], { rows: [{ symbol: "SPY", item: "equity:SPY", provider: "store", name: "State Street SPDR S&P 500 ETF", exchange: "NYSE ARCA" }] });
  client.setQueryData(["read", "get/search?class=equity&search=SPY&provider=alpaca"], { rows: own });
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <Title provider={provider} />
    </QueryClientProvider>,
  ).replace(/&amp;/g, "&");
}

test("the description is the serving provider's own row, not the store's corpus name", () => {
  expect(title("alpaca")).toBe("State Street SPDR S&P 500 ETF Trust · AMEX");
  // No row of its own, or no provider serving the bars: the unscoped search's.
  expect(title("alpaca", [])).toBe("State Street SPDR S&P 500 ETF · NYSE ARCA");
  expect(title(null)).toBe("State Street SPDR S&P 500 ETF · NYSE ARCA");
});
