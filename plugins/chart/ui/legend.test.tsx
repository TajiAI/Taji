import { afterEach, expect, setSystemTime, test } from "bun:test";
import { readFileSync } from "node:fs";
import type { ComponentProps } from "react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { asOfIn } from "@taji/kit/state/time";
import { EQUITY, type Spec } from "@taji/kit/chart/instrument";
import { valueColour, type Indicator } from "./marks";
import Legend, { change, FaultCard, faultParts, flagAct, foldPost, indicatorTableProps, placed, valueCell } from "./Legend";
import { infoFields } from "./SymbolInfo";
import { shownSegments } from "./Limits";
import type { Listing } from "./listing";
import { signal } from "./frames";
import { Sun } from "lucide-react";
import { Moon, Sunrise } from "@taji/kit/ui/glyphs";
import { dayLine, marketAt, nowPath, type CalendarNode } from "./sessions";
import { remaining, StatusCard, statusOf } from "./Status";
import Limits from "./Limits";
import { setProviders } from "@taji/kit/link/forms";
import { textOf } from "@taji/kit/test/text";
setProviders([
  { id: "alpaca", name: "Alpaca" },
  { id: "massive", name: "Massive" },
  { id: "ibkr", name: "Interactive Brokers" },
  { id: "tradestation", name: "TradeStation" },
  { id: "yahoo", name: "Yahoo Finance" },
]);

const TICK = 1_790_710_200; // Tue, Sep 29 2026, 3:30 PM ET
const SEP_29: CalendarNode = {
  calendar: "us-equities",
  sessions: [
    { date: "2026-09-29", open_utc: 1_790_688_600, close_utc: 1_790_712_000, ext_open_utc: 1_790_668_800, ext_close_utc: 1_790_726_400, early: false },
    { date: "2026-09-30", open_utc: 1_790_775_000, close_utc: 1_790_798_400, ext_open_utc: 1_790_755_200, ext_close_utc: 1_790_812_800, early: false },
  ],
};

afterEach(() => {
  setSystemTime();
});

/** The legend at `now` (Unix seconds) over `source` at `liveness`, with `accounts` linked. */
function legend(
  source: string,
  liveness: string,
  o: { delay?: number; quoteDelay?: { provider: string | null; delay_s: number | null }; now?: number; accounts?: object[]; settings?: object; quoted?: { change: string | null; change_pct: string | null }; indicators?: Indicator[]; layers?: ComponentProps<typeof Legend>["layers"]; tree?: Record<string, unknown>; watchlist?: object; symbol?: string; spec?: Spec; listing?: Listing; timeframe?: string; bar?: { t: number; closed?: false } } = {},
) {
  const now = o.now ?? TICK;
  setSystemTime(new Date(now * 1000));
  const client = new QueryClient();
  client.setQueryData(["read", "ui"], { display_tz: "America/New_York", stage: "paper" });
  client.setQueryData(["read", nowPath(now, "equity")], SEP_29);
  client.setQueryData(["read", "link"], { accounts: o.accounts ?? [] });
  if (o.settings) client.setQueryData(["read", "desk/d/chart/1/view"], { settings: o.settings });
  for (const [path, node] of Object.entries(o.tree ?? {})) client.setQueryData(["read", path], node);
  if (o.watchlist) client.setQueryData(["read", "desk/d/watchlist"], o.watchlist);
  client.setQueryData(["read", "data/freshness"], {
    rows: [{ class: "equity", product: "bars", granularity: "1m", freshest: { source: "alpaca", lag_s: 900 }, sources: [{ source: "alpaca", lag_s: 900, how: "stream", every_s: null, symbols_at_once: "any", hours: null, why: "Basic plan; a paid plan is as it happens" }] }],
  });
  const markup = renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <Legend
        chart="desk/d/chart/1"
        item="equity:AAPL"
        symbol={o.symbol ?? "AAPL"}
        timeframe={o.timeframe ?? "5m"}
        listing={o.listing ?? { description: null, exchange: null }}
        liveness={liveness}
        delay={o.delay ?? null}
        source={source}
        lastTick={source === "synthetic" ? null : TICK}
        error={null}
        code={null}
        segments={[]}
        gaps={[]}
        draws={[]}
        providers={[]}
        pin={null}
        rows={[{ ...(o.bar ?? { t: TICK - 300 }), o: 254.1, h: 254.6, l: 253.9, c: 254.38, v: 1000 }]}
        ha={null}
        style="candles"
        boxSize={null}
        boxMethod="ATR(14)"
        onBox={() => {}}
        hover={() => null}
        cursor={signal()}
        indicators={o.indicators ?? []}
        colours={["#2962ff"]}
        digits={2}
        spec={o.spec ?? { ...EQUITY, trades_as: { Equity: { symbol: "AAPL" } } }}
        strips={(o.indicators ?? []).map(() => -1)}
        bands={[]}
        compares={[]}
        legs={[]}
        zeroAt={0}
        onUncompare={() => {}}
        hidden={new Set()}
        onHide={() => {}}
        moves={() => []}
        quoted={o.quoted ?? null}
        quoteDelay={o.quoteDelay ?? null}
        onTitle={() => {}}
        layers={o.layers}
      />
    </QueryClientProvider>,
  );
  const pill = markup.match(/data-eid="pane\.legend\.status".*?<span class="words"/s)?.[0] ?? "";
  const title = (pill.match(/data-tip="([^"]*)"/)?.[1] ?? "").replace(/&#x27;/g, "'");
  const shown = markup.match(/<span class="words" data-shown="true">([^<]*)</)?.[1] ?? null;
  const named = pill.match(/aria-label="([^"]*)"/)?.[1] ?? "";
  return { markup, chips: [...pill.matchAll(/data-chip="(\w+)"/g)].map((m) => m[1]), title, shown, named };
}

const H = 3600;

test("the pill's first chip is the market's session: pre-market, open, post-market, overnight, closed", () => {
  expect(legend("alpaca", "live", { now: TICK - 8 * H }).chips).toEqual(["pre"]);
  expect(legend("alpaca", "live").chips).toEqual(["open"]);
  expect(legend("alpaca", "live", { now: TICK + 2 * H }).chips).toEqual(["post"]);
  expect(legend("alpaca", "live", { now: TICK + 6 * H }).chips).toEqual(["overnight"]);
  expect(legend("alpaca", "live", { now: TICK + 30 * H }).chips).toEqual(["closed"]);
  expect(legend("alpaca", "live").title).toBe("Market open · Alpaca");
  // Alpaca's quotes name no overnight venue: the title claims none.
  expect(legend("alpaca", "live", { now: TICK + 6 * H }).title).toBe("Overnight · Alpaca");
});

test("the session's icon at each New York edge: moon overnight, sunrise from 04:00, sun from 09:30, moon from 16:00 and 20:00", () => {
  const next = (one: CalendarNode["sessions"][number]) => ({ ...one, date: "2026-10-01", open_utc: one.open_utc + 86_400, close_utc: one.close_utc + 86_400, ext_open_utc: one.ext_open_utc! + 86_400, ext_close_utc: one.ext_close_utc! + 86_400 });
  const week: CalendarNode = { ...SEP_29, sessions: [...SEP_29.sessions, next(SEP_29.sessions[1]!)] };
  const glyph = { moon: renderToStaticMarkup(<Moon size={18} />), sunrise: renderToStaticMarkup(<Sunrise size={18} />), sun: renderToStaticMarkup(<Sun size={14} strokeWidth={1.75} />) };
  // Wed Sep 30 2026, EDT: 00:00 ET is 04:00Z.
  const et = (hh: number, mm: number) => 1_790_740_800 + hh * 3600 + mm * 60;
  for (const [hh, mm, market, icon] of [
    [3, 59, "overnight", "moon"],
    [4, 0, "pre", "sunrise"],
    [9, 29, "pre", "sunrise"],
    [9, 30, "open", "sun"],
    [16, 0, "post", "moon"],
    [20, 0, "overnight", "moon"],
  ] as const) {
    const now = et(hh, mm);
    const html = renderToStaticMarkup(<StatusCard sections={statusOf({ market: marketAt(now, "equity", week), day: null, venue: null, now, liveness: null, simulated: false, late: null, why: null, feed: null, symbol: "SPY", tick: null })} />);
    expect([hh, mm, html.match(/class="st-chip" data-chip="(\w+)"/)?.[1]]).toEqual([hh, mm, market]);
    expect(html).toContain(glyph[icon]);
  }
});

test("a feed that is not real-time adds its chip: D delayed, ! stale or down; simulated bars a chip of their own", () => {
  expect(legend("alpaca", "delayed", { delay: 900 }).chips).toEqual(["open", "delay"]);
  expect(legend("alpaca", "stale").chips).toEqual(["open", "problem"]);
  expect(legend("alpaca", "disconnected").chips).toEqual(["open", "down"]);
  expect(legend("alpaca", "historical").chips).toEqual(["open"]);
  const sim = legend("synthetic", "live");
  expect(sim.chips).toEqual(["sim"]);
  expect(sim.title).toBe("Simulated by Taji");
});

test("a delayed quote over bars off history adds the D, its card the kernel's provider and delay; a live one none", () => {
  const late = legend("yahoo", "historical", { quoteDelay: { provider: "yahoo", delay_s: 600 } });
  expect(late.chips).toEqual(["open", "delay"]);
  expect(late.named).toBe("Not live · as of 3:30 PM · Market open · Quote is delayed · Historical");
  const card = textOf(renderToStaticMarkup(<StatusCard sections={statusOf({ market: null, day: null, venue: null, now: TICK, liveness: "historical", simulated: false, late: null, why: null, feed: null, symbol: "ESZ26", tick: null, quoteDelay: { provider: "yahoo", delay_s: 600 } })} />));
  expect(card).toContain("Yahoo Finance runs 10 min late.");
  expect(card).not.toContain("Delayed data");
  expect(legend("yahoo", "historical").chips).toEqual(["open"]);
});

test("in session a feed that streams nothing says so in words beside the sun, as of its last update; closed, nothing more", () => {
  expect(legend("yahoo", "historical").shown).toBe("Not live · as of 3:30 PM");
  // The pill's name starts with the words it shows (WCAG 2.5.3, axe's label-content-name-mismatch).
  expect(legend("yahoo", "historical").named).toBe("Not live · as of 3:30 PM · Market open · Historical");
  expect(legend("alpaca", "live").named).toBe("Market open · Alpaca");
  expect(legend("yahoo", "historical", { now: TICK + 30 * H }).shown).toBeNull();
  expect(legend("alpaca", "live").shown).toBeNull();
});

test("`as of` is what the last bar covers, not when it was read: an ended bar's end, a forming one's last tick", () => {
  const shown = (bar: { t: number; closed?: false }, timeframe = "5m") => legend("yahoo", "historical", { bar, timeframe }).shown;
  // Every read here is at 3:30 PM, on Tuesday.
  expect(shown({ t: TICK - 1800 })).toBe("Not live · as of 3:05 PM");
  expect(shown({ t: TICK - 1800, closed: false })).toBe("Not live · as of 3:05 PM");
  expect(shown({ t: TICK - 120, closed: false })).toBe("Not live · as of 3:30 PM");
  expect(shown({ t: TICK - 3 * H }, "2h")).toBe("Not live · as of 2:30 PM");
  expect(shown({ t: TICK - 24 * H })).toBe("Not live · as of Mon, Sep 28 · 3:35 PM");
  expect(shown({ t: TICK - 15.5 * H, closed: false }, "D")).toBe("Not live · as of 3:30 PM");
  expect(shown({ t: TICK - 39.5 * H }, "D")).toBe("Not live · as of Mon, Sep 28");
});

test("a delayed feed says its delay in words beside the D, drawn at any hour", () => {
  expect(legend("alpaca", "delayed", { delay: 900 }).shown).toBe("Delayed 15m");
  expect(legend("alpaca", "delayed", { delay: 900, now: TICK + 30 * H }).shown).toBe("Delayed 15m");
  expect(legend("alpaca", "delayed", { delay: 900 }).named).toBe("Delayed 15m · Market open · Data is delayed");
});

test("the card says the session's next event and the feed's lag and last tick; no `as of` line under the legend", () => {
  const sections = statusOf({
    market: { market: "open", event: "post", at: TICK + 1800 },
    day: null,
    venue: null,
    now: TICK,
    liveness: "delayed",
    simulated: false,
    late: "15 minutes",
    why: "Basic plan; a paid plan is as it happens",
    feed: "Alpaca",
    symbol: "AAPL",
    tick: "Tue, Sep 29 · 3:30 PM",
  });
  const card = textOf(renderToStaticMarkup(<StatusCard sections={sections} />)).replace(/&#x27;/g, "'");
  expect(card).toBe(
    "Market openRegular trading hours. Post-market in 30 minutes." +
      "Data is delayedAAPL data is delayed by 15 minutes because of Alpaca's Basic plan; a paid plan is as it happens. To get real-time data for AAPL, link a real-time source in Connections. Last update at Tue, Sep 29 · 3:30 PM ",
  );
  expect(legend("alpaca", "delayed", { delay: 900 }).markup).not.toContain("as of");
});

const card = (sections: ReturnType<typeof statusOf>) => textOf(renderToStaticMarkup(<StatusCard sections={sections} />));
const marketCard = (market: Parameters<typeof statusOf>[0]["market"], venue: string | null = null) =>
  card(statusOf({ market, day: null, venue, now: TICK, liveness: null, simulated: false, late: null, why: null, feed: null, symbol: "SPY", tick: null }));

test("overnight, the card: the venue only where the quotes name it, then when pre-market starts", () => {
  const night = { market: "overnight", event: "pre", at: TICK + 3 * H + 53 * 60 } as const;
  expect(marketCard(night)).toBe("OvernightExtended hours overnight. Pre-market in 3 hours and 53 minutes.");
  expect(marketCard(night, "BOATS")).toBe(
    "Overnight via BOATSExtended hours overnight. Quotes in this session come from BOATS. Pre-market in 3 hours and 53 minutes.",
  );
});

test("pre-market's card says when the session opens fully", () => {
  expect(marketCard({ market: "pre", event: "open", at: TICK + 5 * H + 30 * 60 })).toBe(
    "Pre-marketExtended hours before the open. Regular hours in 5 hours and 30 minutes.",
  );
});

test("a source with no rate limit still shows its chip, so a pinned chart can be unpinned", () => {
  const html = renderToStaticMarkup(
    <QueryClientProvider client={new QueryClient()}>
      <Limits chart="desk/d/chart/1" source="yahoo" liveness="delayed" segments={[]} gaps={[]} draws={[]} providers={[{ provider: "yahoo", serves: true, tier: "delayed", basis: "split" }]} pin="yahoo" zone="America/New_York" />
    </QueryClientProvider>,
  );
  expect(html).toContain('data-eid="pane.legend.limits.chip"');
  expect(html).toContain('aria-label="Yahoo Finance, source, pinned"');
});

test("where the rate-limit card renders nothing the status card names who supplied the history and the spans no source has; else neither", () => {
  const at = (t: number) => `t${t}`;
  const spans = { segments: [{ provider: "tradestation", from_utc: 1, to_utc: 5 }, { provider: "alpaca", from_utc: 5, to_utc: 9 }], gaps: [[6, 7]] as [number, number][], at };
  // No source, no rate-limit card: Legend hands the status card the spans.
  const text = card(statusOf({ market: null, day: null, venue: null, now: TICK, liveness: "historical", simulated: false, late: null, why: null, feed: "Alpaca", symbol: "AAPL", tick: null, spans }));
  expect(text).toBe("HistoricalBars from Alpaca; no live feed. History: TradeStation until t5, then Alpaca. No source has bars from t6 to t7. ");
  // The rate-limit card renders: no spans, the feed line and the last update alone.
  const carded = card(statusOf({ market: null, day: null, venue: null, now: TICK, liveness: "live", simulated: false, late: null, why: null, feed: "Alpaca", symbol: "AAPL", tick: "3:30 PM" }));
  expect(carded).toBe("AlpacaReal-time data for AAPL is provided by Alpaca. Last update at 3:30 PM ");
  const one = statusOf({ market: null, day: null, venue: null, now: TICK, liveness: "historical", simulated: false, late: null, why: null, feed: "Alpaca", symbol: "AAPL", tick: null, spans: { ...spans, segments: spans.segments.slice(1), gaps: [] } });
  expect(card(one)).toBe("HistoricalBars from Alpaca; no live feed. ");
});

test("past three gaps the card counts the rest, in the singular for one", () => {
  const spans = { segments: [], gaps: [[1, 2], [3, 4], [5, 6], [7, 8]] as [number, number][], at: (t: number) => `t${t}` };
  const text = card(statusOf({ market: null, day: null, venue: null, now: TICK, liveness: "historical", simulated: false, late: null, why: null, feed: "Alpaca", symbol: "AAPL", tick: null, spans }));
  expect(text).toEndWith("No source has bars from t5 to t6. 1 more gap. ");
});

test("the market's section ends in the day's timeline: the weekday, now's span's edges, the zone", () => {
  const day = dayLine(TICK, "equity", SEP_29);
  const text = card(statusOf({ market: { market: "open", event: "post", at: TICK + 1800 }, day, venue: null, now: TICK, liveness: null, simulated: false, late: null, why: null, feed: null, symbol: "SPY", tick: null }));
  expect(text).toEndWith("Post-market in 30 minutes.Tue09:3016:00Exchange timezone: New York (UTC-4)");
});

test("the card's time left reads in the units", () => {
  expect(remaining(4 * H + 17 * 60)).toBe("4 hours and 17 minutes");
  expect(remaining(51 * H)).toBe("2 days and 3 hours");
  expect(remaining(9 * 60 - 30)).toBe("9 minutes");
  expect(remaining(H)).toBe("1 hour");
});

/** The rules of `chart.css` inside `@container pane (max-width:<px>px){…}`, by brace depth. */
function under(px: number) {
  const css = readFileSync(new URL("./chart.css", import.meta.url), "utf8");
  const at = css.indexOf(`@container pane (max-width:${px}px){`);
  if (at < 0) return "";
  let depth = 0;
  for (let i = css.indexOf("{", at); i < css.length; i++) {
    depth += css[i] === "{" ? 1 : css[i] === "}" ? -1 : 0;
    if (depth === 0) return css.slice(at, i);
  }
  return "";
}

test("under 520px the name is cut short so the status and swatches keep its line; the source chip takes a line of its own", () => {
  // Flex lines break on each part's whole width: a name that starts at none and grows to its words never pushes the swatches off.
  expect(under(520)).toMatch(/\.lg-id>\.lg-t\{[^}]*flex:1 1 0;min-width:0;max-width:max-content/);
  expect(under(520)).toMatch(/\.lg-id \.lg-name\{[^}]*min-width:0;overflow:hidden;text-overflow:ellipsis/);
  expect(under(520)).toMatch(/\.legend \.lg-limits\{[^}]*flex-basis:100%/);
  const { markup } = legend("alpaca", "live", { listing: { description: "Apple Inc.", exchange: "NASDAQ" } });
  expect(markup).toMatch(/data-eid="pane\.legend\.symbol"[^>]*>.*<span class="lg-name">Apple Inc\.<\/span><\/button>/s);
});

test("the bar change is toned by the bar's direction, as the whole OHLC row", () => {
  const price = (v: number) => v.toFixed(2);
  const bar = (o: number, c: number) => ({ t: 1, o, h: Math.max(o, c), l: Math.min(o, c), c, v: 1 });
  // A bar that rose from its open to 99 is green, though its change on the bar before (close 100) is negative.
  expect(change(bar(98, 99), bar(100, 100), price)).toEqual({ down: false, text: "−1.00 (−1.00%)" });
  expect(change(bar(780, 779), bar(777, 778), price)).toEqual({ down: true, text: "+1.00 (+0.13%)" });
  // A Heikin-Ashi bar tones by the bar drawn.
  expect(change(bar(98, 99), bar(100, 100), price, bar(779, 778))!.down).toBe(true);
});

test("Last day change values: off by default; on, the kernel's day after the bar's, toned by its own sign", () => {
  const day = (markup: string) => markup.match(/data-eid="pane\.legend\.day" class="(\w+)">([^<]*)</)?.slice(1);
  const fell = { change: "-1.00", change_pct: "-1.0000" };
  expect(day(legend("alpaca", "live", { quoted: fell }).markup)).toBeUndefined();
  // The last bar rose from its open (100.00 → 100.50) while the day fell: the day's change is red, the kernel's figures.
  expect(day(legend("alpaca", "live", { quoted: fell, settings: { day_change: true } }).markup)).toEqual(["down", "−1.00 (−1.00%)"]);
  expect(day(legend("alpaca", "live", { quoted: { change: "5.00", change_pct: "5.0000" }, settings: { day_change: true } }).markup)).toEqual(["up", "+5.00 (+5.00%)"]);
  // No day streamed, or one whose base the kernel cannot state: none, never a close off the bars.
  expect(day(legend("alpaca", "live", { settings: { day_change: true } }).markup)).toBeUndefined();
  expect(day(legend("alpaca", "live", { quoted: { change: null, change_pct: null }, settings: { day_change: true } }).markup)).toBeUndefined();
});

test("the title's symbol and interval words are buttons: Change symbol, Change interval", () => {
  const { markup } = legend("alpaca", "live");
  expect(markup).toMatch(/<button type="button" class="sym" data-eid="pane\.legend\.symbol" aria-label="AAPL Change symbol" data-tip="Change symbol"/);
  expect(markup).toMatch(/<button type="button" class="meta" data-eid="pane\.legend\.interval" aria-label="Change interval, 5m" data-tip="Change interval"[^>]*>5m</);
});

test("the symbol button titled by the listing's name publishes the ticker it shows", () => {
  const { markup } = legend("alpaca", "live", { listing: { description: "Apple Inc.", exchange: "NASDAQ" } });
  expect(markup).toMatch(/<button type="button" class="sym" data-eid="pane\.legend\.symbol" aria-label="Apple Inc\. Change symbol"[^>]* data-symbol="AAPL"/);
});

const NQ: Spec = { ...EQUITY, class: "future", tick: 0.25, multiplier: 20 };
const NQZ26 = { Future: { root: "NQ", year: 2026, month: 12 } };
/** The symbol button's words and tip, tags stripped. */
function head(spec: Spec) {
  const { markup } = legend("alpaca", "live", { symbol: "@NQ", spec });
  const sym = markup.match(/<button[^>]*data-eid="pane\.legend\.symbol"[^>]*>(.*?)<\/button>/s)!;
  return { words: textOf(sym[1], "i"), tip: sym[0].match(/data-tip="([^"]*)"/)![1].replace(/&#x27;/g, "'"), dim: sym[1].match(/<span class="lg-dim">([^<]*)</)?.[1] };
}

test("a continuous chart's header: @NQ · NQZ26 stated, NQZ26 (@NQ) when the pane charts the contract, @NQ alone while it is read", () => {
  expect(head({ ...NQ, trades_as: NQZ26 })).toMatchObject({ words: "@NQ · NQZ26", tip: "Change symbol" });
  expect(head({ ...NQ, trades_as: NQZ26, charted: NQZ26 })).toMatchObject({ words: "NQZ26 (@NQ)", tip: "Change symbol" });
  expect(head(NQ)).toMatchObject({ words: "@NQ", tip: "Change symbol", dim: undefined });
});

test("a refused contract reads @NQ · no contract, the last part dimmed, the refusal's reason on hover", () => {
  expect(head({ ...NQ, trades_as: null, trades_as_why: "yahoo states no contract NQ=F trades as" })).toEqual({ words: "@NQ · no contract", tip: "yahoo states no contract NQ=F trades as", dim: " · no contract" });
});

test("Symbol info shows the CUSIP, FIGI and home page the details read serves, a fund's as Home page; ISIN and CFI code have no source", () => {
  const body = { name: "SPDR S&P 500 ETF TRUST", kind: "etf", exchange: "AMEX", currency: "USD", sector: null, industry: null, cusip: "000000AA0", figi: "BBG000000001", homepage: "https://www.ssga.com/" } as never;
  const shown = Object.fromEntries(infoFields("SPY", EQUITY, "AMEX", body).flat());
  expect([shown["CUSIP"], shown["FIGI"], shown["Home page"], shown["ISIN"], shown["CFI code"]]).toEqual(["000000AA0", "BBG000000001", "ssga.com", null, null]);
  const none = Object.fromEntries(infoFields("AAPL", EQUITY, null, { kind: "stock" } as never).flat());
  expect([none["CUSIP"], none["FIGI"], none["Website"]]).toEqual([null, null, null]);
});


/** The legend over `indicators` on the price, the pane's bindings `tree`; the palette's reads answer empty without a DOM. */
function indicated(indicators: Indicator[], tree?: Record<string, unknown>, layers?: ComponentProps<typeof Legend>["layers"], settings?: object) {
  const was = { document: globalThis.document, getComputedStyle: globalThis.getComputedStyle };
  Object.assign(globalThis, { document: { documentElement: {} }, getComputedStyle: () => ({ getPropertyValue: () => "" }) });
  try {
    return legend("alpaca", "live", { indicators, tree, layers, settings }).markup;
  } finally {
    Object.assign(globalThis, was);
  }
}
/** One output of `definition`, named its upper-cased name, as the bindings' rows name it before they are read. */
const output = (id: string, definition: string, more: Partial<Indicator["meta"] & object> = {}): Indicator => {
  const name = definition.split("@")[0]!.toUpperCase();
  return { id, name, meta: { name, definition, legend: [{ text: "14", key: "period" }], levels: [], fills: [], show: { values: true, inputs: true, scale_labels: true, lines: true, boxes: true, labels: true, tables: true, interval: true }, ...more }, v: [50] };
};

test("an indicator computing from an origin reads `from <date>` after its inputs, in the display timezone", () => {
  const markup = indicated([output("a", "rsi@1", { origin: TICK - 300 })]);
  expect(markup).toContain('<span data-eid="pane.legend.origin">from Tue, Sep 29 · 3:25 PM</span>');
  expect(indicated([output("a", "rsi@1")])).not.toContain("pane.legend.origin");
});

test("a script's legend names the providers its reads were served by, off the kernel's `provider` metadata", () => {
  expect(indicated([output("a", "iv_rank", { provider: ["ibkr"] })])).toContain('<span class="lg-key" data-eid="pane.legend.provider">via Interactive Brokers</span>');
  expect(indicated([output("a", "put_call", { provider: ["alpaca", "ibkr"] })])).toContain("via Alpaca and Interactive Brokers</span>");
  expect(indicated([output("a", "rsi@1")])).not.toContain("pane.legend.provider");
});

/** The markup of the row `name` (its `data-name`) in `markup`. */
const rowOf = (markup: string, name: string) => markup.match(new RegExp(`<div class="r[^"]*" data-name="${name}".*?(?=<div class="r|$)`, "s"))?.[0] ?? "";
const SHOWN = { values: true, inputs: true, scale_labels: true, lines: true, boxes: true, labels: true, tables: true, interval: true };

test("a custom row has its gear and ✕ and edits as a built-in row does: no agent tip on its title", () => {
  const markup = indicated([output("a", "rsi@1"), output("b", "rsi_ts@1")]);
  expect(markup).toContain('aria-label="Settings for RSI"');
  expect(markup).toContain('aria-label="Settings for RSI_TS"');
  expect(markup).toContain('aria-label="Remove RSI_TS"');
  expect(markup).not.toContain("Edit through your agent");
  expect(rowOf(markup, "RSI_TS")).toContain('<span class="lg-t"><span class="nm">');
});

test("the row's name, `data-name` and acts are the manifest's `meta.name`, never the definition", () => {
  const custom = { ...output("b", "rsi_ts@1"), name: "rsi", meta: { ...output("b", "rsi_ts@1").meta!, name: "RSI TS" } };
  const row = rowOf(indicated([custom]), "RSI TS");
  expect(row).toContain('<span class="nm">RSI TS</span>');
  expect(row).toContain('aria-label="Remove RSI TS"');
  expect(row).not.toContain("rsi_ts@1");
});

test("show: values off drops the value cells, inputs off the input words; both on show them", () => {
  const shown = rowOf(indicated([output("a", "rsi@1")]), "RSI");
  expect(shown).toContain('class="iv"');
  expect(shown).toContain('<span class="lg-in">');
  const quiet = rowOf(indicated([output("a", "rsi@1", { show: { ...SHOWN, values: false, inputs: false } })]), "RSI");
  expect(quiet).not.toContain('class="iv"');
  expect(quiet).not.toContain('class="lg-in"');
  expect(quiet).toContain('<span class="nm">RSI</span>');
});

test("a layer's raster key stays when inputs are off (its own class, not the inputs'), and its note follows the name", () => {
  const row = { ...output("a", "rsi@1"), id: "a" };
  const layers = [{ id: "a", plugin: "taji-heat", model: null, error: null, dropped: 0, delay: null, newest: null, note: "CME · 10 levels · since Wed, Sep 30 · 3:45 PM", raster: { spanMs: 1000, lo: 1, hi: 9, unit: undefined, ramp: "linear-gradient(to right, #000000ff, #ffffffff)" } }];
  const markup = rowOf(indicated([row], undefined, layers), "RSI");
  expect(markup).toContain('<span class="lg-key" data-eid="pane.legend.raster">');
  expect(markup).toContain('<span class="lg-note" data-eid="pane.legend.note">· CME · 10 levels · since Wed, Sep 30 · 3:45 PM</span>');
  const css = readFileSync(new URL("./chart.css", import.meta.url), "utf8");
  expect(css).toContain('.lg-ind[data-inputs="false"] .lg-in,');
  expect(css).not.toMatch(/data-inputs="false"\] \.lg-key/);
});

test("a layer row names its tape and says a sampled one; with neither it says nothing", () => {
  const row = { ...output("a", "rsi@1"), id: "a" };
  const layer = { id: "a", plugin: "taji-orderflow", model: null, error: null, dropped: 0, delay: null, newest: null, note: null, raster: null };
  const of = (tape: string | null, sampled: boolean) => rowOf(indicated([row], undefined, [{ ...layer, tape, sampled }]), "RSI");
  expect(of("massive", false)).toContain('<span class="lg-key" data-eid="pane.legend.provider">via Massive</span>');
  expect(of("massive", false)).not.toContain("pane.legend.sampled");
  expect(of("massive", true)).toContain('<span class="lg-pill" data-chip="sampled" data-eid="pane.legend.sampled">Sampled</span>');
  const none = of(null, false);
  expect(none).not.toContain("pane.legend.provider");
  expect(none).not.toContain("pane.legend.sampled");
});

test("a raster row keys its ramp with one swatch between its two cut-off figures; a row without a raster has none", () => {
  const row = { ...output("a", "rsi@1"), id: "a" };
  const layer = { id: "a", plugin: "taji-heat", model: null, error: null, dropped: 0, delay: null, newest: null, note: null };
  const ramp = "linear-gradient(to right, #0a1128ff, #fff1d6ff)";
  const keyed = rowOf(indicated([row], undefined, [{ ...layer, raster: { spanMs: 1000, lo: 56, hi: 1220, unit: undefined, ramp } }]), "RSI");
  expect(keyed.match(/pane\.legend\.ramp/g)).toHaveLength(1);
  const [lo, swatch, hi] = [keyed.indexOf(">1 s · 56<"), keyed.indexOf('data-eid="pane.legend.ramp"'), keyed.indexOf("1.22K</span>")];
  expect(lo).toBeGreaterThan(-1);
  expect(swatch).toBeGreaterThan(lo);
  expect(hi).toBeGreaterThan(swatch);
  expect(keyed).toContain(`<span class="lg-ramp" data-eid="pane.legend.ramp" aria-hidden="true" style="background:${ramp}"></span>`);
  expect(rowOf(indicated([row], undefined, [{ ...layer, raster: null }]), "RSI")).not.toContain("pane.legend.ramp");
});

test("a layer's row draws the D with its minutes while its newest frame is delayed, and `as of <time>` once its newest row is over 2 minutes old", () => {
  const row = { ...output("a", "rsi@1"), id: "a" };
  const layer = { id: "a", plugin: "taji-gex", model: null, error: null, dropped: 0, note: null, raster: null };
  const pills = (more: { delay: number | null; newest: number | null }) => rowOf(indicated([row], undefined, [{ ...layer, ...more }]), "RSI");
  const late = pills({ delay: 900, newest: null });
  expect(late).toContain('<span class="chip delayed" data-eid="pane.legend.delay" data-tip="Delayed data: 15 min delayed" data-tip-tap="true"><span class="mk-chip" data-chip="delay" aria-hidden="true">D</span>· Delayed 15m</span>');
  expect(late).not.toContain("lg-pill");
  expect(late).not.toContain("pane.legend.stale");
  const stale = pills({ delay: null, newest: TICK - 600 });
  expect(stale).toContain('<span class="lg-pill" data-chip="problem" data-eid="pane.legend.stale">as of Tue, Sep 29 · 3:20 PM</span>');
  expect(stale).not.toContain("pane.legend.delay");
  const both = pills({ delay: 900, newest: TICK - 600 });
  expect(both.indexOf("pane.legend.delay")).toBeGreaterThan(-1);
  expect(both.indexOf("pane.legend.stale")).toBeGreaterThan(both.indexOf("pane.legend.delay"));
  const fresh = pills({ delay: null, newest: TICK - 60 });
  expect(fresh).not.toContain("pane.legend.delay");
  expect(fresh).not.toContain("pane.legend.stale");
  const hourly = (age: number) => pills({ delay: null, newest: TICK - age, pace: 3600 } as { delay: null; newest: number });
  expect(hourly(3000)).not.toContain("pane.legend.stale");
  expect(hourly(7300)).toContain("pane.legend.stale");
});

test("an interval Visibility hides: the row greyed, a crossed eye before its name, no values", () => {
  const row = rowOf(indicated([output("a", "rsi@1", { show: { ...SHOWN, interval: false } })]), "RSI");
  expect(row).toStartWith('<div class="r out"');
  expect(row).toMatch(/data-eid="pane\.legend\.interval_hidden"[^>]*><svg[^>]*width="14"[^>]*stroke-width="1.75"[^>]*class="lucide lucide-eye-off[^"]*".*<span class="nm">RSI<\/span>/s);
  expect(row).not.toContain('class="iv"');
  expect(rowOf(indicated([output("a", "rsi@1")]), "RSI")).not.toContain("interval_hidden");
});

test("a value prints at the binding's precision when set, else in the row's own format", () => {
  const rsi = output("a", "rsi@1");
  const format = (v: number) => v.toFixed(2);
  expect(valueCell(rsi, 0, 50.123456, { precision: 4, format, served: "#2962ff" })?.text).toBe("50.1235");
  expect(valueCell(rsi, 0, 50.123456, { precision: 0, format, served: "#2962ff" })?.text).toBe("50");
  expect(valueCell(rsi, 0, 50.123456, { precision: undefined, format, served: "#2962ff" })?.text).toBe("50.12");
  expect(valueCell(rsi, 0, null, { precision: 4, format, served: "#2962ff" })).toBeNull();
});

test("a painted output's value takes the bar's colour, MACD's histogram's; a bar it paints nothing on, its served colour", () => {
  const hist: Indicator = { ...output("m", "macd@1"), colors: ["#26a69a", "up", null], v: [0.4, 0.3, 0.2] };
  const o = { precision: undefined, format: (v: number) => v.toFixed(2), served: "#2962ff" };
  expect(valueCell(hist, 0, 0.4, o)?.color).toBe("#26a69a");
  expect(valueCell(hist, 1, 0.3, o)?.color).toBe("var(--up)");
  expect(valueCell(hist, 2, 0.2, o)?.color).toBe("#2962ff");
  expect(valueCell(output("a", "rsi@1"), 0, 50, o)?.color).toBe("#2962ff");
});

test("a tag's colour is its bar's: painted, a computed plot's per-row one over its served #2962ff, opaque, else the served one", () => {
  const computed: Indicator = { ...output("c", "script@1"), colors: ["#f2364580", "#089981ff", null], v: [1, 2, 3] };
  expect([0, 1, 2].map((at) => valueColour(computed, at, "#2962ff"))).toEqual(["#f23645", "#089981", "#2962ff"]);
  expect(valueColour({ ...computed, colors: ["up"] }, 0, "#2962ff")).toBe("var(--up)");
  expect(valueColour(output("a", "sma@1"), 5, "#2962ff33")).toBe("#2962ff");
});

test("the volume's value takes its column's served colour unblended", () => {
  const vol: Indicator = { ...output("v", "volume@1"), kind: "histogram", colors: ["#1fc7a080", "#ff4d5e80"], v: [5, 6] };
  const o = { precision: undefined, format: (v: number) => v.toFixed(0), served: "#2962ff" };
  expect([0, 1].map((at) => valueCell(vol, at, vol.v[at], o)?.color)).toEqual(["#1fc7a0", "#ff4d5e"]);
});

test("a value draws opaque at any plot transparency, a painted bar's colour or the served one", () => {
  const painted: Indicator = { ...output("g", "gradient@1"), colors: ["#2962ff80", "#2962ffe6", "#2962ff"], v: [1, 2, 3] };
  const o = { precision: undefined, format: (v: number) => v.toFixed(2), served: "#2962ff1a" };
  expect([0, 1, 2].map((at) => valueCell(painted, at, painted.v[at], o)?.color)).toEqual(["#2962ff", "#2962ff", "#2962ff"]);
  expect(valueCell(output("c", "close@1"), 0, 1, o)?.color).toBe("#2962ff");
});

test("a fault's ! is a popover's trigger; its card says the kind, the message and the line", () => {
  // The kernel serves `meta.fault` as JSON fields; the legend reads them, never splitting a sentence.
  const fault = { kind: "threw", message: "Error: boom", at: Date.parse("2026-10-21T14:30:00Z") / 1000, line: 9, column: 11 };
  const row = rowOf(indicated([{ ...output("f", "rsi_ts@2", { fault }), v: [] }]), "RSI_TS");
  const key = row.match(/<button [^>]*class="lg-fault"[^>]*>!<\/button>/)?.[0] ?? "";
  for (const attr of ['aria-haspopup="dialog"', 'aria-expanded="false"', 'aria-label="Error in RSI_TS"', 'data-tip="Error: boom"']) expect(key).toContain(attr);
  expect(row).not.toContain('class="iv"');
  // The instant reads in the display timezone, as `from <date>` does.
  const asOf = asOfIn("America/New_York");
  expect(faultParts(fault, asOf)).toEqual({ kind: "threw at Wed, Oct 21 · 10:30 AM", message: "Error: boom", line: "9:11" });
  expect(faultParts({ kind: "compile", message: "Unexpected token: here", line: 2 }, asOf)).toEqual({ kind: "compile", message: "Unexpected token: here", line: "2" });
  expect(faultParts({ message: "a source naming no plot: rsi" }, asOf)).toEqual({ kind: null, message: "a source naming no plot: rsi", line: null });
  const card = renderToStaticMarkup(<FaultCard {...faultParts(fault, asOf)} />);
  expect(card).toBe('<div class="lg-fault-kind">threw at Wed, Oct 21 · 10:30 AM</div><div class="lg-fault-msg">Error: boom</div><div class="lg-fault-line">Line 9:11</div>');
});

test("a row whose read is still out is quiet, its words on its tip and to a screen reader; a refusal is still a !", () => {
  const words = "reading taji-orderflow.delta back to 09:30 ET; the last read refused: timed out";
  const row = (fault: object) => rowOf(indicated([{ ...output("c", "cvd@1", { fault } as never), v: [] }]), "CVD");
  const waiting = row({ kind: "waiting", message: words });
  const open = waiting.match(/^<div [^>]*>/)?.[0] ?? "";
  expect(open).toContain('data-state="waiting"');
  expect(open).toContain(`data-tip="${words}"`);
  expect(waiting).toContain(`data-eid="pane.legend.waiting" role="img" aria-label="${words}"`);
  for (const loud of ["lg-fault", "Error in", "data-fault", 'class="iv"']) expect(waiting).not.toContain(loud);
  const refused = row({ message: "`taji-orderflow.delta` has over 2,000,000 rows on this chart: load fewer bars" });
  for (const loud of ["lg-fault", "Error in CVD", 'data-fault="true"', 'data-state="fault"']) expect(refused).toContain(loud);
  expect(refused).not.toContain("pane.legend.waiting");
});

test("a Desk custom's row states its condition, its versions' base and its fault; a built-in's states its condition alone", () => {
  const fault = { kind: "compile", message: "error[E0425]: cannot find value `x`" };
  const tree = { "desk/d/chart/1/indicators": [{ id: "f", definition: { id: "tilt", source: "Tilt" } }, { id: "h", definition: { id: "drift", source: "Drift" } }, { id: "r", definition: { id: "rsi", source: "RSI" } }] };
  const markup = indicated([output("f", "tilt@3", { fault, yours: true }), output("h", "drift@1", { yours: true, show: { ...SHOWN, interval: false } }), output("r", "rsi@1")], tree);
  const open = (name: string) => rowOf(markup, name).match(/^<div [^>]*>/)?.[0] ?? "";
  expect(open("TILT")).toContain('data-state="fault"');
  expect(open("TILT")).toContain('data-versions-base="desk/d/indicators/tilt"');
  expect(open("TILT")).toContain('data-fault="true"');
  expect(open("DRIFT")).toContain('data-state="hidden"');
  expect(open("DRIFT")).toContain('data-versions-base="desk/d/indicators/drift"');
  expect(open("DRIFT")).not.toContain("data-fault");
  expect(open("RSI")).toContain('data-state="live"');
  expect(open("RSI")).not.toContain("data-versions-base");
});

test("Show as table opens the binding's input bars, stored, by the chart's item and interval; none without them", () => {
  expect(indicatorTableProps({ name: "Tilt", item: "equity:AAPL", timeframe: "5m" })).toEqual({
    source: { product: "bars", words: { symbols: "equity:AAPL", timeframe: "5m", store_only: "1", limit: "200" } },
    columns: [
      { column: "start_dt", label: "Time", format: "date" },
      { column: "open", label: "Open", format: "price" },
      { column: "high", label: "High", format: "price" },
      { column: "low", label: "Low", format: "price" },
      { column: "close", label: "Close", format: "price" },
      { column: "volume", label: "Volume", format: "int" },
    ],
    title: "Tilt · input bars",
  });
  expect(indicatorTableProps({ name: "Tilt", item: null, timeframe: "5m" })).toBeNull();
  expect(indicatorTableProps({ name: "Tilt", item: "equity:AAPL", timeframe: null })).toBeNull();
});

test("a fault card keeps a compiler's lines, spaces and carets as written, scrolled under its acts; a need's sentence wraps as prose", () => {
  const css = readFileSync(new URL("./chart.css", import.meta.url), "utf8");
  const rule = (selector: string) => css.match(new RegExp(`(?:^|\\n)${selector.replace(/[\\.[\]]/g, "\\$&")}\\{([^}]*)\\}`))?.[1] ?? "";
  expect(rule(".lg-fault-msg")).toContain("white-space:pre-wrap");
  expect(rule(".lg-fault-msg")).toContain("max-height:240px");
  expect(rule(".lg-fault-msg")).toContain("overflow:auto");
  expect(rule(".lg-fault-card.float")).toContain("max-width:480px");
  expect(rule(".lg-fault-card[data-need] .lg-fault-msg")).toContain("white-space:normal");
  expect(rule(".lg-fault-acts")).toContain("display:flex");
  const message = "error[E0425]: cannot find value `x`\n  at src/lib.rs:9:11\n  |\n9 |     x + 1\n  |     ^ not found";
  expect(renderToStaticMarkup(<FaultCard kind="compile" message={message} line="9:11" />)).toContain(`<div class="lg-fault-msg">${message}</div>`);
});

test("a layer a link would ready says what it needs on its !, in place of its read's refusal", () => {
  const row = { ...output("a", "rsi@1"), id: "a" };
  const layer = { id: "a", plugin: "taji-orderflow", model: null, error: "no linked provider serves depth", dropped: 0, delay: null, newest: null, note: null, raster: null };
  const need = "Needs order book: link Schwab or TradeStation";
  const key = (more: object) => rowOf(indicated([row], undefined, [{ ...layer, ...more }]), "RSI").match(/<button [^>]*class="lg-fault"[^>]*>!<\/button>/)?.[0] ?? "";
  expect(key({ need })).toContain('aria-label="What RSI needs"');
  expect(key({ need })).toContain(`data-tip="${need}"`);
  expect(key({ need: null })).toContain('aria-label="Error in RSI"');
  expect(key({ need: null })).toContain('data-tip="no linked provider serves depth"');
});

test("a zero-output binding's row is its name, inputs and gear: no value cell, no swatch", () => {
  const zigzag: Indicator = {
    id: "z",
    name: "",
    valueless: true,
    pane: "overlay",
    meta: { name: "Zigzag", definition: "zigzag@1", legend: [{ text: "5", key: "deviation" }, { text: "10", key: "legs" }], levels: [], fills: [], show: SHOWN },
    v: [null],
  };
  const markup = indicated([zigzag], { "desk/d/chart/1/indicators": [{ id: "z", definition: { source: "Zigzag" } }] });
  const row = rowOf(markup, "Zigzag");
  expect(row).toContain('<span class="nm">Zigzag</span>');
  expect(row.replace(/<[^>]*>/g, "|")).toContain("|5||10|");
  expect(row).toContain('aria-label="Settings for Zigzag"');
  expect(row).not.toContain('class="iv"');
  expect(row).not.toContain('class="sw"');
});

test("the swatch is the output's served colour", () => {
  const vol: Indicator = { ...output("v", "volume@1"), kind: "histogram", plot: { title: "Volume", color: "#abcdef", offset: 0, width: 1, visible: true } };
  const was = { document: globalThis.document, getComputedStyle: globalThis.getComputedStyle };
  Object.assign(globalThis, { document: { documentElement: {} }, getComputedStyle: () => ({ getPropertyValue: () => "" }) });
  try {
    const row = rowOf(legend("alpaca", "live", { indicators: [vol] }).markup, "VOLUME");
    expect(row).toContain('<i class="sw" style="background:#abcdef"></i>');
  } finally {
    Object.assign(globalThis, was);
  }
});

test("the title row's flag sets red on a listed symbol, clears a set one, and says the kernel's refusal instead of dropping it", async () => {
  const flagged = legend("alpaca", "live", { watchlist: { flags: { "equity:AAPL": "red" }, rows: [{ symbol: "equity:AAPL" }] } }).markup;
  expect(flagged).toMatch(/data-eid="pane\.legend\.flag" aria-label="Unflag AAPL" aria-pressed="true"/);
  const plain = legend("alpaca", "live", { watchlist: { flags: {}, rows: [{ symbol: "equity:AAPL" }] } }).markup;
  expect(plain).toMatch(/data-eid="pane\.legend\.flag" aria-label="Flag AAPL" aria-pressed="false"/);
  const posts: [string, unknown][] = [];
  const answer = (status: number, body: unknown) => async (path: string, sent: unknown) => (posts.push([path, sent]), { status, body });
  expect(await flagAct("d", "equity:AAPL", "red", answer(200, {}))).toBeNull();
  expect(await flagAct("d", "equity:AAPL", null, answer(200, {}))).toBeNull();
  expect(posts).toEqual([
    ["desk/d/watchlist/flag", { symbol: "equity:AAPL", flag: null }],
    ["desk/d/watchlist/flag", { symbol: "equity:AAPL", flag: "red" }],
  ]);
  expect(await flagAct("d", "equity:AAPL", null, answer(409, { error: "not_listed", reason: "AAPL is not on the watchlist" }))).toBe("409 · not_listed: AAPL is not on the watchlist");
});

test("at rest a forward-shifted output reads its far right, past the last bar; hovered, or unshifted, the bar's own", () => {
  const lead: Indicator = { id: "i", name: "lead", plot: { title: "Lead", color: "", offset: 2, width: 1, visible: true }, v: [1, 2, 3, null, 5] };
  expect(placed(lead, 2, true)).toBe(4);
  expect(placed(lead, 1, false)).toBe(1);
  expect(placed({ ...lead, plot: { ...lead.plot!, offset: 0 } }, 2, true)).toBe(2);
  expect(placed({ ...lead, plot: { ...lead.plot!, offset: -2 } }, 2, true)).toBe(2);
});

test("the legend's fold is the pane's setting: folded, one line of its rows' names that unfolds on a press", () => {
  const rows = [output("a", "rsi@1"), output("b", "macd@1")];
  const open = indicated(rows);
  expect(open).toMatch(/data-eid="pane\.legend\.fold"[^>]*aria-expanded="true"/);
  expect(open).toContain('data-name="RSI"');
  expect(open).not.toContain("pane.legend.folded");
  const folded = indicated(rows, undefined, undefined, { indicators_folded: true });
  expect(folded).toMatch(/data-eid="pane\.legend\.fold"[^>]*aria-expanded="false"/);
  expect(folded).not.toContain('data-name="RSI"');
  // Its words are its name (WCAG 2.5.3); what a press does is its tip.
  expect(folded).toMatch(/<button type="button" class="lg-folded" data-eid="pane\.legend\.folded" data-tip="Show indicator legend" aria-expanded="false">RSI · MACD<\/button>/);
  // The chevron and the line post the fold through the view's settings, as the Settings dialog's legend checks do.
  expect(foldPost("desk/d/chart/1", false)).toMatchObject({ path: "desk/d/chart/1/set_view", body: { settings: { indicators_folded: false } } });
  expect(foldPost("desk/d/chart/1", true).body).toEqual({ settings: { indicators_folded: true } });
});

test("a bare-name Desk custom (its batch `yours`) gets the Versions chevron after its name; pinned and built-in bindings get none", () => {
  const pulse = { ...output("a", "pulse@2"), meta: { ...output("a", "pulse@2").meta!, name: "Pulse", yours: true as const } };
  const pinned = { ...output("b", "pulse@1"), meta: { ...output("b", "pulse@1").meta!, name: "Pulse pinned", yours: true as const } };
  const builtin = output("c", "rsi@1");
  const layer = { ...output("d", "own_layer"), meta: { ...output("d", "own_layer").meta!, name: "Own layer" } };
  const markup = indicated([pulse, pinned, builtin, layer], {
    "desk/d/chart/1/indicators": [
      { id: "a", definition: { id: "pulse", source: "pulse" } },
      { id: "b", definition: { id: "pulse@1", source: "pulse" } },
      { id: "c", definition: { id: "rsi", source: "RSI" } },
      { id: "d", definition: { id: "own_layer", source: "own_layer" } },
    ],
  });
  const own = rowOf(markup, "Pulse");
  expect(own).toMatch(/<span class="nm">Pulse<\/span><button[^>]*data-eid="pane\.legend\.versions"[^>]*data-tip="Versions of Pulse"[^>]*>.*class="glass-ui-select__icon"/s);
  expect(rowOf(markup, "Pulse pinned")).not.toContain("pane.legend.versions");
  expect(rowOf(markup, "RSI")).not.toContain("pane.legend.versions");
  expect(rowOf(markup, "Own layer")).not.toContain("pane.legend.versions");
});

test("a chart with a gap no source filled shows the problem chip once, on any timeframe; without gaps none", () => {
  const base = { market: null, day: null, venue: null, now: TICK, liveness: "live", simulated: false, late: null, why: null, feed: null, symbol: "ESZ26", tick: null } as const;
  const gapped = statusOf({ ...base, gaps: [[TICK - 600, TICK - 300]] });
  expect(gapped.filter((one) => one.chip === "problem").map((one) => one.title)).toEqual(["Bars missing"]);
  expect(textOf(renderToStaticMarkup(<StatusCard sections={gapped} />))).toContain("This chart has 1 gap no source has filled yet.");
  expect(statusOf({ ...base, gaps: [] }).some((one) => one.title === "Bars missing")).toBe(false);
});

test("with no segments, a gap still draws: one block from the first gap to now; neither, nothing", () => {
  expect(shownSegments("yahoo", [], [[100, 200]], 500)).toEqual([{ provider: "yahoo", from_utc: 100, to_utc: 500 }]);
  expect(shownSegments("yahoo", [], [], 500)).toEqual([]);
});
