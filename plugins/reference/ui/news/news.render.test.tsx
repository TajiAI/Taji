import { expect, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { FilingsPane } from "../filings/FilingsPage";
import { FinancialsPane } from "../Financials";
import { NewsPane } from "./NewsPage";

test("on a chart of a class no provider serves the page for, it says so, asks nothing and names no provider to link", () => {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  client.setQueryData(["read", "desk/d/chart/1/view"], { symbol: "crypto:BTC/USD" });
  client.setQueryData(["read", "data/coverage/crypto"], { rows: [{ product: "bars", extend: [{ link: "alpaca" }] }] });
  client.setQueryData(["read", "data/coverage/equity"], { rows: ["news", "filings", "fundamentals"].map((product) => ({ product, extend: [{ link: "alpaca" }] })) });
  const words = (Pane: typeof NewsPane) =>
    renderToStaticMarkup(
      <QueryClientProvider client={client}>
        <Pane deskId="d" chart="desk/d/chart/1" paneId={1} place="d/1" active maximized={false} onMaximize={null} linked={false} />
      </QueryClientProvider>,
    ).match(/<div class="unserved".*?<\/div>/)?.[0].replace(/<[^>]+>/g, "|").replace(/\|+/g, "|");
  expect(words(NewsPane)).toBe("|News is not served on crypto by any provider|");
  expect(words(FilingsPane)).toBe("|Filings is not served on crypto by any provider|");
  expect(words(FinancialsPane)).toBe("|Financials is not served on crypto by any provider|");
  expect(client.getQueryCache().findAll().map((one) => JSON.stringify(one.queryKey)).filter((key) => /get\/|news/.test(key))).toEqual([]);
});
