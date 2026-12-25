import { expect, test } from "bun:test";
import { avgPrice, cents, exitConfirm, withdrawnLines, etClock, hue, etDay, etTime, fixed, money, percent, orderRow, positionName, price, qty, signed, signedMoney, size, sum, dollars } from "./rows";
import { order } from "./trades";

test("money is the venue's decimal, or a dash", () => {
  expect(money("100000.35")).toBe("$100,000.35");
  expect(money("-12.5")).toBe("−$12.50");
  expect(money(null)).toBe("—");
  expect(money("n/a")).toBe("—");
});

test("an account's money is drawn in the currency it is kept in: none stated is dollars, a word that is no code follows the figure", () => {
  expect([money("15000000", "JPY"), money("-12.5", "eur"), money(null, "JPY")]).toEqual(["¥15,000,000", "−€12.50", "—"]);
  expect([money("1000", "USD"), money("1000", null), money("1000", undefined)]).toEqual(["$1,000.00", "$1,000.00", "$1,000.00"]);
  expect([dollars("15000000.4", false, "JPY"), dollars("981.9", true, "GBP"), dollars("981.9", true, "USD")]).toEqual(["¥15,000,000", "+£982", "+$982"]);
  expect([money("1000", "BASE"), dollars("1000", false, "BASE")]).toEqual(["1,000.00 BASE", "1,000 BASE"]);
});

test("sum adds the wire's decimals exactly, or is null when any is missing", () => {
  expect(sum(["0.10", "0.20"])).toBe("0.30");
  expect(sum(["100000.35", "2500.1", "-3"])).toBe("102497.45");
  expect(sum(["-0.5", "0.25"])).toBe("-0.25");
  expect(money(sum(["100000.35", "2500.10"]))).toBe("$102,500.45");
  expect(sum(["100000.35", null])).toBeNull();
  expect(sum(["1", "n/a"])).toBeNull();
  expect(sum([])).toBeNull();
});

test("signed carries a true minus, never a hyphen", () => {
  expect(signed("350.00")).toBe("+350.00");
  expect(signed("-26.40")).toBe("−26.40");
  expect(signed("-26.40")).not.toContain("-");
  expect(signed("what")).toBe("what");
});

test("qty and price keep the wire's own digits", () => {
  expect(qty("500.000000")).toBe("500");
  expect(qty("0.250")).toBe("0.25");
  expect(price("212.4")).toBe("212.40");
  expect(price("212.4012")).toBe("212.4012");
  expect(price("24920")).toBe("24,920.00");
  expect(price(null)).toBe("—");
});

test("cents: P&L at two decimals, a price at two or up to six under 1", () => {
  expect(cents("-12345.67", true)).toBe("−12,345.67");
  expect(cents("42", true)).toBe("+42.00");
  expect(cents("0.5")).toBe("0.50");
  expect(cents("0.0000123")).toBe("0.000012");
  expect(cents("-0.0000123", true)).toBe("0.00");
  expect(cents("21480.125")).toBe("21,480.13");
  expect(cents("1.005")).toBe("1.01");
  expect(cents(null)).toBe("—");
  expect(cents("what")).toBe("what");
});

test("a P&L figure past the cent rounds to two decimals", () => {
  expect(cents("0.1500000000000000000000000001", true)).toBe("+0.15");
});

test("a P&L's hue is the sign of the figure shown: one that rounds to 0.00 takes none", () => {
  expect(cents("0.0005000000", true)).toBe("0.00");
  expect(hue("0.0005000000")).toBeUndefined();
  expect(hue("-0.004")).toBeUndefined();
  expect(hue("0.005")).toBe("up");
  expect(hue("-11.85")).toBe("down");
  expect(hue(null)).toBeUndefined();
});

test("the ET clocks read UTC seconds and RFC 3339 alike", () => {
  // 2026-09-18T17:41:02Z is 13:41:02 ET (EDT).
  expect(etTime(1_789_753_262)).toBe("13:41:02");
  expect(etClock("2026-09-18T17:41:02Z")).toBe("13:41");
  expect(etDay(1_789_753_262)).toBe("Fri 2026-09-18");
});

test("an equity limit of ours", () => {
  const row = orderRow({
    intent_id: "a1",
    intent: { kind: { Order: { instrument: { Equity: { symbol: "AMD" } }, side: "Sell", qty: "500", entry: { Limit: "214.20" }, tif: "Day" } } },
    state: "Working",
    line_state: "working",
    filled_qty: "0",
    limit_now: "214.20",
    stop_now: null,
    price_now: "214.20",
    resting_qty: "500",
    held: { take: "1", stop: "2" },
  });
  expect(row).toEqual({
    key: "a1",
    symbol: "AMD",
    label: "AMD",
    side: "SELL",
    qty: "500",
    type: "LIMIT",
    trail: null,
    price: "214.20",
    tif: "DAY",
    state: "working",
    oco: true,
    venueHeld: false,
    adopted: false,
    cancelable: true,
  });
});

test("a line that is not working cannot be cancelled", () => {
  const row = orderRow({
    intent_id: "d5",
    intent: { kind: { Order: { instrument: { Equity: { symbol: "AMD" } }, side: "Buy", qty: "1", entry: { Limit: "212.40" }, tif: "Day" } } },
    state: "Filled",
    line_state: "filled",
  });
  expect(row.cancelable).toBe(false);
});

test("a venue row is cancellable only when the venue says so", () => {
  const venue = { order_id: "v3", venue_held: true, symbol: "TSLA", side: "Sell", exec: "STP", price: "100.9", qty: "10", tif: "Day", state: "accepted" };
  expect(orderRow({ ...venue, cancelable: true }).cancelable).toBe(true);
  expect(orderRow(venue).cancelable).toBe(false);
});

test("a bracket reads its entry, a market entry is a bare word", () => {
  const row = orderRow({
    intent_id: "b2",
    intent: { kind: {
      Order: {
        instrument: { Equity: { symbol: "SPY" } },
        side: "Buy",
        qty: "25",
        entry: "Market",
        exits: [{ qty: "25", take: "670.00", stop: { price: "650.00" } }],
        tif: "Gtc",
      },
    } },
    state: "Working",
    line_state: null,
    filled_qty: "25",
    price_now: null,
    limit_now: null,
    stop_now: null,
    resting_qty: null,
    held: null,
  });
  expect(row.type).toBe("MARKET");
  expect(row.qty).toBe("25");
  expect(row.state).toBe("Working");
  expect(row.oco).toBe(false);
});

test("a venue-held row maps its own fields", () => {
  const row = orderRow({
    order_id: "v3",
    venue_held: true,
    symbol: "TSLA",
    side: "Sell",
    exec: "STP",
    price: "100.9",
    qty: "10",
    tif: "Day",
    state: "accepted",
    cancelable: true,
  });
  expect(row).toMatchObject({ key: "v3", type: "STOP", price: "100.90", state: "accepted", venueHeld: true });
});

test("a venue-held stop limit shows its limit and its stop; one price shows alone", () => {
  const venue = { order_id: "v4", venue_held: true, symbol: "AAPL", side: "Buy", qty: "10", tif: "Day", state: "accepted", cancelable: true };
  expect(orderRow({ ...venue, exec: "STP LMT", price: "99", limit: "100", stop: "99" })).toMatchObject({ type: "STOP LIMIT", price: "100.00 (stop 99.00)" });
  expect(orderRow({ ...venue, exec: "STP", price: "99", limit: null, stop: "99" }).price).toBe("99.00");
  expect(orderRow({ ...venue, exec: "LMT", price: "100", limit: "100", stop: null }).price).toBe("100.00");
  expect(orderRow({ ...venue, exec: "STP", price: "99" }).price).toBe("99.00");
});

test("an own stop limit shows its limit and its stop, and the same words as a venue's", () => {
  const ours = (entry: object, now: object) =>
    orderRow({ intent_id: "s1", intent: { kind: { Order: { instrument: { Equity: { symbol: "AAPL" } }, side: "Buy", qty: "10", entry, tif: "Day" } } }, state: "Acked", line_state: "WORKING", resting_qty: "10", ...now });
  const sl = ours({ StopLimit: { stop: "99", limit: "100" } }, { price_now: "99", limit_now: "100", stop_now: "99" });
  expect(sl).toMatchObject({ type: "STOP LIMIT", price: "100.00 (stop 99.00)" });
  expect(ours({ Stop: "99" }, { price_now: "99", limit_now: null, stop_now: "99" }).price).toBe("99.00");
  expect(ours({ Limit: "100" }, { price_now: "100", limit_now: "100", stop_now: null }).price).toBe("100.00");
  const venue = (exec: string) => orderRow({ order_id: "v", venue_held: true, symbol: "AAPL", side: "Buy", qty: "10", exec, state: "accepted" }).type;
  expect([venue("LMT"), venue("STP"), venue("STP LMT"), venue("MKT"), venue("TRAIL")]).toEqual(["LIMIT", "STOP", "STOP LIMIT", "MARKET", "TRAIL"]);
});

test("a future, a pair and an option name what they trade", () => {
  const ours = (kind: object) => orderRow({ intent_id: "f1", intent: { kind }, state: "Acked", line_state: "WORKING", price_now: "1", resting_qty: "1" });
  expect(ours({ Order: { instrument: { Future: { root: "MNQ", year: 2026, month: 12 } }, side: "Sell", qty: "1", entry: { Stop: "24800" }, tif: "Day" } })).toMatchObject({
    symbol: "MNQZ26",
    side: "SELL",
    type: "STOP",
  });
  const pair = { intent_id: "c1", state: "Acked", line_state: "WORKING", price_now: "0.126", resting_qty: "4050.22276225" };
  expect(orderRow({ ...pair, intent: { kind: { Order: { instrument: { Crypto: { pair: "DOGE/USD" } }, side: "Buy", qty: "4050.22276225", entry: { Limit: "0.126" }, tif: "Gtc" } } } })).toMatchObject({
    symbol: "DOGE/USD",
    qty: "4,050.22276225",
    tif: "GTC",
  });
  const call = { Option: { root: "AAPL", expiry: "2025-10-17", strike: "190", right: "Call" } };
  expect(ours({ Order: { instrument: call, side: "Sell", effect: "Close", qty: "2", entry: { Limit: "3.60" }, tif: "Day" } })).toMatchObject({
    symbol: "AAPL251017C00190000",
    label: "AAPL 190C 10/17",
    side: "SELL",
  });
  expect(ours({ Order: { instrument: { Future: { root: "MNQ", year: 2026, month: 12 } }, side: "Buy", qty: "2", entry: { Limit: "24850" }, exits: [{ qty: "2", take: "24900", stop: { price: "24800" } }], tif: "Day" } })).toMatchObject({
    symbol: "MNQZ26",
    type: "LIMIT",
  });
});

test("a shape the page does not know is still a row", () => {
  const row = orderRow({ intent_id: "c4", intent: { kind: { Spread: null } }, state: "Working" });
  expect(row).toMatchObject({ key: "c4", symbol: "?", type: "Spread", state: "Working" });
});

test("a position names an option by its short name, anything else by its symbol", () => {
  expect(positionName("NFLX261120C00082500")).toBe("NFLX 82.5C 11/20");
  expect(positionName("AAPL")).toBe("AAPL");
  expect(positionName("BTC/USD")).toBe("BTC/USD");
});

test("an average the kernel divided out prints at its instrument's digits, rounded from the text, never all 28", () => {
  // Bought 1, 1 and 1 at 100, 100 and 101: Trade history's entry, Order history's Fill price.
  const third = "100.3333333333333333333333333";
  expect(avgPrice(third, { Equity: { symbol: "AMD" } })).toBe("100.33");
  expect(avgPrice("0.123500001", { Equity: { symbol: "SNDL" } })).toBe("0.1235");
  expect(avgPrice("2.005", { Option: { root: "NFLX", expiry: "2026-10-16", strike: "700", right: "Call" } })).toBe("2.01");
  // A crypto pair keeps its own digits, to 8.
  expect(avgPrice(third, { Crypto: { pair: "BTC/USD" } })).toBe("100.33333333");
  expect(avgPrice("83072.59", { Crypto: { pair: "BTC/USD" } })).toBe("83,072.59");
  expect(avgPrice("0.000017402", { Crypto: { pair: "SHIB/USD" } })).toBe("0.0000174");
  expect(avgPrice("1234.5", null)).toBe("1,234.50");
  expect(avgPrice("-0.125", { Equity: { symbol: "X" } })).toBe("−0.125");
  expect(avgPrice(null, null)).toBe("—");
  // Exactly six places, half away from zero, as the Balance history sentence prints.
  expect([fixed(third, 6), fixed("7772.75", 6), fixed("0.0000005", 6), fixed("50", 6)]).toEqual(["100.333333", "7772.750000", "0.000001", "50.000000"]);
});

test("dollars glance to the whole dollar, a P&L with its sign and a true minus", () => {
  expect([dollars("400000.07"), dollars("981.9", true), dollars("-210.5", true), dollars(null)]).toEqual(["$400,000", "+$982", "−$211", "—"]);
  expect([signedMoney("612.3"), signedMoney("-96"), signedMoney("0"), signedMoney(null)]).toEqual(["+$612.30", "−$96.00", "$0.00", "—"]);
});

test("a figure that rounds to zero reads no sign: no loss or gain of zero", () => {
  expect([money("-0.004"), signedMoney("-0.004"), signedMoney("0.004"), dollars("-0.4"), dollars("-0.4", true)]).toEqual(["$0.00", "$0.00", "$0.00", "$0", "$0"]);
});

test("percent is two decimals with a true minus, no minus on a zero, a dash for none", () => {
  expect(percent(1.396)).toBe("1.40%");
  expect(percent(-1.396)).toBe("−1.40%");
  expect(percent(-0.001)).toBe("0.00%");
  expect(percent(null)).toBe("—");
});

test("size: short sizes", () => {
  expect([size(120), size(1040), size(12_500), size(2_400_000), size(0.0327), size(49.11882306), size(0.000135016)]).toEqual(["120", "1.04K", "12.5K", "2.4M", "0.0327", "49.12", "0.000135"]);
});

test("size: a size rounding to a thousand thousands rolls to 1M", () => {
  expect([size(999_499), size(999_500), size(999_999), size(999.5)]).toEqual(["999K", "1M", "1M", "999.5"]);
});

test("a close or a reverse names every order it cancels, none said with none", () => {
  const limit = { side: "Buy", type: "Limit", qty: "100", limit: "180", stop: null } as const;
  const stop = { side: "Sell", type: "Stop limit", qty: "5", limit: "174", stop: "175" } as const;
  expect(withdrawnLines([])).toEqual([]);
  expect(withdrawnLines([], [limit])).toEqual(["Cancels 1 order:", "Buy Limit 100 @ 180.00"]);
  expect(withdrawnLines([], [limit, stop])).toEqual(["Cancels 2 orders:", "Buy Limit 100 @ 180.00", "Sell Stop limit 5 @ 174.00 (stop 175.00)"]);
  expect(withdrawnLines([], [{ side: "Sell", type: "Trailing stop (2%)", qty: "3", limit: null, stop: null }])[1]).toBe("Sell Trailing stop (2%) 3");
});

test("a close's and a reverse's dialogs list an order Taji holds for a rule beside the venue's, one that ended not", () => {
  const kind = (side: string, price: string) => ({ Order: { instrument: { Equity: { symbol: "SPY" } }, side, qty: "3", entry: { Limit: price }, tif: "Day" } });
  const rows = [
    { intent_id: "a", intent: { kind: kind("Sell", "510") }, state: "Acked", line_state: "WORKING", resting_qty: "1" },
    { intent_id: "b", account: "taji_sim", symbol: "SPY", kind: kind("Sell", "400"), state: "held", held_by: "taji" },
    { intent_id: "c", account: "taji_sim", symbol: "SPY", kind: kind("Buy", "390"), state: "cancelled", held_by: "taji" },
    { order_id: "v", venue_held: true, symbol: "SPY", side: "sell", qty: "5", exec: "LMT", limit: "520", stop: null, state: "new", cancelable: true },
  ].map(order);
  for (const which of ["close", "reverse"] as const)
    expect(exitConfirm(which, "SPY", "4", "500", rows).lines.slice(1)).toEqual(["Cancels 2 orders:", "Sell Limit 1 @ 510.00", "Sell Limit 3 @ 400.00, held by Taji"]);
});
