import { expect, test } from "bun:test";
import { COLUMNS, count, sideFit, dollars, figures, greek, lines, pct, spotIndex, strikeText } from "./model";
import { percent } from "@taji/kit/book/rows";
import type { ChainRow } from "@taji/plugin";

const row = (contract: string, more: Partial<ChainRow> = {}): ChainRow => ({
  contract,
  root: "SPY",
  expiry: "2026-11-02",
  strike: String(Number(contract.slice(-8)) / 1000),
  right: contract.at(-9) === "C" ? "call" : "put",
  ...more,
});

test("a contract's figures are its row's columns, null where the row states none", () => {
  const f = figures(row("SPY261102C00590000", { bid: "2.02", ask: "2.04", mid: "2.03", delta: "0.51", open_interest: 1200, std_dev: "0.0131" }));
  expect([f.occ, f.bid, f.ask, f.mid, f.delta, f.oi, f.std_dev, f.iv]).toEqual(["SPY261102C00590000", 2.02, 2.04, 2.03, 0.51, 1200, 0.0131, null]);
});

test("an expiry's rows are lines by strike ascending, a call and a put on each", () => {
  const drawn = lines([row("SPY261102P00595000"), row("SPY261102C00590000"), row("SPY261102P00590000")]);
  expect(drawn.map((line) => [line.strike, line.call?.occ ?? null, line.put?.occ ?? null])).toEqual([
    [590, "SPY261102C00590000", "SPY261102P00590000"],
    [595, null, "SPY261102P00595000"],
  ]);
});

test("the spot pill stands before the first strike at or above spot, past the last above them all, nowhere without a spot", () => {
  const drawn = lines([585, 590, 595].map((k) => row(`SPY261102C00${k}000`)));
  expect([spotIndex(drawn, 591.2), spotIndex(drawn, 590), spotIndex(drawn, 600), spotIndex(drawn, 500), spotIndex(drawn, null)]).toEqual([2, 1, 3, 0, -1]);
});

test("figures read signed, as money: a figure rounding to zero carries no sign", () => {
  expect([greek(-0.001), greek(-0.0004, 3), pct(-0.00001), percent(-0.004)]).toEqual(["0.00", "0.000", "0.00%", "0.00%"]);
  expect([greek(-0.21), pct(-0.0123), percent(-1.5)]).toEqual(["−0.21", "−1.23%", "−1.50%"]);
  expect([dollars(27.1), dollars(-39.65), dollars(1234.5), dollars(null)]).toEqual(["$27.10", "−$39.65", "$1,234.50", "—"]);
});

test("each side holds the whole columns that fit beside the 476px centre, all of them on a wide pane, part of one on a sliver", () => {
  const all = COLUMNS.reduce((sum, one) => sum + one.width, 0);
  expect([sideFit(476 + 2 * all + 40), sideFit(1440), sideFit(900), sideFit(476 + 2 * 50)]).toEqual([all, all - 64, 71 + 66 + 66, 50]);
});

test("a figure is written by a kept formatter: none is made per cell", () => {
  const locale = Number.prototype.toLocaleString;
  let made = 0;
  Number.prototype.toLocaleString = function (...args: Parameters<typeof locale>) {
    made++;
    return locale.apply(this, args);
  };
  try {
    expect([dollars(1234.5), greek(0.5, 4), pct(0.2), count(1200), strikeText(602.5)]).toEqual(["$1,234.50", "0.5000", "20.00%", "1,200", "602.5"]);
    expect(made).toBe(0);
  } finally {
    Number.prototype.toLocaleString = locale;
  }
});
