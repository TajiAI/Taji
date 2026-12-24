import { afterEach, expect, setSystemTime, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import type { ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { stampIn } from "@taji/kit/calendar/rows";
import type { WatchNode } from "../Watchlist";
import type { WatchRow } from "@taji/kit/desk/rows";
import { Refused } from "@taji/plugin";
import { mockModule } from "@taji/kit/test/mockModule";

// A dialog's Portal renders nothing on the server: draw its popup in place.
const pass = ({ children }: { children?: ReactNode }) => <>{children}</>;
const box = ({ children, render: _, ...props }: { children?: ReactNode; render?: unknown } & Record<string, unknown>) => <div {...props}>{children}</div>;
await mockModule("@base-ui/react/dialog", () => ({ Dialog: { Root: pass, Portal: pass, Popup: box, Close: box, Title: box } }));
// The view opens on Overview; a case may open it on another tab.
let opening: string | null = null;
await mockModule<typeof import("react")>("react", (react) => ({ useState: (initial: unknown) => react.useState(initial === "overview" && opening ? opening : initial) }));
const { default: Advanced, earningsQuery } = await import("./Advanced");

const row = (symbol: string, last: number): WatchRow =>
  ({ symbol, class: "equity", instrument: { class: "equity", tick: 0.01, multiplier: 1, qty_step: null, min_qty: null, price_format: "decimal" }, last, prev_close: last - 1, change: 1, change_pct: 0.5, volume: 1000, session_close: null, ext_change: null, ext_change_pct: null, source: null, refused: null }) as unknown as WatchRow;
const LIST: WatchNode = { name: "Tech", lists: [{ name: "Tech", symbols: 2 }], flags: {}, columns: [], logo: true, show: "symbol", rows: [row("equity:AAPL", 190), row("equity:TSLA", 240)] };
const details = (symbol: string) => `get/details?symbols=${encodeURIComponent(symbol)}`;
const TESLA = { symbol: "TSLA", name: "Tesla, Inc.", kind: "stock", sector: "Consumer Cyclical", currency: "USD", market_cap: "1430000000000" };
const APPLE = { symbol: "AAPL", name: "Apple Inc.", kind: "stock", sector: "Technology", currency: "USD", market_cap: "3500000000000" };
const down = (path: string) => new Refused(path, 503, { error: "venue_down", reason: "the venue did not answer" });

/** The view over the reads `seeded` answers (an `Error` a refusal); any read it leaves out is still pending. */
function view(seeded: Record<string, unknown>, tab: string | null = null): string {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  for (const [path, answer] of Object.entries(seeded)) {
    if (answer instanceof Error) client.getQueryCache().build(client, { queryKey: ["read", path] }).setState({ status: "error", error: answer, data: undefined, fetchStatus: "idle" });
    else client.setQueryData(["read", path], { rows: [answer] });
  }
  opening = tab;
  try {
    return renderToStaticMarkup(
      <QueryClientProvider client={client}>
        <Advanced list={LIST} chart={null} onPick={() => {}} onDownload={() => {}} onClose={() => {}} />
      </QueryClientProvider>,
    );
  } finally {
    opening = null;
  }
}

/** Each `advanced.row`'s markup, by its symbol. */
const rowsOf = (markup: string) => Object.fromEntries([...markup.matchAll(/<tr[^>]*data-eid="advanced.row" data-symbol="([^"]+)"[^>]*>(.*?)<\/tr>/g)].map((m) => [m[1]!, m[2]!]));
const name = (tr: string) => /<span class="adv-name">(.*?)<\/span>/.exec(tr)![1];
const cap = (tr: string) => [...tr.matchAll(/<td>(.*?)<\/td>/g)].at(-1)![1];

test("before any details read answers, the table and every row draw at once, names and market caps empty, no donuts", () => {
  const markup = view({});
  expect(markup).toContain('data-eid="advanced.symbols"');
  const rows = rowsOf(markup);
  expect(Object.keys(rows)).toEqual(["equity:AAPL", "equity:TSLA"]);
  for (const tr of Object.values(rows)) {
    expect(name(tr)).toBe("");
    expect(cap(tr)).toBe("");
    // The quote cells draw off the list's row at once; Avg Vol, which the row never serves, keeps its dash.
    expect(tr).toMatch(/<td><span>(190|240)\.00<\/span><\/td>/);
  }
  expect(markup).not.toContain('data-eid="advanced.donut"');
});

test("a row answers on its own read beside one still pending; the donuts draw over the answered one", () => {
  const rows = rowsOf(view({ [details("equity:TSLA")]: TESLA }));
  expect(name(rows["equity:TSLA"]!)).toBe("Tesla, Inc.");
  expect(cap(rows["equity:TSLA"]!)).toContain("1.43");
  expect(name(rows["equity:AAPL"]!)).toBe("");
  expect(cap(rows["equity:AAPL"]!)).toBe("");
  const markup = view({ [details("equity:TSLA")]: TESLA });
  expect(markup).toContain('aria-label="1 Symbol types"');
});

test("every details read answered: names, market caps and both donuts", () => {
  const markup = view({ [details("equity:AAPL")]: APPLE, [details("equity:TSLA")]: TESLA });
  const rows = rowsOf(markup);
  expect(name(rows["equity:AAPL"]!)).toBe("Apple Inc.");
  expect(cap(rows["equity:AAPL"]!)).toContain("3.5");
  expect(markup).toContain('aria-label="1 Symbol types"');
  expect(markup).toContain('aria-label="2 Stock sectors"');
});

test("a refused details read says its refusal in the row's name, its details cells blank (unknown, never — for none served); never a frame forever; the donuts draw over the answered nulls", () => {
  const markup = view({ [details("equity:AAPL")]: down(details("equity:AAPL")), [details("equity:TSLA")]: down(details("equity:TSLA")) });
  for (const tr of Object.values(rowsOf(markup))) {
    expect(tr).toContain('<span class="adv-name adv-refused" data-eid="advanced.row.refused">The venue did not answer</span>');
    expect(cap(tr)).toBe("");
  }
  expect(markup).toContain('data-eid="advanced.donut"');
});

test("a details read refused not_served is the class unserved, its name a dash, never said as a failure", () => {
  const unserved = (path: string) => new Refused(path, 501, { error: "not_served", reason: "no details for index" });
  const markup = view({ [details("equity:AAPL")]: unserved(details("equity:AAPL")), [details("equity:TSLA")]: TESLA });
  expect(name(rowsOf(markup)["equity:AAPL"]!)).toBe("—");
  expect(markup).not.toContain("advanced.row.refused");
});

afterEach(() => setSystemTime());

test("a tab whose every read is refused says so; while they pend its band stands empty, no refusal", () => {
  // The view reads in the display zone, New York while `ui` names none: a pinned clock keeps a read's key from changing across midnight there.
  const now = Date.parse("2026-10-05T14:00:00Z");
  setSystemTime(new Date(now));
  const today = stampIn(now, "America/New_York").slice(0, 10);
  const earnings = (symbol: string) => `get/earnings?${earningsQuery(symbol, today)}`;
  const pending = view({}, "earnings");
  expect(pending).toContain('data-eid="advanced.earnings"');
  expect(pending).toMatch(/next 30 days/i);
  expect(pending).not.toContain('data-eid="advanced.unserved"');
  const refused = view({ [earnings("equity:AAPL")]: down(earnings("equity:AAPL")), [earnings("equity:TSLA")]: down(earnings("equity:TSLA")) }, "earnings");
  expect(refused).toContain('data-eid="advanced.unserved"');
  expect(refused).not.toContain('data-eid="advanced.earnings"');
  // One read refused beside one pending: the tab still waits on the other.
  expect(view({ [earnings("equity:AAPL")]: down(earnings("equity:AAPL")) }, "earnings")).not.toContain('data-eid="advanced.unserved"');
});
