// The Connections data sheet's kernel state for the app's scenes: the wire's own
// shapes (`src/data/model.ts`), three sources. `fixtures.test.ts`
// holds the key sets to the kernel's wire fixtures.
import type { Coverage, CoverageRow, Source } from "../src/data/model";
import type { Freshness, FreshRow, FreshSource } from "@taji/kit/connections/fresh";

const src = (source: string, from: string | null, over: Partial<Source> = {}): Source => ({
  source,
  from,
  rolling_days: null,
  adjustment: null,
  total_return: false,
  sessions: ["regular"],
  history: "range",
  ...over,
});
const row = (product: string, granularity: "D" | "1m" | null, sources: Source[], extend: CoverageRow["extend"] = []): CoverageRow => ({
  product,
  granularity,
  from: sources.map((s) => s.from).filter((d): d is string => d !== null).sort()[0] ?? null,
  sources,
  extend,
});
const today = (source: string) => src(source, null, { history: "today", sessions: [] });

export const COVERAGE: Record<string, Coverage> = {
  equity: {
    class: "equity",
    default_session: "regular",
    rows: [
      row("bars", "D", [
        src("tradestation", "1999-01-04", { adjustment: "split" }),
        src("alpaca", "2016-01-04", { adjustment: "split-spinoff", sessions: ["regular", "extended"] }),
        src("robinhood-agentic", "2001-01-02", { adjustment: "split-dividend", total_return: true }),
      ]),
      row(
        "bars",
        "1m",
        [
          src("alpaca", "2016-01-04", { adjustment: "split-spinoff", sessions: ["regular", "extended", "24h"] }),
          src("tradestation", "2011-01-03", { adjustment: "split", sessions: ["regular", "extended"] }),
        ],
        [{ link: "databento", from: "2004-01-02", cost: "metered", history: "range" }],
      ),
      row("trades", null, [src("alpaca", "2016-01-04", { sessions: ["regular", "extended"] })]),
      row("quotes", null, [src("alpaca", "2016-01-04", { sessions: ["regular", "extended"] })]),
      row("news", null, [src("alpaca", "2015-01-01", { sessions: [] })]),
      row("fundamentals", null, [today("robinhood-agentic")]),
      row("earnings", null, [today("robinhood-agentic")]),
    ],
  },
  index: {
    class: "index",
    default_session: "regular",
    rows: [
      row("bars", "D", [src("tradestation", "1999-01-04"), src("robinhood-agentic", "2001-01-02")]),
      row("bars", "1m", [src("tradestation", "2016-01-04")]),
    ],
  },
  future: {
    class: "future",
    default_session: "extended",
    rows: [
      row("bars", "D", [src("tradestation", "2010-01-04")]),
      row("bars", "1m", [src("tradestation", "2016-01-04")]),
      row("trades", null, [], [{ link: "databento", from: "2010-06-06", cost: "metered", history: "range" }]),
    ],
  },
  option: {
    class: "option",
    default_session: "regular",
    rows: [
      row("chains", null, [today("alpaca"), today("tradestation")], [{ link: "databento", from: "2013-04-01", cost: "metered", history: "sessions" }]),
      row("bars", "1m", [src("alpaca", "2024-02-05")]),
    ],
  },
  crypto: {
    class: "crypto",
    default_session: "regular",
    rows: [
      row("bars", "D", [src("alpaca", "2021-03-01", { sessions: ["24h"] })]),
      row("bars", "1m", [src("alpaca", "2021-03-01", { sessions: ["24h"] })]),
      row("trades", null, [src("alpaca", "2021-03-01", { sessions: ["24h"] })]),
      row("quotes", null, [src("alpaca", "2021-03-01", { sessions: ["24h"] })]),
    ],
  },
  future_option: { class: "future_option", default_session: "regular", rows: [row("chains", null, [today("tradestation")])] },
};

const stream = (source: string, lag_s: number, hours: string | null, over: Partial<FreshSource> = {}): FreshSource => ({
  source,
  lag_s,
  how: "stream",
  every_s: null,
  symbols_at_once: "any",
  hours,
  why: null,
  ...over,
});
const BASIC = "Basic plan; a paid plan is as it happens";
const fresh = (cls: string, product: string, granularity: FreshRow["granularity"], sources: FreshSource[]): FreshRow => {
  const best = [...sources].sort((a, b) => a.lag_s - b.lag_s)[0]!;
  return { class: cls, product, granularity, freshest: { source: best.source, lag_s: best.lag_s }, sources };
};
const RTH = "09:30–16:00 ET";
const EXT = "04:00–20:00 ET";
const GLOBEX = "18:00–17:00 ET";

const YAHOO = { how: "poll", every_s: 0.5 } as const;
export const FRESHNESS: Freshness = {
  rows: [
    fresh("equity", "bars", "1m", [
      stream("tradestation", 0, EXT, { why: "sim account; the market data is real" }),
      stream("robinhood-agentic", 1, RTH, { how: "poll", every_s: 0.5, symbols_at_once: 1 }),
      stream("alpaca", 900, EXT, { why: BASIC }),
      stream("yahoo", 0, EXT, YAHOO),
    ]),
    fresh("equity", "quotes", null, [stream("tradestation", 0, EXT), stream("alpaca", 900, EXT, { why: BASIC }), stream("yahoo", 0, EXT, YAHOO)]),
    fresh("equity", "trades", null, [stream("alpaca", 900, EXT, { why: BASIC })]),
    fresh("equity", "depth", null, [stream("tradestation", 0, EXT, { symbols_at_once: 20 })]),
    fresh("index", "bars", "1m", [stream("tradestation", 0, RTH)]),
    fresh("index", "quotes", null, [stream("tradestation", 0, RTH)]),
    fresh("future", "bars", "1m", [stream("tradestation", 0, GLOBEX), stream("yahoo", 600, GLOBEX, { ...YAHOO, why: "Yahoo's futures run 10 minutes late" })]),
    fresh("future", "quotes", null, [stream("tradestation", 0, GLOBEX), stream("yahoo", 600, GLOBEX, { ...YAHOO, why: "Yahoo's futures run 10 minutes late" })]),
    fresh("future", "depth", null, [stream("tradestation", 0, GLOBEX, { symbols_at_once: 20 })]),
    fresh("future", "trades", null, [stream("tradestation", 0, GLOBEX)]),
    fresh("option", "chains", null, [stream("tradestation", 0, "09:30–16:15 ET")]),
    fresh("option", "quotes", null, [stream("tradestation", 0, "09:30–16:15 ET")]),
    fresh("crypto", "bars", "1m", [stream("alpaca", 0, "all day")]),
    fresh("crypto", "trades", null, [stream("alpaca", 0, "all day")]),
    fresh("crypto", "quotes", null, [stream("alpaca", 0, "all day")]),
    fresh("future_option", "quotes", null, [stream("tradestation", 0, null)]),
  ],
  // What the kernel serves for these rows: each source's classes a minute or more behind, in the rows' class order.
  delays: { alpaca: [{ class: "equity", lag_s: 900 }], yahoo: [{ class: "future", lag_s: 600 }] },
};
