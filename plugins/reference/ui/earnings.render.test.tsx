import { afterAll, beforeAll, expect, test } from "bun:test";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import type { ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { setProviders } from "@taji/kit/link/forms";
import type { Tab } from "@taji/kit/financials/rows";
import { earningsOf } from "@taji/kit/calendar/rows";
import { Refused } from "@taji/plugin";
import { earningsAnswer, type Quarter } from "@taji/plugin/test";
import { inOrder, quarterWords } from "./Earnings";
import Financials from "./Financials";
import { DetailsSections } from "./Sections";

beforeAll(() => setProviders([{ id: "one", name: "One Data" }, { id: "two", name: "Two Views" }]));
afterAll(() => setProviders([]));

// Every test's clock stands at Dec 16, 2026.
const ITEM = "equity:QLPT";
const ASKED = `symbols=${encodeURIComponent(ITEM)}`;
const [REPORTS, CALLS, ACTIONS, AHEAD] = [`get/earnings?${ASKED}&from=2021-12-16&to=2027-04-15`, `get/transcripts?${ASKED}`, `get/corporate_actions?${ASKED}&from=2021-12-16&to=2026-12-16`, `get/corporate_actions?${ASKED}&from=2026-12-17&to=2027-04-15`];
const refused = (product: string) => new Refused(`get/${product}`, 501, { error: "not_served", product, class: "equity", skipped: [], reason: "" });

/** `page` about a stock over a kernel whose reads at the seeded keys answered (an `Error` refused it, `[rows, Error]` answered and then refused a reread); every other read pending. */
function draw(page: ReactNode, answers: Record<string, unknown>) {
  const client = new QueryClient({ defaultOptions: { queries: { retryOnMount: false } } });
  for (const [path, answer] of Object.entries({ [`get/details?${ASKED}`]: { rows: [{ name: "Quill Point", kind: "stock" }] }, ...answers })) {
    if (Array.isArray(answer)) client.getQueryCache().build(client, { queryKey: ["read", path] }).setState({ status: "error", data: answer[0], error: answer[1], fetchStatus: "idle" });
    else if (answer instanceof Error) client.getQueryCache().build(client, { queryKey: ["read", path] }).setState({ status: "error", error: answer, fetchStatus: "idle" });
    else client.setQueryData(["read", path], answer);
  }
  return renderToStaticMarkup(<QueryClientProvider client={client}>{page}</QueryClientProvider>);
}
const shown = (tab: Tab, answers: Record<string, unknown>) => draw(<Financials item={ITEM} tab={tab} onTab={() => {}} />, answers);
const words = (html: string) => html.replace(/<[^>]+>/g, " ").replace(/\s+/g, " ");
const rowsIn = (html: string) => html.split("<tbody>")[1]!.split("</tbody>")[0]!.split("</tr>").map((row) => words(row).trim()).filter(Boolean);
const unserved = (html: string) => html.match(/class="unserved"/g)?.length ?? 0;

const quarter = (date: string, fiscal: Quarter["fiscal"], estimate: number | null, actual: number | null, more: Partial<Quarter> = {}): Quarter => ({ symbol: "QLPT", date, fiscal, estimate, actual, ...more });
const by = (value: number) => ({ value, by: "one" });
/** Served as `item`'s rows, One Data's. */
const answer = (...quarters: Quarter[]) => ({ rows: earningsAnswer(quarters).rows.map((row) => ({ ...row, item: ITEM, provider: "one" })) });
const REPORTED = answer(
  quarter("2026-07-28", [2026, "Q2"], 1.25, 1.2, { timing: "bmo", revenueEstimate: by(4e9), revenueActual: by(3.9e9) }),
  quarter("2027-01-27", [2026, "Q4"], 1.5, null, { revenueEstimate: by(4.5e9) }),
  quarter("2026-10-27", [2026, "Q3"], 1.4, 1.54, { revenueEstimate: by(4.2e9), revenueActual: by(4.41e9) }),
);
const call = (fiscal_year: number, fiscal_quarter: number, date: string) => ({ symbol: "QLPT", item: ITEM, knowable_utc: 1, fiscal_year, fiscal_quarter, date, turn: null, speaker: null, text: null, provider: "one" });

test("the next report leads, marked Upcoming; each reported quarter follows, the latest first, its surprise signed and toned", () => {
  const html = shown("Earnings", { [REPORTS]: REPORTED, [CALLS]: { rows: [call(2026, 3, "2026-10-27"), call(2026, 2, "2026-07-28")] } });
  const rows = rowsIn(html);
  expect(rows).toEqual([
    "Jan 27, 2027 Q4 2026 Upcoming — 1.50 — — 4.50 B — After the close",
    "Oct 27, 2026 Q3 2026 1.54 1.40 +0.14 (+10.00%) 4.41 B 4.20 B +210.00 M (+5.00%) After the close",
    "Jul 28, 2026 Q2 2026 1.20 1.25 −0.05 (−4.00%) 3.90 B 4.00 B −100.00 M (−2.50%) Before the open",
  ]);
  expect(html).toMatch(/class="fn-up">\+/);
  expect(html).toMatch(/class="fn-down">−/);
  // The chart runs oldest to newest, the next quarter its estimate alone.
  expect(words(html)).toContain("Q2 '26 Q3 '26 Q4 '26".replaceAll("'", "&#x27;"));
  expect(html.match(/data-tip="Reported /g)).toHaveLength(2);
  expect(html.match(/data-tip="Estimated /g)).toHaveLength(3);
  // The bars say their figures to a reader that sees none.
  expect(html).toContain('role="img" aria-label="Reported: Q2 &#x27;26 1.20, Q3 &#x27;26 1.54, Q4 &#x27;26 —. Estimated: Q2 &#x27;26 1.25, Q3 &#x27;26 1.40, Q4 &#x27;26 1.50."');
  for (const name of ["Q3 2026 earnings call", "Q2 2026 earnings call"]) expect(html).toMatch(new RegExp(`<button[^>]*class="row-go"[^>]*>${name}</button>`));
  expect(html).toMatch(/data-eid="financials.source"[^>]*>.*One Data/s);
  expect(unserved(html)).toBe(0);
});

test("two rows of one quarter both draw, and a report past its day with no figure is not upcoming", () => {
  const html = shown("Earnings", { [REPORTS]: answer(quarter("2026-10-27", [2026, "Q3"], 1.4, 1.54), quarter("2026-10-27", [2026, "Q3"], 1.4, 1.5), quarter("2026-12-15", [2026, "Q4"], 1.1, null)), [CALLS]: refused("transcripts") });
  expect(rowsIn(html)).toHaveLength(3);
  expect(html).not.toContain("Upcoming");
});

test("a report due today is ahead of those after it, and leads them", () => {
  const rows = earningsOf(answer(quarter("2027-01-27", undefined, 1, null), quarter("2026-09-01", undefined, 1, 1), quarter("2026-12-16", undefined, 1, null)))!;
  expect(inOrder(rows, "2026-12-16").map((row) => row.date)).toEqual(["2026-12-16", "2027-01-27", "2026-09-01"]);
});

test("the chart labels its bars by fiscal period only where every row states one, else by the month reported", () => {
  const rows = (...fiscal: Quarter["fiscal"][]) => earningsOf(answer(...fiscal.map((one, i) => quarter(`2026-0${i + 1}-20`, one, 1, 1))))!;
  expect(quarterWords(rows([2025, "Q4"], [2026, "Q1"]))).toEqual(["Q4 '25", "Q1 '26"]);
  expect(quarterWords(rows([2025, "Q4"], undefined))).toEqual(["Jan '26", "Feb '26"]);
});

test("no provider serving calls, their block says so; neither served, the tab has one empty state", () => {
  const some = shown("Earnings", { [REPORTS]: REPORTED, [CALLS]: refused("transcripts") });
  expect(words(some)).toContain("An earnings call&#x27;s transcript is not served by your linked providers");
  expect(unserved(some)).toBe(1);
  const none = shown("Earnings", { [REPORTS]: refused("earnings"), [CALLS]: refused("transcripts") });
  expect(words(none)).toContain("Earnings is not served by your linked providers");
  expect(unserved(none)).toBe(1);
  expect(none).not.toContain("financials.earnings.");
});

test("calls alone served, they draw and the reports say why not; a read that broke is told as one", () => {
  const html = shown("Earnings", { [REPORTS]: new Refused("get/earnings", 502, { error: "upstream", reason: "one: 502" }), [CALLS]: { rows: [call(2026, 3, "2026-10-27")] } });
  expect(html).toContain("Q3 2026 earnings call");
  expect(words(html)).toContain("Earnings could not be read");
});

test("a company that reported nothing says so, never that nothing serves it", () => {
  const html = shown("Earnings", { [REPORTS]: { rows: [] }, [CALLS]: { rows: [] } });
  expect(words(html)).toContain("No earnings reported by QLPT in the last five years.");
  expect(words(html)).toContain("No earnings calls held for QLPT.");
  expect(unserved(html)).toBe(0);
});

test("unanswered, each tab draws its cards, pending, and says nothing is not served", () => {
  const [earnings, dividends] = [shown("Earnings", {}), shown("Dividends", {})];
  for (const block of ["eps", "reports", "calls"]) expect(earnings).toContain(`data-eid="financials.earnings.${block}" data-pending="true"`);
  for (const block of ["amounts", "payments"]) expect(dividends).toContain(`data-eid="financials.dividends.${block}" data-pending="true"`);
  expect(unserved(earnings) + unserved(dividends)).toBe(0);
  for (const [html, lines] of [[earnings, ["Reading the reports", "Reading the calls"]], [dividends, ["Reading the dividends"]]] as const)
    expect([...html.matchAll(/<p class="pending-line" role="status">([^<]+)</g)].map((one) => one[1]!)).toEqual([...lines]);
});

const paid = (id: string, ex_date: string, amount: string, more: object = {}) => ({ id, symbol: "QLPT", item: ITEM, knowable_utc: 1, caev: "DVCA", ex_date, pay_date: "2026-09-14", record_date: "2026-08-11", announce_date: "2026-07-30", amount, currency: "USD", provider: "one", ...more });

test("a dividend is a bar and a row, the latest first, two of one day kept apart and an amount never rounded; a split is neither", () => {
  const html = shown("Dividends", { [AHEAD]: { rows: [] }, [ACTIONS]: { rows: [paid("a", "2026-05-11", "0.255"), paid("b", "2026-08-10", "0.26"), paid("c", "2026-08-10", "1.5", { pay_date: null, currency: null }), paid("d", "2026-06-01", "2", { caev: "SPLF", amount: null, ratio_from: "1", ratio_to: "2" })] } });
  expect(rowsIn(html).sort()).toEqual(["Aug 10, 2026 0.26 USD Sep 14, 2026 Aug 11, 2026 Jul 30, 2026", "Aug 10, 2026 1.50 — Aug 11, 2026 Jul 30, 2026", "May 11, 2026 0.255 USD Sep 14, 2026 Aug 11, 2026 Jul 30, 2026"]);
  expect(rowsIn(html).at(-1)).toStartWith("May 11, 2026");
  expect(html.match(/class="fc-bar"/g)).toHaveLength(3);
  expect(html).toContain('data-tip="Amount 0.255"');
  expect(html).toMatch(/data-eid="financials.source"[^>]*>.*One Data/s);
});

test("dividends refused say so; a company that paid none is told as one", () => {
  expect(words(shown("Dividends", { [ACTIONS]: refused("corporate_actions"), [AHEAD]: refused("corporate_actions") }))).toContain("Dividends is not served by your linked providers");
  const none = shown("Dividends", { [ACTIONS]: { rows: [] }, [AHEAD]: { rows: [] } });
  expect(words(none)).toContain("No dividends from QLPT in the last five years.");
  expect(unserved(none)).toBe(0);
});

test("a dividend declared ahead leads the table, marked Upcoming, and ends the bars; where those ahead could not be read the past ones stand and the tab and Details say why", () => {
  const past = { rows: [paid("a", "2026-08-10", "0.26")] };
  const html = shown("Dividends", { [ACTIONS]: past, [AHEAD]: { rows: [paid("n", "2027-02-09", "0.27")] } });
  expect(rowsIn(html).map((row) => row.slice(0, 26))).toEqual(["Feb 9, 2027 Upcoming 0.27 ", "Aug 10, 2026 0.26 USD Sep "]);
  expect(words(html)).toContain("Aug &#x27;26 Feb &#x27;27");
  const broke = new Refused("get/corporate_actions", 502, { error: "upstream", reason: "one: 502" });
  const unread = shown("Dividends", { [ACTIONS]: past, [AHEAD]: broke });
  expect(rowsIn(unread)).toHaveLength(1);
  expect(unread).toContain("fc-bar");
  expect(words(unread)).toContain("Dividends declared ahead could not be read One: 502");
  const none = words(shown("Dividends", { [ACTIONS]: { rows: [] }, [AHEAD]: broke }));
  for (const line of ["No dividends from QLPT in the last five years.", "Dividends declared ahead could not be read One: 502"]) expect(none).toContain(line);
  const details = draw(<DetailsSections item={ITEM} keyStats={false} shown={new Set(["Dividends"])} />, { [ACTIONS]: past, [AHEAD]: broke });
  expect(details).toContain("fc-bar");
  expect(words(details)).toContain("Dividends declared ahead could not be read One: 502");
  // Those already read stay drawn where only a reread of them failed.
  expect(words(shown("Dividends", { [ACTIONS]: past, [AHEAD]: [{ rows: [paid("n", "2027-02-09", "0.27")] }, broke] }))).not.toContain("could not be read");
});

test("the past dividends unread, one declared ahead stands and the tab and Details say what could not be read and why", () => {
  const broke = new Refused("get/corporate_actions", 502, { error: "upstream", reason: "one: 502" });
  const answers = { [ACTIONS]: broke, [AHEAD]: { rows: [paid("n", "2027-02-09", "0.27")] } };
  const html = shown("Dividends", answers);
  expect(rowsIn(html)).toHaveLength(1);
  expect(words(html)).toContain("The last five years of dividends could not be read One: 502");
  const details = draw(<DetailsSections item={ITEM} keyStats={false} shown={new Set(["Dividends"])} />, answers);
  expect(words(details)).toContain("The last five years of dividends could not be read One: 502");
  expect(details).not.toContain("fc-bar");
  // Five years already read stay drawn where only a reread of them failed.
  const kept = { [ACTIONS]: [{ rows: [paid("p", "2026-08-10", "0.27")] }, broke], [AHEAD]: { rows: [] } };
  for (const page of [shown("Dividends", kept), draw(<DetailsSections item={ITEM} keyStats={false} shown={new Set(["Dividends"])} />, kept)]) {
    expect(page).toContain("fc-bar");
    expect(words(page)).not.toContain("could not be read");
  }
});

test("a tab's foot names every provider of what it draws, and one that served nothing of it is not named", () => {
  const foot = (html: string) => words(html.match(/data-eid="financials\.source"[^>]*>(.*?)<\/span>/s)?.[1] ?? "").trim();
  const calls = { rows: [{ ...call(2026, 3, "2026-10-27"), provider: "two" }] };
  expect(foot(shown("Earnings", { [REPORTS]: REPORTED, [CALLS]: calls }))).toBe("One Data and Two Views");
  expect(foot(shown("Earnings", { [REPORTS]: refused("earnings"), [CALLS]: calls }))).toBe("Two Views");
  const ratings = { rows: [{ symbol: "QLPT", item: ITEM, knowable_utc: 1, firm: "Firm", action: "up", grade_to: "Buy", provider: "two" }] };
  expect(foot(shown("Forecast", { [`get/estimates?${ASKED}`]: refused("estimates"), [`get/ratings?${ASKED}&limit=50`]: ratings }))).toBe("Two Views");
});

test("Details draws the last reports and dividends with a way to the rest, and says why where nothing serves them", () => {
  const details = (answers: Record<string, unknown>) => draw(<DetailsSections item={ITEM} keyStats={false} shown={new Set(["Earnings", "Dividends"])} />, answers);
  const served = details({ [REPORTS]: REPORTED, [ACTIONS]: { rows: [paid("a", "2026-08-10", "0.26")] }, [AHEAD]: { rows: [] } });
  expect(served.match(/data-tip="Reported /g)).toHaveLength(2);
  expect(served).toContain('data-tip="Amount 0.26"');
  for (const more of ["More earnings", "More dividends"]) expect(served).toContain(more);
  expect(unserved(served)).toBe(0);
  const none = details({ [REPORTS]: refused("earnings"), [ACTIONS]: refused("corporate_actions"), [AHEAD]: refused("corporate_actions") });
  expect(unserved(none)).toBe(2);
  expect(none).not.toContain("More ");
});
