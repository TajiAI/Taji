import { afterAll, beforeAll, expect, setSystemTime, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { setProviders } from "@taji/kit/link/forms";
import { Refused } from "@taji/plugin";
import { install } from "@taji/plugin/test";
import Calendar from "./Calendar";
import { servedBy } from "./served";

// Wednesday 2026-10-14 noon in New York: the week of 2026-10-12.
beforeAll(() => setSystemTime(new Date("2026-10-14T16:00:00Z")));
afterAll(() => setSystemTime());

const event = (title: string, date: string, time_utc: number) => ({ event: title, title, country: "US", date, time_utc, actual: "1", estimate: "2", prior: "3", unit: null, decimals: null, headline: true });

function shown(rows: ReturnType<typeof event>[] | null = [event("CPI", "2026-10-14", Date.parse("2026-10-14T12:30:00Z") / 1000), event("PPI", "2026-10-14", Date.parse("2026-10-14T12:45:00Z") / 1000)], zone = "America/New_York", providers = ["yahoo"], values?: string) {
  install();
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  client.setQueryData(["read", "ui"], { display_tz: zone });
  if (rows) client.setQueryData(["read", `get/economic?from=2026-10-11&to=2026-10-19&countries=US`], { rows, providers });
  if (values) client.setQueryData(["read", "data/coverage"], { economic: { provider: values } });
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <Calendar chart={null} />
    </QueryClientProvider>,
  );
}

test("each day is a table: its name and the column heads over rows of one cell per column, an empty day's row too", () => {
  const html = shown();
  const days = html.split('role="table"').slice(1);
  expect(days).toHaveLength(7);
  expect(days[2]).toContain('aria-label="Wednesday, October 14"');
  for (const day of days) {
    const rows = day.split('role="row"').slice(1);
    const head = rows[0]!;
    // The day's name spans the three leading columns; the three figure columns carry their own heads.
    expect(head).toMatch(/role="columnheader"[^>]*aria-colspan="3"[^>]*>|aria-colspan="3"[^>]*role="columnheader"/);
    expect(head.match(/role="columnheader"/g)).toHaveLength(4);
    for (const row of rows.slice(1)) {
      const cells = row.match(/role="cell"/g)?.length ?? 0;
      expect(cells === 6 || /aria-colspan="6"/.test(row)).toBe(true);
    }
  }
  const wednesday = days[2]!.split('role="row"').slice(1);
  expect(wednesday).toHaveLength(3);
  for (const row of wednesday.slice(1)) expect(row.match(/role="cell"/g)).toHaveLength(6);
  expect(days[0]!.split('role="row"').slice(1)).toHaveLength(2);
});

test("the next release shows its Actual once the kernel carries one; Coming soon only while it has none", () => {
  const at = Date.parse("2026-10-14T18:00:00Z") / 1000;
  const html = shown([{ ...event("CPI", "2026-10-14", at), actual: "9.5" }, { ...event("PPI", "2026-10-14", at + 60), actual: null as unknown as string }]);
  expect(html).toContain("9.5");
  expect(html).not.toContain("Coming soon");
});

test("a week whose read is pending says Loading, not No events", () => {
  const html = shown(null);
  expect(html).toContain("Loading");
  expect(html).not.toContain("No events");
});

test("an answered empty week says No events", () => {
  const html = shown([]);
  expect(html).toContain("No events");
  expect(html).not.toContain("Loading");
});

test("the economic read starts a day early, so a zone east of New York keeps its Monday morning", () => {
  // Sunday 20:00 in New York is Monday 09:00 in Tokyo; the kernel's New York days put it before the week's Monday.
  const html = shown([event("Tokyo CPI", "2026-10-11", Date.parse("2026-10-12T00:00:00Z") / 1000)], "Asia/Tokyo");
  const monday = html.split('role="table"')[1]!;
  expect(monday).toContain('aria-label="Monday, October 12"');
  expect(monday).toContain("Tokyo CPI");
});

const source = (html: string, eid = "calendar.source") => new RegExp(`data-eid="${eid}">([^<]*)<`).exec(html)?.[1];
const NOTICE = "This product uses the FRED® API but is not endorsed or certified by the Federal Reserve Bank of St. Louis.";

test("the foot names whoever served the tab, one the window has no name for by its id", () => {
  setProviders([{ id: "one", name: "One Data" }]);
  try {
    expect(source(shown([], undefined, ["one", "newcomer"]))).toBe("One Data and newcomer");
  } finally {
    setProviders([]);
  }
});

test("FRED's required notice shows word for word where the answer names FRED, and nowhere else", () => {
  expect(shown([], undefined, ["yahoo", "fred"])).toContain(NOTICE);
  expect(shown([], undefined, ["yahoo"])).not.toContain(NOTICE);
});

test("the strip offers to link the values source the kernel names, until it serves the week", () => {
  setProviders([{ id: "values", name: "Values Bank", free: true }]);
  try {
    expect(shown([], undefined, ["one"], "values")).toContain("Link Values Bank (Free) for US history and point-in-time values");
    expect(shown([], undefined, ["one", "values"], "values")).not.toContain("calendar.values");
    expect(shown([], undefined, ["one"])).not.toContain("calendar.values");
  } finally {
    setProviders([]);
  }
});

test("a joined answer's providers are each named, its text by item read", () => {
  expect(servedBy({ provider: '{"":["one","two"]}' })).toEqual(["one", "two"]);
  expect(servedBy({ provider: "one" })).toEqual(["one"]);
});

// Today view: Wednesday 2026-10-14 noon in New York.
const at = (hhmm: string) => Date.parse(`2026-10-14T${hhmm}:00Z`) / 1000;
function today(now: string, economic: Record<string, unknown>[] | Error, earnings: Record<string, unknown>[] | Error, regime?: { product: string; value: string }) {
  install();
  setSystemTime(new Date(now));
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  client.setQueryData(["read", "ui"], { display_tz: "America/New_York" });
  const answer = (path: string, body: unknown) => {
    if (body instanceof Error) client.getQueryCache().build(client, { queryKey: ["read", path] }).setState({ status: "error", error: body, fetchStatus: "idle" });
    else client.setQueryData(["read", path], body);
  };
  answer("get/economic?from=2026-10-13&to=2026-10-15&countries=US", economic instanceof Error ? economic : { rows: economic, providers: ["yahoo"] });
  answer("get/earnings?class=equity&from=2026-10-13&to=2026-10-15", earnings instanceof Error ? earnings : { rows: earnings, provider: "reports" });
  if (regime) client.setQueryData(["read", `get/${regime.product}?symbols=future%3ANQZ26`], { rows: [{ ts_utc: 1, net: "-1" }, { ts_utc: 2, net: regime.value }] });
  const html = renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <Calendar chart={null} props={{ view: "today", symbols: ["NVDA"], regime: regime && { product: regime.product, words: { symbols: "future:NQZ26" }, column: "net" } }} />
    </QueryClientProvider>,
  );
  setSystemTime(new Date("2026-10-14T16:00:00Z"));
  return html;
}
const cpi = { ...event("CPI MoM", "2026-10-14", at("12:30")), actual: "0.4", estimate: "0.3", unit: "percent", verdict: "miss" };
const speech = { ...event("Fed Chair speaks", "2026-10-14", at("18:00")), actual: null, estimate: null };
const nvda = { symbol: "NVDA", item: "equity:NVDA", report_date: "2026-10-13", eps_actual: "1.10", eps_estimate: "1.00", eps_surprise: "0.10", knowable_utc: at("21:00") - 86_400 };
const other = { ...nvda, symbol: "AAPL", item: "equity:AAPL" };

test("today: the box counts to the next release, the tape lists released rows newest first with the served verdict and the earnings sign", () => {
  const html = today("2026-10-14T16:00:00Z", [cpi, speech], [nvda, other]);
  expect(html).toContain("Fed Chair speaks · 14:00 EDT");
  expect(html).toContain("02:00:00");
  expect(html).toContain("CPI MoM 0.4% vs 0.3% est");
  expect(html).toMatch(/cal-pill down">miss</);
  expect(html).toContain("NVDA EPS $1.10 vs $1.00 est");
  expect(html).toMatch(/cal-pill up">beat</);
  expect(html).not.toContain("AAPL");
  expect(html.indexOf("CPI MoM")).toBeLessThan(html.indexOf("NVDA"));
  expect(html).toContain("Yest");
});

test("today: no box after the last event; an inline verdict draws no pill", () => {
  const html = today("2026-10-14T19:00:00Z", [{ ...cpi, verdict: "inline" }, speech], []);
  expect(html).not.toContain("cal-box");
  expect(html).not.toContain("cal-pill");
});

test("today: the Regime box follows the sign of the served column", () => {
  expect(today("2026-10-14T16:00:00Z", [], [], { product: "taji-gex.levels", value: "5" })).toContain("Positive gamma");
  expect(today("2026-10-14T16:00:00Z", [], [], { product: "taji-gex.levels", value: "-5" })).toContain("Negative gamma");
});

const refused = new Refused("get/earnings", 404, { error: "not_served", reason: "Fake: reads no market-wide earnings" });

test("today: one read refused still draws the other's tape and the countdown, and names the refused read", () => {
  const html = today("2026-10-14T16:00:00Z", [cpi, speech], refused);
  expect(html).toContain("CPI MoM 0.4% vs 0.3% est");
  expect(html).toContain("02:00:00");
  expect(html).toContain("The earnings calendar is not served by your linked providers");
  expect(html).not.toContain("calendar.unserved.today");
  expect(today("2026-10-14T16:00:00Z", refused, [nvda])).toContain("The economic calendar is not served by your linked providers");
});

test("today: the foot names each read's provider, a refused read's left out", () => {
  expect(source(today("2026-10-14T16:00:00Z", [cpi], [nvda]), "calendar.tape.source")).toBe("yahoo and reports");
  expect(source(today("2026-10-14T16:00:00Z", [cpi], refused), "calendar.tape.source")).toBe("yahoo");
});

test("today: every read refused is the whole pane unserved", () => {
  expect(today("2026-10-14T16:00:00Z", refused, refused)).toContain("calendar.unserved.today");
});
