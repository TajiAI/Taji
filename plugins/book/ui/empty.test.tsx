import { expect, test } from "bun:test";
import { renderToStaticMarkup } from "react-dom/server";
import Analytics, { spans } from "./Analytics";
import { Grid } from "./Trading";

const text = (html: string) => html.replace(/<[^>]*>/g, "|").split("|").filter(Boolean);

test("an empty tab keeps its column heads over the empty line", () => {
  const html = renderToStaticMarkup(<Grid cols={[{ head: "Time", cell: () => null }, { head: "Text", cell: () => null }]} rows={[]} rowKey={() => ""} />);
  expect(text(html)).toEqual(["Time", "Text", "There is no trading data here yet"]);
  expect(html).not.toContain("<tbody");
});

test("Analytics with no close shows its four stats as —, Performance, and Not enough data to show", () => {
  expect(text(renderToStaticMarkup(<Analytics figures={null} zone="America/New_York" />))).toEqual([
    "Profitable trades", "—", "Profit factor", "—", "Expectancy", "—", "Average R:R", "—", "Performance", "Not enough data to show",
  ]);
});

test("Analytics over an account with no closed trade reads as one with none", () => {
  const none = { trades: 0, wins: 0, losses: 0, unpriced: 1, win_rate: null, profit_factor: null, expectancy: null, reward_risk: null, max_drawdown: null, curve: [], drawdowns: [] };
  expect(text(renderToStaticMarkup(<Analytics figures={none} zone="America/New_York" />))).toContain("Not enough data to show");
});

test("Analytics prints the kernel's figures over four fixed closes, never its own sums", () => {
  const figures = {
    trades: 4,
    wins: 1,
    losses: 3,
    unpriced: 0,
    win_rate: "25",
    profit_factor: "0.0003390076761023803182071337",
    expectancy: "-103.2075",
    reward_risk: "0.0010170230767610238031820713",
    max_drawdown: "412.83",
    curve: [],
    drawdowns: [],
  };
  expect(text(renderToStaticMarkup(<Analytics figures={figures} zone="America/New_York" />)).slice(0, 10)).toEqual([
    "Profitable trades", "25.00% ", "1/4", "Profit factor", "0", "Expectancy", "−103.21", " USD", "Average R:R", "0",
  ]);
});

test("a drawdown's bar runs from its peak to the last point under it, from the curve's start when the peak is 0", () => {
  const points = (pnl: number[]) => pnl.map((p, i) => ({ at: 10 + i, pnl: p }));
  // Four closes: under from the first, never back.
  expect(spans(points([-412.5, -412.36, -412.82, -412.83]), [{ peak_at: null, trough_at: 13, recovered_at: null, depth: "412.83" }])).toEqual([[0, 3]]);
  // 10, 5, 12, 8: one run recovered at the third, one still under.
  expect(
    spans(points([10, 5, 12, 8]), [
      { peak_at: 10, trough_at: 11, recovered_at: 12, depth: "5" },
      { peak_at: 12, trough_at: 13, recovered_at: null, depth: "4" },
    ]),
  ).toEqual([
    [0, 1],
    [2, 3],
  ]);
  // Two closes in the peak's second: the bar starts at the later.
  expect(spans([{ at: 5, pnl: 1 }, { at: 5, pnl: 3 }, { at: 6, pnl: 2 }], [{ peak_at: 5, trough_at: 6, recovered_at: null, depth: "1" }])).toEqual([[1, 2]]);
});

test("a drawdown whose peak is not on the curve draws no bar, and the next one still finds its own", () => {
  const points = [10, 5, 12, 8].map((pnl, i) => ({ at: 10 + i, pnl }));
  expect(
    spans(points, [
      { peak_at: 99, trough_at: 11, recovered_at: 12, depth: "5" },
      { peak_at: 12, trough_at: 13, recovered_at: null, depth: "4" },
    ]),
  ).toEqual([[2, 3]]);
});

test("All accounts tells each account's Analytics apart", () => {
  const html = renderToStaticMarkup(
    <>
      <Analytics figures={null} zone="America/New_York" name="Paper" account="alpaca_paper_1" />
      <Analytics figures={null} zone="America/New_York" name="Live" account="ibkr_live_2" />
    </>,
  );
  expect(html).toContain('data-eid="trading.analytics.alpaca_paper_1"');
  expect(html).toContain('data-eid="trading.analytics.ibkr_live_2"');
  expect(renderToStaticMarkup(<Analytics figures={null} zone="America/New_York" />)).toContain('data-eid="trading.analytics"');
});

test("while its books are read a tab keeps its heads over no rows and says no empty line", () => {
  const html = renderToStaticMarkup(<Grid pending cols={[{ head: "Time", cell: () => null }]} rows={[]} rowKey={() => ""} />);
  expect(text(html)).toEqual(["Time"]);
});

test("Analytics still unread draws no stat and no empty line; read with no close, it says so", () => {
  const unread = text(renderToStaticMarkup(<Analytics figures={undefined} zone="America/New_York" />));
  expect(unread).toEqual(["Profitable trades", "Profit factor", "Expectancy", "Average R:R", "Performance"]);
});
