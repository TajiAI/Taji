import { afterAll, beforeAll, expect, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { setProviders } from "@taji/kit/link/forms";
import { Refused } from "@taji/plugin";
import Financials from "./Financials";
import { DetailsSections } from "./Sections";

beforeAll(() => setProviders([{ id: "one", name: "One Data" }]));
afterAll(() => setProviders([]));

const ITEM = "equity:QLPT";
const ASKED = `symbols=${encodeURIComponent(ITEM)}`;
const [ANALYST, ESTIMATES, RATINGS] = [`get/fundamentals?${ASKED}&kind=analyst`, `get/estimates?${ASKED}`, `get/ratings?${ASKED}&limit=50`];
const refused = (product: string) => new Refused(`get/${product}`, 501, { error: "not_served", product, class: "equity", skipped: [], reason: "" });
const NONE = { [ANALYST]: refused("fundamentals"), [ESTIMATES]: refused("estimates"), [RATINGS]: refused("ratings") };

/** A kernel whose reads at the seeded keys answered (an `Error` refused it); every other read pending. */
function seeded(answers: Record<string, unknown>) {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  for (const [path, answer] of Object.entries({ [`get/details?${ASKED}`]: { rows: [{ name: "Quill Point", kind: "stock" }] }, ...answers })) {
    if (answer instanceof Error) client.getQueryCache().build(client, { queryKey: ["read", path] }).setState({ status: "error", error: answer, fetchStatus: "idle" });
    else client.setQueryData(["read", path], answer);
  }
  return client;
}
/** The Forecast tab of a stock over it. */
const tab = (answers: Record<string, unknown>) => renderToStaticMarkup(<QueryClientProvider client={seeded(answers)}><Financials item={ITEM} tab="Forecast" onTab={() => {}} /></QueryClientProvider>);
const words = (html: string) => html.replace(/<[^>]+>/g, " ").replace(/\s+/g, " ");
const unserved = (html: string) => html.match(/class="unserved"/g)?.length ?? 0;

const analyst = (line: string, value: string) => ({ symbol: "QLPT", knowable_utc: 1, kind: "analyst", period: "snapshot", line, value, unit: "usd", provider: "one" });
const TARGET = { rows: [analyst("target_low", "90"), analyst("target_price", "120"), analyst("target_high", "160"), analyst("target_upside", "-4.5"), analyst("analyst_buy", "8"), analyst("analyst_hold", "3"), analyst("analyst_sell", "0")] };
const estimate = { symbol: "QLPT", knowable_utc: 1, period: "annual", period_end_date: "2027-12-31", line: "revenue", low: "90000000", mean: "100000000", high: "110000000", analysts: 12, unit: "usd", provider: "one" };
const rating = { symbol: "QLPT", knowable_utc: 1, date: "2026-09-28", firm: "Harrow & Pine", analyst: "Mara Ellison", action: "downgrade", grade_from: "Buy", grade_to: "Hold", target_from: "150", target_to: "120", provider: "one" };

test("every read served: the target with its track, the views, the estimates and the rating changes, the foot naming the estimates' provider", () => {
  const html = tab({ [ANALYST]: TARGET, [ESTIMATES]: { rows: [estimate] }, [RATINGS]: { rows: [rating] } });
  const said = words(html);
  expect(html).toMatch(/role="img"[^>]*aria-label="Price targets run from 90.00 to 160.00, their mean 120.00."/);
  expect(html).toMatch(/role="img"[^>]*aria-label="Analysts&#x27; views: 8 buy, 3 hold, 0 sell."/);
  expect(said).toContain("Low 90.00 Mean 120.00 (−4.50%) High 160.00");
  expect(said).toContain("11 analysts");
  expect(said).toContain("FY ending Dec 2027");
  expect(said).toContain("Revenue");
  expect(said).toContain("Sep 28, 2026 Harrow &amp; Pine Mara Ellison Downgrade Hold from Buy 120.00 from 150.00");
  expect(html).toMatch(/data-eid="financials.source"[^>]*>.*One Data/s);
  expect(unserved(html)).toBe(0);
});

test("nothing served: one empty state for the tab", () => {
  const html = tab(NONE);
  expect(unserved(html)).toBe(1);
  expect(words(html)).toContain("The forecast is not served by your linked providers");
  expect(html).not.toContain("financials.forecast.");
});

test("the ratings alone served: they draw, and each other block says so on its own", () => {
  const html = tab({ ...NONE, [RATINGS]: { rows: [rating] } });
  for (const label of ["The price target", "The analyst rating", "The consensus estimate"]) expect(words(html)).toContain(`${label} is not served by your linked providers`);
  expect(unserved(html)).toBe(3);
  expect(html).toContain("Harrow &amp; Pine");
});

test("while its reads are unanswered the tab draws its four blocks, pending, and says nothing is not served", () => {
  const html = tab({});
  for (const block of ["target", "views", "estimates", "ratings"]) expect(html).toMatch(new RegExp(`data-eid="financials.forecast.${block}" data-pending="true"`));
  expect([...html.matchAll(/<p class="pending-line" role="status">([^<]+)</g)].map((one) => one[1])).toEqual(["Reading the estimates", "Reading the rating changes"]);
  expect(unserved(html)).toBe(0);
});

test("a read that broke is told as one, over those nothing serves", () => {
  expect(words(tab({ ...NONE, [RATINGS]: new Refused("get/ratings", 502, { error: "upstream", reason: "one: 502" }) }))).toContain("The forecast could not be read");
});

test("a mean with no low or high is a figure, no track; estimates of quarters alone say there are none for the year", () => {
  const html = tab({ ...NONE, [ANALYST]: { rows: [analyst("target_price", "120")] }, [ESTIMATES]: { rows: [{ ...estimate, period: "quarterly" }] } });
  expect(html).not.toContain("financials.forecast.track");
  expect(words(html)).toContain("Mean 120.00");
  expect(words(html)).toContain("No annual estimates for QLPT.");
});

test("Details' Analyst rating is the analysts' own answer: the target and the views with a way to the forecast, each alone, else why", () => {
  const details = (answer?: unknown) => {
    const client = seeded({ [`get/fundamentals?${ASKED}&kind=income`]: { rows: [] }, ...(answer === undefined ? {} : { [ANALYST]: answer }) });
    return renderToStaticMarkup(<QueryClientProvider client={client}><DetailsSections item={ITEM} keyStats={false} shown={new Set(["Analysts"])} /></QueryClientProvider>);
  };
  const html = details(TARGET);
  expect(words(html)).toContain("1 year price target 120.00 (−4.50%)");
  expect(html).toContain("8 buy, 3 hold, 0 sell");
  expect(html).toMatch(/<button[^>]*>See forecast/);
  expect(html).not.toMatch(/<button[^>]*disabled=""[^>]*>See forecast/);
  const views = details({ rows: [analyst("analyst_buy", "8")] });
  expect(views).toContain("8 buy");
  expect(views).not.toContain("1 year price target");
  for (const some of [html, views]) expect(unserved(some)).toBe(0);
  const none = details(refused("fundamentals"));
  expect(words(none)).toContain("Analyst rating is not served by your linked providers");
  expect(none).not.toContain("See forecast");
  // Its answer still out, the section stands with nothing said of it.
  const out = details();
  expect(out).toContain("details.analysts");
  expect(unserved(out)).toBe(0);
});
