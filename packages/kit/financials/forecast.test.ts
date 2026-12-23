import { expect, test } from "bun:test";
import { actionWord, estimatesOf, gradeMove, priceTargetOf, ratingKey, targetMove, trackOf, viewsOf, type Estimate, type Rating } from "./forecast";

const analyst = (line: string, value: string, knowable_utc = 2) => ({ symbol: "QLPT", knowable_utc, kind: "analyst", period: "snapshot", line, value, unit: "usd" });
const estimate = (line: Estimate["line"], period_end_date: string, more: Partial<Estimate> = {}): Estimate => ({
  symbol: "QLPT", knowable_utc: 1, period: "annual", period_end_date, line, low: "90", mean: "100", high: "110", analysts: 12, unit: "usd", provider: "one", ...more,
});
const rating = (more: Partial<Rating>): Rating => ({
  symbol: "QLPT", knowable_utc: 1, date: "2026-09-28", firm: "Harrow & Pine", analyst: null, action: "maintain", grade_from: null, grade_to: null, target_from: null, target_to: null, provider: "one", ...more,
});

test("the price target is the newest of each line, a firm's own dated target aside, its upside off that same mean", () => {
  const rows = [analyst("target_price", "120"), analyst("target_price", "150", 1), analyst("target_price", "180", 2), analyst("target_low", "80", 1), analyst("target_low", "90"), analyst("target_high", "160"), analyst("target_upside", "20")];
  expect(priceTargetOf({ rows })).toEqual({ low: 90, mean: 120, high: 160, upside: 20 });
  // A mean with no last price to measure it by keeps its figure; an older mean's upside is not this one's.
  expect(priceTargetOf({ rows: [analyst("target_price", "120")] })).toEqual({ low: null, mean: 120, high: null, upside: null });
  expect(priceTargetOf({ rows: [analyst("target_price", "120", 3), analyst("target_upside", "20")] })!.upside).toBeNull();
  for (const none of [null, { rows: [] }, { rows: [analyst("analyst_buy", "8")] }]) expect(priceTargetOf(none)).toBeNull();
});

test("the track's scale holds the last price, inside the targets or outside them", () => {
  const target = { low: 100, mean: 150, high: 200, upside: null };
  expect(trackOf(target, 125)).toEqual({ low: 0, high: 100, mean: 50, last: 25 });
  expect(trackOf(target, 0)).toEqual({ low: 50, high: 100, mean: 75, last: 0 });
  expect(trackOf(target, 300)).toEqual({ low: 0, high: 50, mean: 25, last: 100 });
  expect(trackOf(target, null)).toEqual({ low: 0, high: 100, mean: 50, last: null });
  // One target alone is a point, not a division by nothing; no stated end is no track.
  expect(trackOf({ low: 100, mean: 100, high: 100, upside: null }, 100)).toEqual({ low: 50, high: 50, mean: 50, last: 50 });
  expect(trackOf({ ...target, low: null }, 125)).toBeNull();
});

test("views are counted as stated: a zero is a count, a view nobody states is left out", () => {
  expect(viewsOf({ rows: [analyst("analyst_sell", "0"), analyst("analyst_buy", "21"), analyst("analyst_buy", "19", 1)] })).toEqual([{ name: "Buy", count: 21 }, { name: "Sell", count: 0 }]);
  expect(viewsOf({ rows: [analyst("target_price", "120")] })).toEqual([]);
});

test("estimates are a column a period end, oldest first, each line its mean over its high, low and analysts; a line nobody states is left out", () => {
  const rows = [
    estimate("net_income", "2027-09-30", { analysts: null }),
    estimate("revenue", "2027-09-30", { mean: "120", provider: "two" }),
    estimate("revenue", "2026-09-30"),
    estimate("eps", "2027-06-30", { period: "quarterly", mean: "1.5" }),
  ];
  const annual = estimatesOf(rows, "annual", "2026-12-01")!;
  expect(annual).toMatchObject({ periods: ["FY ending Sep 2026", "FY ending Sep 2027"], dates: ["2026-09-30", "2027-09-30"], currency: "USD" });
  expect(annual.lines).toEqual([
    {
      name: "Revenue", unit: "money", values: [100, 120], providers: ["one", "two"],
      children: [
        { name: "High", unit: "money", values: [110, 110], providers: ["one", "two"] },
        { name: "Low", unit: "money", values: [90, 90], providers: ["one", "two"] },
        { name: "Analysts", unit: "count", values: [12, 12], providers: ["one", "two"] },
      ],
    },
    {
      name: "Net income", unit: "money", values: [null, 100], providers: [null, "one"],
      children: [
        { name: "High", unit: "money", values: [null, 110], providers: [null, "one"] },
        { name: "Low", unit: "money", values: [null, 90], providers: [null, "one"] },
      ],
    },
  ]);
  const quarterly = estimatesOf(rows, "quarterly", "2026-12-01")!;
  expect(quarterly.periods).toEqual(["Q ending Jun 2027"]);
  expect(quarterly.lines.map((one) => [one.name, one.unit])).toEqual([["EPS", "price"]]);
  expect(estimatesOf(rows.slice(0, 1), "quarterly", "2026-12-01")).toBeNull();
  // It opens on the period under way, one that ends today still; on its last where every one has ended.
  expect([annual.opens, estimatesOf(rows, "annual", "2026-09-30")!.opens, estimatesOf(rows, "annual", "2027-10-01")!.opens]).toEqual([1, 0, undefined]);
});

test("a line names its currency only where it is stated and is not the head's; one of no stated currency leaves the head naming none", () => {
  const named = (units: [Estimate["line"], string | null][]) => {
    const table = estimatesOf(units.map(([line, unit]) => estimate(line, "2027-03-31", { unit })), "annual", "2026-12-01")!;
    return [table.currency, table.lines.map((one) => one.name)];
  };
  expect(named([["revenue", "jpy"], ["eps", "usd"], ["net_income", "jpy"]])).toEqual(["JPY", ["Revenue", "EPS (USD)", "Net income"]]);
  expect(named([["revenue", null], ["eps", null]])).toEqual([null, ["Revenue", "EPS"]]);
  expect(named([["revenue", "jpy"], ["eps", null]])).toEqual([null, ["Revenue (JPY)", "EPS"]]);
});

test("a rating names its action, and each side it moved from where stated and not the same", () => {
  expect((["upgrade", "downgrade", "initiate", "maintain", "reiterate", null] as const).map(actionWord)).toEqual(["Upgrade", "Downgrade", "Initiated", "Maintained", "Reiterated", "Target set"]);
  const up = rating({ action: "upgrade", grade_from: "Hold", grade_to: "Buy", target_from: "100", target_to: "125.5" });
  expect([gradeMove(up), targetMove(up)]).toEqual([{ to: "Buy", from: "Hold" }, { to: "125.50", from: "100.00" }]);
  const same = rating({ grade_from: "Buy", grade_to: "Buy", target_from: "125.5", target_to: "125.50" });
  expect([gradeMove(same), targetMove(same)]).toEqual([{ to: "Buy", from: null }, { to: "125.50", from: null }]);
  const target = rating({ action: null, target_to: "130" });
  expect([gradeMove(target), targetMove(target)]).toEqual([{ to: "—", from: null }, { to: "130.00", from: null }]);
  expect(gradeMove(rating({ grade_from: "Buy" }))).toEqual({ to: "—", from: "Buy" });
});

test("a firm's grade and its target of one day, apart where the provider states more than one of either, each keep a row", () => {
  const day = [rating({ grade_to: "Buy" }), rating({ grade_to: "Hold" }), rating({ action: null, target_to: "130" })];
  expect(new Set(day.map(ratingKey)).size).toBe(3);
});
