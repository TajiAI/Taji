import { afterEach, expect, setSystemTime, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { tableFromIPC } from "apache-arrow";
import { renderToStaticMarkup } from "react-dom/server";
import { rowsBodyOf, type Row } from "@taji/plugin";
import { earningsArrow, install } from "@taji/plugin/test";
import { signal } from "./frames";
import Events from "./events";

afterEach(() => setSystemTime());

test("an event badge says it opens a dialog", () => {
  install();
  setSystemTime(new Date("2026-01-30T15:00:00Z"));
  const day = Date.parse("2026-01-05T00:00:00Z") / 1000;
  const rows: Row[] = [0, 1, 2, 3, 4].map((k) => ({ t: day + k * 86_400, o: 1, h: 1, l: 1, c: 1, v: 1 }));
  const client = new QueryClient();
  client.setQueryData(["read", "get/earnings?symbols=equity%3AAAPL&from=2026-01-05&to=2026-05-30"], rowsBodyOf(tableFromIPC(earningsArrow([{ symbol: "AAPL", date: "2026-01-06", estimate: 1.5, actual: 1.6 }]))));
  const markup = renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <Events item="equity:AAPL" rows={rows} timeframe="D" x={(i) => 50 + i * 40} width={400} top={0} floor={200} camera={signal()} on={{ earnings: true, dividends: false, splits: false, news: false, insiders: false, filings: false }} ahead={[]} />
    </QueryClientProvider>,
  );
  expect(markup).toContain('data-eid="pane.event"');
  expect(markup).toContain('aria-haspopup="dialog"');
});
