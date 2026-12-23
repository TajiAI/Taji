import { afterEach, expect, test } from "bun:test";
import { renderToStaticMarkup } from "react-dom/server";
import { registerDom } from "@taji/kit/test/dom";
import { setProviders } from "@taji/kit/link/forms";
import { statAsk, Strip, type StatReady, type StatRow, type StatSource } from "./strip";

if (!("document" in globalThis)) registerDom();
afterEach(() => {
  document.body.innerHTML = "";
});
setProviders([
  { id: "ibkr", name: "Interactive Brokers" },
  { id: "robinhood-agentic", name: "Robinhood" },
  { id: "schwab", name: "Schwab" },
  { id: "massive", name: "Massive" },
  { id: "alpaca", name: "Alpaca" },
]);

const AT = Date.UTC(2026, 8, 30, 14, 42);
const row = (stat: string, price: string, computed = false, provider = "ibkr"): StatRow => ({ stat, price, ts_event: AT * 1e6, computed: computed ? ["price"] : [], provider });
const ROWS = [
  row("iv", "0.15"),
  row("iv_high_52w", "0.30"),
  row("iv_low_52w", "0.10"),
  row("iv_rank", "25", true),
  row("hv", "0.12"),
  row("call_volume", "3000000"),
  row("put_volume", "4000000"),
  row("put_call_volume", "1.33", true),
  row("call_oi", "8000000"),
  row("put_call_oi", "1.5", true),
];
const source = (provider: string, fills: string[]): StatSource => ({ provider, fills });
const SOURCES = [
  source("ibkr", ["iv", "hv", "iv_high_52w", "iv_low_52w", "iv_rank", "call_volume", "put_volume", "call_oi", "put_oi"]),
  source("robinhood-agentic", ["iv", "hv", "iv_percentile"]),
  source("schwab", ["iv", "iv_percentile", "call_oi", "put_oi"]),
];
const READY: StatReady = { state: "ready", missing: [], sentence: "Ready: option statistics from Interactive Brokers" };
const short = (state: "link" | "none", providers: string[], sentence: string): StatReady => ({ state, missing: [{ product: "statistics", providers, span: "now" }], sentence });

function strip(rows: StatRow[] | null, sources = SOURCES, ready: StatReady | null = READY) {
  document.body.innerHTML = renderToStaticMarkup(<Strip read={rows && { rows }} ready={ready} sources={sources} zone="America/New_York" now={AT + 3_600_000} onLink={() => {}} />);
  const cell = (stat: string) => document.querySelector<HTMLElement>(`[data-eid="options.stat"][data-stat="${stat}"]`)!;
  // A count's unit sits after a narrow no-break space.
  const plain = (text: string) => text.replaceAll(" ", " ");
  return { cell, value: (stat: string) => plain(cell(stat).querySelector(".oxs-v")!.textContent!), tip: (stat: string) => plain(cell(stat).dataset.tip!) };
}

test("the strip's ask names the day it reads from, which the kernel refuses to read without", () => {
  expect(statAsk("index:$SPX", AT)).toBe("symbols=index%3A%24SPX&from=2026-09-23");
});

test("the strip shows the provider's figures in Barchart's order, the source once at its end", () => {
  const { value } = strip(ROWS);
  expect([...document.querySelectorAll(".oxs-l")].map((one) => one.textContent)).toEqual(["IV", "IV Rank", "IV Pctl", "HV", "P/C Vol", "P/C OI", "Opt Vol", "OI"]);
  expect(["iv", "iv_rank", "hv", "put_call_volume", "put_call_oi", "call_volume put_volume"].map(value)).toEqual(["15.0%", "25", "12.0%", "1.33", "1.50", "7.00 M"]);
  expect(document.querySelector('[data-eid="options.stats.via"]')!.textContent).toBe("Interactive Brokers and Taji · 10:42 AM");
});

test("a day's figure, stamped at its UTC midnight, is dated that day and no hour, in New York still the evening before", () => {
  strip([{ ...row("iv", "0.15"), ts_event: Date.UTC(2026, 8, 29) * 1e6 }]);
  expect(document.querySelector('[data-eid="options.stats.via"]')!.textContent).toBe("Interactive Brokers · Tue, Sep 29");
  strip([{ ...row("iv", "0.15"), ts_event: Date.UTC(2026, 8, 30) * 1e6 }]);
  expect(document.querySelector('[data-eid="options.stats.via"]')!.textContent).toBe("Interactive Brokers · Wed, Sep 30");
});

test("a derived figure's tip says what the kernel derived it from, a stated one who stated it", () => {
  const { tip } = strip(ROWS);
  expect(tip("iv_rank")).toBe("Today's IV in its 52-week range, 0 to 100\n52-week low 10.0% · high 30.0%\nWorked out by Taji from Interactive Brokers' stated 52-week range");
  expect(tip("iv")).toEndWith("\nStated by Interactive Brokers");
  expect(tip("call_volume put_volume")).toContain("Calls 3.00 M · Puts 4.00 M");
});

test("a figure not served is a dash, never 0, its tip naming who serves it; a total missing a side is a dash too", () => {
  const { cell, value, tip } = strip(ROWS);
  expect(value("iv_percentile")).toBe("—");
  expect(cell("iv_percentile").dataset.none).toBe("true");
  expect(tip("iv_percentile")).toEndWith("\nRobinhood and Schwab serve IV percentile");
  // `put_oi` is missing: no partial OI.
  expect(value("call_oi put_oi")).toBe("—");
  expect(tip("call_oi put_oi")).toEndWith("\nSchwab serves open interest");
});

test("a short catalog row draws the kernel's sentence and its Link", () => {
  strip(null, SOURCES, short("link", ["robinhood-agentic", "schwab"], "Needs option statistics on equities: link Robinhood or Schwab"));
  expect(document.querySelector('[data-eid="options.stats.need"]')!.textContent).toBe("Needs option statistics on equities: link Robinhood or SchwabLink");
  expect(document.querySelector('[data-eid="options.stats"]')).toBeNull();
  expect(document.querySelector('[data-eid="options.stats.link"]')!.textContent).toBe("Link");
});

test("a need no provider would serve is the sentence alone, with no Link", () => {
  strip(null, SOURCES, short("none", [], "Needs option statistics on equities: no provider serves it"));
  expect(document.querySelector('[data-eid="options.stats.need"]')!.textContent).toBe("Needs option statistics on equities: no provider serves it");
  expect(document.querySelector('[data-eid="options.stats.link"]')).toBeNull();
});

test("a ready row's read still pending, or its readiness not yet read, draws nothing", () => {
  strip(null);
  expect(document.body.innerHTML).toBe("");
  strip(null, SOURCES, null);
  expect(document.body.innerHTML).toBe("");
});

test("a derived figure missing names the providers whose own figures the kernel derives it from", () => {
  const sources = [source("massive", ["call_oi", "put_oi"]), source("ibkr", ["iv", "hv", "call_oi", "put_oi", "call_volume", "put_volume"])];
  const { value, tip } = strip([row("call_oi", "8000000", false, "massive"), row("put_oi", "12000000", false, "massive"), row("put_call_oi", "1.5", true, "massive")], sources);
  expect(value("iv_rank")).toBe("—");
  expect(tip("iv_rank")).toEndWith("\nInteractive Brokers serves IV rank");
  expect(tip("put_call_volume")).toEndWith("\nInteractive Brokers serves put/call volume");
  expect(value("put_call_oi")).toBe("1.50");
});

test("a read combining providers names each figure's own, and the strip ends naming them all", () => {
  const rows = [
    row("iv", "0.15"),
    row("iv_rank", "25", true),
    row("call_volume", "3000000", false, "alpaca"),
    row("put_volume", "4000000", false, "alpaca"),
    row("put_call_volume", "1.33", true, "alpaca"),
  ];
  const { tip } = strip(rows, [...SOURCES, source("alpaca", ["call_volume", "put_volume"])]);
  expect(tip("iv")).toEndWith("\nStated by Interactive Brokers");
  expect(tip("iv_rank")).toEndWith("\nWorked out by Taji from Interactive Brokers' daily IV over 252 sessions");
  expect(tip("put_call_volume")).toEndWith("\nWorked out by Taji from Alpaca's call and put volume");
  expect(tip("call_volume put_volume")).toEndWith("\nStated by Alpaca");
  expect(document.querySelector('[data-eid="options.stats.via"]')!.textContent).toBe("Alpaca, Interactive Brokers, and Taji · 10:42 AM");
});
