import { expect, test } from "bun:test";
import type { Post } from "../trade/acts";
import { rootOf } from "@taji/kit/chart/instrument";
import { Refused } from "../state/wire";
import { comparePost, continuousHit, enterTakes, futureHits, folded, gathered, heldDraft, justUnlocked, noRows, remembered, rootPick, rooted, uncompare } from "./SymbolSearch";

test("a continuous future's root, in every provider's spelling", () => {
  expect(["ES.c.0", "@ES", "ES1!", "MNQ.c.1"].map(rootOf)).toEqual(["ES", "ES", "ES", "MNQ"]);
});

test("a root lists its continuous row, then its dated contracts by expiry with the kernel's days left", () => {
  const rows = [
    { symbol: "MNQH27", item: "future:MNQH27", expiry: "2027-03-19", dte: 170 },
    { symbol: "MNQZ26", item: "future:MNQZ26", expiry: "2026-12-18", dte: 79 },
    { symbol: "@MNQ", item: "continuous:@MNQ", expiry: null },
  ];
  expect(futureHits(rows, "tradestation")).toEqual([
    { symbol: "@MNQ", item: "continuous:@MNQ", name: "continuous · front contract", cls: "future", provider: "tradestation" },
    { symbol: "MNQZ26", item: "future:MNQZ26", name: "18 Dec 26 · 79d", cls: "future", provider: "tradestation" },
    { symbol: "MNQH27", item: "future:MNQH27", name: "19 Mar 27 · 170d", cls: "future", provider: "tradestation" },
  ]);
});

test("a pick goes to the front of the recents once, ten at most", () => {
  const hit = (symbol: string) => ({ symbol, item: `equity:${symbol}`, name: "", cls: "equity", provider: "alpaca" });
  const recent = Array.from({ length: 10 }, (_, i) => hit(`S${i}`));
  expect(remembered(recent, hit("S3")).map((one) => one.symbol)).toEqual(["S3", "S0", "S1", "S2", "S4", "S5", "S6", "S7", "S8", "S9"]);
  expect(remembered(recent, hit("NEW")).map((one) => one.symbol)).toEqual(["NEW", ...recent.slice(0, 9).map((one) => one.symbol)]);
});

test("opened bare on a chart the field holds its ticker; a typed key, Compare and Add symbol hold what they were given", () => {
  expect(heldDraft("", "equity:AAPL", true)).toBe("AAPL");
  expect(heldDraft("", "index:$SPX", true)).toBe("$SPX");
  expect(heldDraft("M", "equity:AAPL", true)).toBe("M");
  expect(heldDraft("", "equity:AAPL", false)).toBe("");
  expect(heldDraft("", null, true)).toBe("");
});

/** What a post puts on the wire: its patches are the window's alone. */
const wire = (post: Post | null) => post && { path: post.path, body: post.body };

test("an added symbol's check posts the pane's compared list without it", () => {
  expect(wire(uncompare("desk/d1/chart/1", ["equity:QQQ", "equity:IWM"], "equity:QQQ"))).toEqual({ path: "desk/d1/chart/1/set_view", body: { compare: ["equity:IWM"] } });
});

test("Compare's pick posts the pane's compared list with it, even past three, so the kernel's refusal is the one said; a compared one posts nothing", () => {
  const [qqq, iwm, spy, dia] = ["QQQ", "IWM", "SPY", "DIA"].map((one) => `equity:${one}`);
  expect(wire(comparePost("desk/d1/chart/1", [qqq!], iwm!))).toEqual({ path: "desk/d1/chart/1/set_view", body: { compare: [qqq, iwm] } });
  expect(wire(comparePost("desk/d1/chart/1", [qqq!, iwm!, spy!], dia!))).toEqual({ path: "desk/d1/chart/1/set_view", body: { compare: [qqq, iwm, spy, dia] } });
  expect(comparePost("desk/d1/chart/1", [qqq!], qqq!)).toBeNull();
});

const answer = (...symbols: string[]) => ({ data: { provider: "alpaca", rows: symbols.map((symbol) => ({ symbol, item: `equity:${symbol}`, class: "equity" })) }, error: null });
const unanswered = { data: undefined, error: null };
const symbolsOf = (firsts: Parameters<typeof gathered>[0], fulls: Parameters<typeof gathered>[1], perClass?: number) => gathered(firsts, fulls, [undefined], perClass).map((hit) => hit.symbol);

test("the first read's rows draw before the full read answers", () => {
  expect(symbolsOf([answer("AAPL", "AAPU")], [unanswered])).toEqual(["AAPL", "AAPU"]);
});

test("the full read adds its rows under those shown, moving none, so the lit row stays", () => {
  expect(symbolsOf([answer("AAPU", "AAPL")], [answer("AAPL", "AAPB", "AAPU")])).toEqual(["AAPU", "AAPL", "AAPB"]);
});

test("two classes' firsts stay on top of either's added rows", () => {
  const rows = gathered([{ data: { rows: [{ symbol: "A" }] }, error: null }, { data: { rows: [{ symbol: "B" }] }, error: null }], [{ data: { rows: [{ symbol: "A" }, { symbol: "A2" }] }, error: null }, unanswered], ["option", "future_option"]);
  expect(rows.map((hit) => [hit.symbol, hit.cls])).toEqual([["A", "option"], ["B", "future_option"], ["A2", "option"]]);
});

test("a full read held in the cache waits for the first read, so its order never gives way to the first's", () => {
  expect(symbolsOf([unanswered], [answer("AAPL")])).toEqual([]);
});

test("a refused first read leaves the full read's rows", () => {
  expect(symbolsOf([{ data: undefined, error: new Error("timeout") }], [answer("AAPL")])).toEqual(["AAPL"]);
});

test("All's cap holds a class across both reads", () => {
  expect(symbolsOf([answer("A", "B")], [answer("C", "D")], 3)).toEqual(["A", "B", "C"]);
});

const future = (symbol: string, item: string | null = `continuous:${symbol}`) => ({ symbol, item, name: "", cls: "future", provider: "tradestation" });

test("under Futures the full read's row for a listed root replaces its synthetic row in place", () => {
  const firsts = [future("MES.c.0")];
  expect(rooted(firsts, firsts, "ES", future("ES", null)).map((one) => one.symbol)).toEqual(["ES", "MES.c.0"]);
  expect(rooted([...firsts, future("ES.c.0")], firsts, "ES", future("ES", null)).map((one) => one.symbol)).toEqual(["ES.c.0", "MES.c.0"]);
});

test("under Futures a root the first read drew stays where it was drawn", () => {
  const firsts = [future("MES.c.0"), future("ES.c.0")];
  expect(rooted(firsts, firsts, "ES", future("ES", null)).map((one) => one.symbol)).toEqual(["MES.c.0", "ES.c.0"]);
});

test("Enter takes the exact row once it shows, else the top instrument row once every read answered; never bare text", () => {
  const hit = (symbol: string, item: string | null = `equity:${symbol}`) => ({ symbol, item, name: "", cls: "equity", provider: "alpaca" });
  const lines = [{ ...hit("QQQ"), added: true }, hit("AAP.ROOT", null), hit("AAPU"), hit("AAPL")];
  const done = [answer("AAPL")];
  const taken = (shown: typeof lines, current: boolean, firsts: Parameters<typeof gathered>[0], fulls: Parameters<typeof gathered>[1]) => {
    const row = enterTakes(shown, "AAPL", current, firsts, fulls);
    return row && row.symbol;
  };
  expect(taken(lines, true, [unanswered], [unanswered])).toBeUndefined();
  expect(taken(lines, false, done, done)).toBeUndefined();
  expect(taken(lines, true, done, [unanswered])).toBe("AAPL");
  const inexact = lines.filter((line) => line.symbol !== "AAPL");
  expect(taken(inexact, true, done, [unanswered])).toBeUndefined();
  expect(taken(inexact, true, done, done)).toBe("AAPU");
  expect(taken([lines[0]!, lines[1]!], true, done, done)).toBeNull();
});

test("no rows reads Searching while a read is out, the empty words only after", () => {
  expect(noRows("ZZZ", "ZZZ", true, null, "all")).toBe("Searching…");
  expect(noRows("ZZZ", "ZZZ", false, null, "all")).toBe("No symbols match your criteria");
  expect(noRows("", "", false, null, "all")).toBe("Type a symbol");
});

test("a root row is taken on an exact match ahead of the equity of its name, and by no other text", () => {
  const rows = [future("ES", null), { symbol: "ES", item: "equity:ES", name: "", cls: "equity", provider: "alpaca" }];
  const done = [answer("ES")];
  expect(enterTakes(rows, "ES", true, done, done)?.item).toBeNull();
  expect(enterTakes(rows, "ES", true, done, done)?.cls).toBe("future");
  expect(enterTakes([rows[1]!, rows[0]!], "ES", true, done, done)?.cls).toBe("equity");
  expect(enterTakes(rows, "E", true, done, done)?.cls).toBe("future");
});

test("a root's pick is its listing's continuous row, none where the listing has none", () => {
  const dated = { symbol: "ESZ26", item: "future:ESZ26", expiry: "2026-12-18", dte: 45 };
  const continuous = { symbol: "@ES", item: "continuous:@ES", expiry: null };
  expect(continuousHit([dated, continuous], "tradestation")?.item).toBe("continuous:@ES");
  expect(continuousHit([dated], "tradestation")).toBeNull();
  expect(continuousHit([{ ...continuous, item: null }, dated], "tradestation")).toBeNull();
});

test("a root no linked provider lists contracts for still charts its continuous contract; any other refusal is said", () => {
  const nq = { symbol: "NQ", item: null, name: "E-mini Nasdaq-100", cls: "future", provider: "listings" };
  const notServed = new Refused("get/search", 501, { error: "not_served", reason: "schwab: reads no future search" });
  expect(rootPick(nq, { error: notServed })).toEqual({ go: { symbol: "@NQ", item: "continuous:@NQ", name: "continuous · front contract", cls: "future", provider: "listings" } });
  // A locked vault says nothing of the root either: Yahoo charts its continuous row, and the chevron has a row to show.
  const locked = new Refused("get/search", 409, { error: "vault_locked", provider: "schwab", reason: "schwab: vault locked: unlock in Taji's window" });
  expect(rootPick(nq, { error: locked })).toEqual({ go: { symbol: "@NQ", item: "continuous:@NQ", name: "continuous · front contract", cls: "future", provider: "listings" } });
  const vendor = new Refused("get/search", 502, { error: "vendor", reason: "tradestation timed out" });
  expect(rootPick(nq, { error: vendor })).toEqual({ refusal: "vendor: tradestation timed out" });
  expect(rootPick(nq, {})).toBeNull();
});

test("search reads are re-asked as the vault opens, not at a first read or a lock", () => {
  expect(justUnlocked("locked", "unlocked")).toBe(true);
  expect(justUnlocked(undefined, "unlocked")).toBe(false);
  expect(justUnlocked("unlocked", "unlocked")).toBe(false);
  expect(justUnlocked("unlocked", "locked")).toBe(false);
});

test("a root's contracts fold under its row, and stand alone where no row of the root shows", () => {
  const hit = (symbol: string, cls = "future") => ({ symbol, item: `${cls}:${symbol}`, name: "", cls, provider: "schwab" });
  const nq = hit("NQ");
  const others = [hit("NQLT", "equity"), hit("ES")];
  const contracts = [hit("NQZ26"), hit("@NQ"), hit("NQH27")];
  expect(folded([nq, ...contracts, ...others]).map((one) => one.symbol)).toEqual(["NQ", "NQLT", "ES"]);
  expect(folded(contracts).map((one) => one.symbol)).toEqual(["NQZ26", "@NQ", "NQH27"]);
  expect(folded([hit("ESZ26"), nq]).map((one) => one.symbol)).toEqual(["ESZ26", "NQ"]);
  expect(folded([hit("NQZ26", "equity"), nq]).map((one) => one.symbol)).toEqual(["NQZ26", "NQ"]);
});
