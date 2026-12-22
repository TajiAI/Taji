// The ticket's words off a tick: the decimals a tick prints at, and the place button's line.

/** The decimals a tick prints at: 0.25 two, 1e-8 eight. */
export function decimalsOf(tick: number): number {
  const [digits, exp] = tick.toExponential().split("e");
  return Math.max(0, (digits!.split(".")[1]?.length ?? 0) - Number(exp));
}

const WORD: Record<string, string> = {
  limit: "LIMIT",
  stop: "STOP",
  market: "MARKET",
  trailing_stop: "TRAILING STOP",
  moo: "MARKET ON OPEN",
  moc: "MARKET ON CLOSE",
  loo: "LIMIT ON OPEN",
  loc: "LIMIT ON CLOSE",
};

/** The place button's second line: `1 AAPL @ 340.56 LIMIT`, `0.01 BTCUSD MARKET`, a stop limit's both prices. */
export function placeLine(qty: string, symbol: string, price: string | null, type: string, limit: string | null = null): string {
  if (type === "stop_limit") return `${qty} ${symbol} STOP ${price} LIMIT ${limit ?? price}`;
  return `${qty} ${symbol}${price === null ? "" : ` @ ${price}`} ${WORD[type] ?? type.toUpperCase()}`;
}
