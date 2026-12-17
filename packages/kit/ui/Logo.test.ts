import { expect, test } from "bun:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import Logo, { logoKey } from "./Logo";
import * as module from "./Logo";
import { textOf } from "../test/text";

test("only the categories the logo service serves are asked: an equity or option's underlying, stocks then etfs", () => {
  expect(logoKey("AAPL", "equity")).toEqual(["stocks/AAPL", "etfs/AAPL"]);
  expect(logoKey("VOO", "equity")).toEqual(["stocks/VOO", "etfs/VOO"]);
  expect(logoKey("SPY", "equity", "etf")).toEqual(["etfs/SPY", "stocks/SPY"]);
  expect(logoKey("AAPL", "equity", "stock")).toEqual(["stocks/AAPL", "etfs/AAPL"]);
  expect(logoKey("AAPL260925C00120000", "option")).toEqual(["stocks/AAPL", "etfs/AAPL"]);
});

test("a class the service does not serve asks nothing and draws its letter", () => {
  for (const [symbol, cls] of [["ES.c.0", "future"], ["BTC/USD", "crypto"], ["EUR/USD", "forex"], ["$SPX", "index"], ["ESZ26 C6000", "future_option"]]) {
    expect(logoKey(symbol!, cls!)).toEqual([]);
    const markup = renderToStaticMarkup(createElement(Logo, { symbol: symbol!, cls: cls!, size: 18 }));
    expect(markup).not.toContain("/app/logo/");
    expect(markup).toContain(`data-letter="${symbol!.replace(/^\$/, "").charAt(0)}"`);
  }
});

test("no exchange logo is drawn: the service holds no exchanges", () => {
  expect(Object.keys(module)).toEqual(["default", "logoKey"]);
});

test("a disc's letter is drawn from an attribute, never a text node a control's visible words would hold", () => {
  const markup = renderToStaticMarkup(createElement(Logo, { symbol: "SPY", cls: "equity", size: 18 }));
  expect(markup).toContain('<i class="logo-disc" data-letter="S">');
  expect(textOf(markup)).toBe("");
});
