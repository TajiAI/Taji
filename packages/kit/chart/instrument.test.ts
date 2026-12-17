import { expect, test } from "bun:test";
import { axisTick, contractHead, DATED, EQUITY, fmtPrice, grouped, plainSymbol, groupText, inputTick, legWords, named, occOption, orderedItem, orderTick, precision, stepOn, rootOf, specOf, spell, spreadOf, typedSymbol, units, type Spec } from "./instrument";

const FUTURE: Spec = { ...EQUITY, class: "future", tick: 0.25, multiplier: 20 };
const CRYPTO: Spec = { ...EQUITY, class: "crypto", qty_step: null, min_qty: null };
const OPTION: Spec = { ...EQUITY, class: "option", tick: 0.01, multiplier: 100 };
const ZB: Spec = { ...FUTURE, tick: 1 / 32, multiplier: 1000, price_format: "32nds" };
const ZN: Spec = { ...ZB, tick: 1 / 64 };

test("the kernel's facts read as one tick where the ladder has one rung, beside the ladder", () => {
  const ladder = [{ from: "0", increment: "0.0001" }, { from: "1", increment: "0.01" }];
  expect(specOf({ item: "equity:SPY", class: "equity", price_format: "decimal", facts: { multiplier: "1", ticks: ladder, qty_step: "1", min_qty: "1" } })).toEqual({
    ...EQUITY,
    ticks: [
      { from: 0, increment: 0.0001 },
      { from: 1, increment: 0.01 },
    ],
  });
  const zn = { item: "future:ZNZ26", class: "future" as const, price_format: "32nds" as const, facts: { multiplier: "1000", ticks: [{ from: "0", increment: "0.015625" }] } };
  expect(specOf(zn)).toEqual({ ...ZN, qty_step: null, min_qty: null, ticks: [{ from: 0, increment: 1 / 64 }] });
  expect(specOf({ item: "index:$SPX", class: "index", price_format: "decimal", trades_as: null, facts: {} }).multiplier).toBeNull();
  expect(specOf(null)).toEqual(EQUITY);
});

test("a continuous future's root drops its `@`, `.c.N` or `N!` and reads a long run of digits", () => {
  expect(["ES.c.0", "@ES", "ES1!", "MNQ.c.1", "ES.c.1!", "ES", "123!", "ES.c.", "a.c.5.c.2"].map(rootOf)).toEqual(["ES", "ES", "ES", "MNQ", "ES.c.", "ES", "", "ES.c.", "a.c.5"]);
  const run = "0".repeat(200_000);
  expect([rootOf(run), rootOf(`${run}!`)]).toEqual([run, ""]);
});

test("a dated contract's spelling is a text match, a roll's none", () => {
  for (const dated of ["MNQZ26", "6EZ26", "ESZ6", "M2KH27"]) expect(DATED.test(dated)).toBe(true);
  for (const roll of ["@ES", "ES1!", "ES.c.0", "ES", "AAPL"]) expect(DATED.test(roll)).toBe(false);
});

test("an OCC option reads its expiry, strike and right", () => {
  expect(occOption("AAPL  261219C00220000")).toEqual({
    instrument: { Option: { root: "AAPL", expiry: "2026-12-19", strike: "220", right: "Call" } },
    label: "AAPL 19 Dec 26 220 C",
    short: "AAPL 220C 12/19",
  });
  expect(occOption("SPY270115P00412500")?.instrument).toEqual({ Option: { root: "SPY", expiry: "2027-01-15", strike: "412.5", right: "Put" } });
  expect(occOption("AAPL")).toBeNull();
  expect(named("AAPL261219C00220000", OPTION)).toBe("AAPL 19 Dec 26 220 C");
  expect(named("MNQZ26", FUTURE)).toBeNull();
});

test("a fill's instrument spells as the kernel's id, an option its OCC", () => {
  expect(spell({ Equity: { symbol: "AAPL" } })).toBe("AAPL");
  expect(spell({ Future: { root: "MES", year: 2026, month: 12 } })).toBe("MESZ26");
  expect(spell({ Crypto: { pair: "BTC/USD" } })).toBe("BTC/USD");
  expect(spell({ Option: { root: "AAPL", expiry: "2026-10-16", strike: "4.35", right: "Put" } })).toBe("AAPL261016P00004350");
});

test("a pair's units read as the draft carries them, trimmed and grouped; prices group", () => {
  expect(units("4050.22276225")).toBe("4,050.22276225");
  expect(units("1.239")).toBe("1.239");
  expect(units("2.50000000")).toBe("2.5");
  expect(units("0.00123456")).toBe("0.00123456");
  expect(groupText("24920.00")).toBe("24,920.00");
  expect(groupText("-1234567")).toBe("-1,234,567");
});

test("an order names the chart's item, a roll's the contract the kernel says it trades as", () => {
  const nqz26 = { Future: { root: "NQ", year: 2026, month: 12 } };
  expect(orderedItem("continuous:@NQ", { ...FUTURE, trades_as: nqz26 })).toBe("future:NQZ26");
  expect(orderedItem("future:NQZ26", { ...FUTURE, trades_as: nqz26 })).toBe("future:NQZ26");
  expect(orderedItem("equity:AAPL", { ...EQUITY, trades_as: { Equity: { symbol: "AAPL" } } })).toBe("equity:AAPL");
  const wire = { item: "continuous:NQ2!", class: "future" as const, price_format: "decimal" as const, trades_as: null, trades_as_why: "only the front contract trades", facts: {} };
  expect(specOf(wire)).toMatchObject({ trades_as: null, trades_as_why: "only the front contract trades" });
  const { trades_as: _, trades_as_why: __, ...reading } = wire;
  expect("trades_as" in specOf(reading)).toBe(false);
});

test("precision is the tick's, else the bars' most decimals within 2..8", () => {
  const bar = (p: number) => ({ o: p, h: p, l: p, c: p });
  const at = (tick: number | null) => ({ ...CRYPTO, tick });
  expect(precision([bar(0.12345), bar(0.1201)], CRYPTO)).toBe(5);
  expect(precision([bar(185.2), bar(185)], CRYPTO)).toBe(2);
  expect(precision([bar(0.000000001234)], CRYPTO)).toBe(8);
  expect(precision([], CRYPTO)).toBe(2);
  expect(precision([bar(4000)], at(0.25))).toBe(2);
  expect(precision([bar(1.1)], at(0.00005))).toBe(5);
  expect(precision([bar(110)], ZN)).toBe(6);
  expect(precision([bar(42000)], at(1))).toBe(0);
});

test("an equity without a tick prints cents, four decimals under $1, whatever float noise its bars carry", () => {
  const bar = (p: number) => ({ o: p, h: p, l: p, c: p });
  expect(precision([bar(333.630001), bar(335)], EQUITY)).toBe(2);
  expect(precision([bar(0.5123), bar(0.51)], EQUITY)).toBe(4);
  expect(precision([], EQUITY)).toBe(2);
});

test("an indicator's price input steps by the kernel's tick, an equity's cent, else not at all (no digits to derive one from)", () => {
  expect(inputTick({ ...FUTURE, tick: 0.1 })).toBe(0.1);
  expect(inputTick(EQUITY)).toBe(0.01);
  expect(inputTick({ ...CRYPTO, tick: null })).toBeUndefined();
  expect(inputTick({ ...OPTION, tick: null })).toBeUndefined();
});

test("an order snaps to the kernel's tick, else its ladder's rung at the order's own price, else the printed precision", () => {
  expect(orderTick({ ...FUTURE, tick: 0.1 }, 1, 2400)).toBe(0.1);
  const equity = specOf({ item: "equity:SPY", class: "equity", price_format: "decimal", facts: { ticks: [{ from: "0", increment: "0.0001" }, { from: "1", increment: "0.01" }] } });
  expect(orderTick(equity, 4, 1.0137)).toBe(0.01);
  expect(orderTick(equity, 2, 0.98)).toBe(0.0001);
  const penny = specOf({ item: "option:SPY261016P00500000", class: "option", price_format: "decimal", facts: { ticks: [{ from: "0", increment: "0.01" }, { from: "3", increment: "0.05" }] } });
  expect(orderTick(penny, 2, 2.95)).toBe(0.01);
  expect(orderTick(penny, 2, 3.5)).toBe(0.05);
  expect(orderTick(OPTION, 2, 0.5)).toBe(0.01);
  expect(orderTick(ZN, 6, 110)).toBe(1 / 64);
  expect(orderTick(CRYPTO, 5, 0.12)).toBe(0.00001);
  expect(orderTick(EQUITY, 4, 185.2)).toBe(0.0001);
});

test("a price axis steps on the kernel's tick, else on the coarsest rung its range reaches, so every label is a price it trades at", () => {
  const equity = specOf({ item: "equity:SPY", class: "equity", price_format: "decimal", facts: { ticks: [{ from: "0", increment: "0.0001" }, { from: "1", increment: "0.01" }] } });
  expect(axisTick(equity, 187.3, 189.1)).toBe(0.01);
  expect(axisTick(equity, 0.07, 0.074)).toBe(0.0001);
  expect(axisTick(equity, 0.95, 1.05)).toBe(0.01);
  const penny = specOf({ item: "option:SPY261016P00500000", class: "option", price_format: "decimal", facts: { ticks: [{ from: "0", increment: "0.01" }, { from: "3", increment: "0.05" }] } });
  expect(axisTick(penny, 1.2, 2.9)).toBe(0.01);
  expect(axisTick(penny, 3.4, 2.8)).toBe(0.05);
  // A credit's net reads the ladder on its size, as an order's does.
  expect(axisTick(penny, -3.4, -2.8)).toBe(0.05);
  expect(axisTick(penny, -0.5, 0.5)).toBe(0.01);
  expect(axisTick(FUTURE, 4999.7, 5001.1)).toBe(0.25);
  expect(axisTick(CRYPTO, 0.1, 0.2)).toBeNull();
});

test("a treasury prints points'32nds'sub-32nd; anything else grouped decimals", () => {
  const ZF: Spec = { ...ZN, tick: 1 / 128 };
  const ZT: Spec = { ...ZN, tick: 1 / 256 };
  expect(fmtPrice(102.75, ZB, 5)).toBe("102'24");
  expect(fmtPrice(104 + 11.5 / 32, ZN, 6)).toBe("104'11'5");
  expect(fmtPrice(110 + 4 / 32, ZN, 6)).toBe("110'04'0");
  expect(fmtPrice(103 + 14.25 / 32, ZF, 7)).toBe("103'14'2");
  expect(fmtPrice(103 + 14.75 / 32, ZF, 7)).toBe("103'14'7");
  expect(fmtPrice(101 + 24.375 / 32, ZT, 8)).toBe("101'24'3");
  expect(fmtPrice(-(9.5 / 32), ZN, 6)).toBe("\u22120'09'5");
  expect(fmtPrice(21480.25, FUTURE, 2)).toBe("21,480.25");
  expect(fmtPrice(-0.00014, CRYPTO, 5)).toBe("\u22120.00014");
  expect(fmtPrice(-0.000001, CRYPTO, 5)).toBe("0.00000");
});

test("a typed symbol upper-cases all but a roll's .c.<n>", () => {
  expect(typedSymbol(" es.c.0 ")).toBe("ES.c.0");
  expect(typedSymbol("ES.C.0")).toBe("ES.c.0");
  expect(typedSymbol("ES.c.0")).toBe("ES.c.0");
  expect(typedSymbol("aapl")).toBe("AAPL");
  expect(typedSymbol("brk.b")).toBe("BRK.B");
});

test("a spread reads as its legs' strikes", () => {
  const vertical = spreadOf("buy:1:AAPL261017C00190000,sell:1:AAPL261017C00195000")!;
  expect([vertical.label, vertical.short, vertical.legs.map(legWords)]).toEqual(["AAPL 190/195 C", "190/195C", ["+1 190 C", "−1 195 C"]]);
  const condor = spreadOf("buy:1:AAPL261017P00180000,sell:1:AAPL261017P00185000,sell:1:AAPL261017C00195000,buy:1:AAPL261017C00200000")!;
  expect(condor.label).toBe("AAPL 180P/185P/195C/200C");
  expect(named("BUY:1:AAPL261017C00190000,SELL:1:AAPL261017C00195000", OPTION)).toBe("AAPL 190/195 C");
  expect(spreadOf("buy:1:AAPL261017C00190000")).toBeNull();
  expect(spreadOf("AAPL")).toBeNull();
  expect(spreadOf("hold:1:AAPL261017C00190000,sell:1:AAPL261017C00195000")).toBeNull();
});

test("a future in a broker's spelling searches as its plain symbol; a pair and an index keep theirs", () => {
  expect(["/NQZ26", "/NQ", "/NQ[Z26]", "NQ[Z26]", " /nq[z26] "].map(plainSymbol)).toEqual(["NQZ26", "NQ", "NQZ26", "NQZ26", "nqz26"]);
  expect(["BTC/USD", "$SPX", "AAPL", "@ES", "/"].map(plainSymbol)).toEqual(["BTC/USD", "$SPX", "AAPL", "@ES", ""]);
});

test("the view's `charted` reaches the spec, absent when the pane draws its own symbol", () => {
  const charted = { Future: { root: "NQ", year: 2026, month: 12 } };
  const wire = { item: "continuous:@NQ", class: "future" as const, price_format: "decimal" as const, trades_as: charted, facts: {} };
  expect(specOf({ ...wire, charted }).charted).toEqual(charted);
  expect("charted" in specOf(wire)).toBe(false);
});

test("a continuous chart's header names the contract it trades as or charts, else the symbol alone", () => {
  const nqz26 = { Future: { root: "NQ", year: 2026, month: 12 } };
  expect(contractHead("@NQ", { ...FUTURE, trades_as: nqz26 })).toEqual({ text: "@NQ · NQZ26" });
  expect(contractHead("@NQ", { ...FUTURE, trades_as: nqz26, charted: nqz26 })).toEqual({ text: "NQZ26 (@NQ)" });
  expect(contractHead("@NQ", { ...FUTURE, trades_as: null, trades_as_why: "no contract stated" })).toEqual({ text: "@NQ", dim: " · no contract", why: "no contract stated" });
  expect(contractHead("@NQ", FUTURE)).toBeNull();
  expect(contractHead("NQZ26", { ...FUTURE, trades_as: nqz26 })).toBeNull();
  expect(contractHead("AAPL", { ...EQUITY, trades_as: { Equity: { symbol: "AAPL" } } })).toBeNull();
});

test("grouped builds one Intl.NumberFormat per digit count, not one per price", () => {
  const want = Array.from({ length: 100 }, (_, i) => `${(21540 + i).toLocaleString("en-US")}.00`);
  const Real = Intl.NumberFormat;
  let built = 0;
  Intl.NumberFormat = new Proxy(Real, { construct: (target, args) => (built++, Reflect.construct(target, args)) });
  const locale = Number.prototype.toLocaleString;
  let slow = 0;
  Number.prototype.toLocaleString = function (...args) { slow++; return locale.apply(this, args as never); };
  let got: string[];
  try {
    got = want.map((_, i) => grouped(21540 + i, 2));
    expect(grouped(1234.5, 0)).toBe("1,235");
  } finally {
    Intl.NumberFormat = Real;
    Number.prototype.toLocaleString = locale;
  }
  expect(got).toEqual(want);
  expect(built).toBeLessThanOrEqual(2);
  expect(slow).toBe(0);
});

test("stepOn steps along a ladder's rungs, the rung below at a boundary and onto the grid from off it", () => {
  const spx = [
    { from: 0, increment: 0.05 },
    { from: 3, increment: 0.1 },
  ];
  expect(stepOn(spx, 3, -1)).toBe(2.95);
  expect(stepOn(spx, 2.95, 1)).toBe(3);
  expect(stepOn(spx, 3, 1)).toBe(3.1);
  expect(stepOn(spx, 3.03, 1)).toBe(3.1);
  expect(stepOn(spx, 3.03, -1)).toBe(3);
  expect(stepOn(spx, 2.97, -1)).toBe(2.95);
  expect(stepOn(spx, 0.05, -1)).toBe(0.05);
  const penny = [
    { from: 0, increment: 0.01 },
    { from: 3, increment: 0.05 },
  ];
  expect(stepOn(penny, 2.99, 1)).toBe(3);
  expect(stepOn(penny, 3, -1)).toBe(2.99);
  expect(stepOn(penny, 1.1, 1)).toBe(1.11);
  expect(stepOn([{ from: 0, increment: 0.05 }], 1.2, 1)).toBe(1.25);
});
