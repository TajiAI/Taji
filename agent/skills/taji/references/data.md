# Reading market data

Every product is `read {route: "get/<product>", query}`; `describe {under: "get"}` lists them, `describe {route: "get/bars"}` one's words. `read/calendar/<class>` lists session days. A plugin's own products are listed at `GET /read/plugins` (each row's `products`: its word, columns and spans) and read as `GET /get/<id>.<name>?symbols=…&from=…&to=…`, streamed as any tick product on `/ws/market`.

## What, which, when

- **Which**: `get/bars`, `get/quotes` and a `get/search` with `symbols` take `symbols`, a comma list of items, each `kind:text` (one is a list of one; `symbol` is refused everywhere): `equity:AAPL`, `index:$SPX`, `future:ESZ26` (a dated future spells its two-digit year), `option:<OCC>`, `crypto:BTC/USD`, `future_option`, `forex`, `continuous:ES.c.0` or `continuous:@ES`, `parent:ES.FUT`, `spread:buy:1:<OCC>,sell:1:<OCC>`, `series:GDP`. A search row's `class` and `symbol` make its item. A bare symbol is a 400 naming its kind, and `class` beside `symbols` is a 400: `class` names the class of a symbol-less read (a `get/search` with text: absent = every class; with none, equity, or future with `contracts`). Every answer but a `get/search` with no text (JSON `{rows}`) and a `hold` read is `{meta, rows}`: the symbols' rows in the asked order, instants RFC 3339 UTC, prices, sizes and volumes exact decimal strings (`"187.2"`, never a number), `meta.missing` an entry `{product, symbol, timeframe, error, status}` for each symbol not served beside those that were, `meta.source` where each came from; `meta` also carries `timeframe`, `adjustment` and `dataset_id` on bars. `provider` (a provider or an account handle) pins the source; else the class's `link.prefer.data` list leads in its order, then every other linked provider that serves the ask. Every answer names its `provider`.
- **When**:
  - A span: `from`/`to` (UTC seconds or a `YYYY-MM-DD` New York date; `to` absent is now) on `bars`, and on `quotes` with a `from`, which is bid/ask history. `quotes` with a `limit`, no `from` and no `hold` is a tail: the newest `limit` quotes at or before `to`, oldest first (the spread at an instant). At most `limit` rows (default 5,000, max 10,000): a clamped page carries `meta.cursor`, and the same tool with `cursor` alone reads the next page (once, within 60 s; else read the span again from the last `start_dt`). An answer past 24,000 bytes is fitted: a span is read again at the `limit` that fits, named in `meta.fit` (a tail pages back with `to`), and anything still over is cut into pages; follow `meta.cursor` alone until it is absent. A `quotes` span answers a row per tick, off the vendor every read, and no read stores ticks; with `tape=1s` it answers the recorder's tape instead, a row a recorded second off the store (The tape, below).
  - As of: `at` (UTC seconds; a `YYYY-MM-DD` date is its start, New York midnight, UTC midnight on daily bars) on a `bars` span answers only rows knowable by then, a bar at its end, or its session's close where that is sooner (`to` past it is 400 `lookahead`; no `to` reads to `at`). A backtest-style read is `at` plus `store_only: true`.
  - Now: `quotes` asks the vendor every read; `search` answers from `listings` then `contracts`, asking the vendor only when no row matches the text exactly. Every other answer now is stored and reused unless `refresh: true`.
  - Live: `hold: <ms>` (100 to 60,000) on `quotes` attaches to Taji's one stream for the symbols and answers at `limit` rows or `ms`; `session` keeps an equity's ticks in that session. Live rows are never stored.

## Bars or quotes

- `get/bars` for candles and anything compared with history (`timeframe` `1m` to `M`). A running session's bars are answered but never stored; `knowable` is the instant each bar may be read. A `spread:` item is one item of `symbols`, its legs' net.
- A chart's bars on `/ws/market` come with `status` frames; `status.gaps` (`[[from_utc, to_utc]]`, absent when none) names the spans inside its history no source vouches for, each asked to fill once per stream span and once its provider holds it. An untraded minute inside a vouched span has no bar and is no gap.
- An unpinned `get/bars` is composed from every linked provider that serves its class: `meta.segments` and a chart's `status.segments` name each provider's span `{provider, from_utc, to_utc}`; a `provider` pin answers one provider's bars with none. Where two providers' bars cannot be joined the read is 409 `seam` `{providers, at, reason}`: ask again from `at`, or pin one `provider`.
- `get/quotes` for the state now: the last quote and trade of each symbol as a row `{symbol, provider, ts, ts_init, bid, ask, last, bid_size, ask_size, book_ts, last_ts, last_exchange, last_conditions, delayed, delay_s, halted, session, prev_close, change, change_pct, session_close, session_change, session_change_pct, market_session, next_session, next_at, computed}` (`book_ts` `null` where the vendor dates no book, its age unknown; `last_exchange` and `last_conditions` (a list, empty where none) the last trade's; `halted` and `session` the vendor's own word, `null` where it says none; `delay_s` how many seconds late a `delayed` row runs, `null` where its provider states none; the day figures the provider's own where it states them (a previous close with no change beside it, until its session closes), else Taji's, each column Taji worked out named in `computed`, never computed by you), a figure the vendor lacks `null`. A `from` read answers a row per quote tick on the same columns, a `hold` read a row per frame, its symbol's newest quote beside its newest trade. Today's session and the previous close are bars: the previous close is the close of the bar before the forming `D` bar (`get/bars`). A `spread:` item answers a row per leg: the leg set's net (`net_bid`, `net_ask`, `net_mid`, `net_ts`) and `provider` and `feed` on each, beside the leg (`instrument`, `side`, `ratio`) and its chain row.

## Every product

Each example is its route and query as one URL. `read {route: "read/catalog", query: {kind: "product", q: "<words>"}}` finds one by what it holds, its `schema` its words and its `readiness` who serves it now; one no linked provider serves is 501 `not_served`: say which to link.

| Product | What it is | Example |
|---|---|---|
| bars | OHLCV candles at a timeframe | `get/bars?symbols=equity:SPY&timeframe=D&limit=20` |
| trades | each print, an hour at most, or live with `hold` | `get/trades?symbols=equity:SPY&from=1796398200&to=1796400000` |
| quotes | the quote now, bid/ask history with `from`, a tail with `limit` alone, live with `hold` | `get/quotes?symbols=equity:SPY,equity:QQQ` |
| depth | the order book by side, read through | `get/depth?symbols=future:ESZ26&from=1796398200&levels=10` |
| chains | an underlying's option chain, quotes and greeks | `get/chains?symbols=equity:SPY&dte=30&strikes=5` |
| corporate_actions | splits, dividends and the like | `get/corporate_actions?symbols=equity:AAPL&from=2026-01-01` |
| news | news stories, by symbol or the market's | `get/news?symbols=equity:AAPL&from=2026-12-01` |
| screener | a class's movers, lists and scans | `get/screener?class=equity&scan=gainers&limit=10` |
| fundamentals | one `kind` of table: `income`, `balance`, `cash_flow`, `ratios`, `analyst`, `short_interest`, `short_volume`, `float`. `ratios` holds `pe`, `pb` and the other price multiples only where a provider serves unadjusted closes, which a free install has not: read `details`' own `pe`, in a table `{fold: "last", product: "details", column: "pe", last: 1}` | `get/fundamentals?symbols=equity:AAPL&kind=income` |
| earnings | earnings dates, estimates and results | `get/earnings?symbols=equity:AAPL&from=2026-01-01` |
| filings | a filer's SEC filings, one row per accession | `get/filings?symbols=equity:AAPL&forms=10-K,10-Q` |
| filing_sections | one filing's sections and what changed from the prior one | `get/filing_sections?accession=<accession>&section=<section>` |
| insider_trades | Form 3, 4 and 5 insider transactions | `get/insider_trades?symbols=equity:AAPL&from=2026-10-01` |
| holdings | a 13F filer's positions by quarter | `get/holdings?symbols=equity:AAPL&quarters=2` |
| ownership_stakes | 13D and 13G stakes | `get/ownership_stakes?symbols=equity:AAPL` |
| executive_comp | the proxy's executive pay table | `get/executive_comp?symbols=equity:AAPL` |
| political_trades | trades members of Congress disclosed | `get/political_trades?symbols=equity:AAPL&from=2026-01-01` |
| estimates | analysts' consensus now: low, mean and high of revenue, EPS, EBITDA, EBIT and net income by fiscal period; `period=annual` or `quarterly`, both without it | `get/estimates?symbols=equity:AAPL&period=quarterly` |
| ratings | analysts' rating and price target changes, newest first; the market's latest without `symbols` | `get/ratings?symbols=equity:AAPL&from=2026-10-01` |
| transcripts | one company's earnings calls: the list, or with `call` that call by speaker | `get/transcripts?symbols=equity:AAPL&call=2025Q3` |
| search | symbols by text, a list's members, a root's contracts | `get/search?search=apple` |
| statistics | a venue's settlement, open interest, session high and low | `get/statistics?symbols=future:ESZ26&from=2026-12-01` |
| imbalance | the auction imbalance before an open or close | `get/imbalance?symbols=equity:AAPL&from=2026-12-04` |
| status | halts, pauses and resumptions | `get/status?symbols=equity:AAPL&from=2026-12-04` |
| instrument | what an order may be: tick, point value, quantity step | `get/instrument?symbols=future:ESZ26` |
| details | one instrument's identity, profile and key statistics | `get/details?symbols=equity:AAPL` |
| index_daily | SPX, VIX, VIX1D and VVIX by day | `get/index_daily?symbols=index:$VIX&from=2026-01-01` |
| constituents | an index's members or a fund's US-listed holdings by weight, one item an ask; `limit` the largest, or the first by symbol where the source states no `weight` (`$NDX`, `$DJI`) | `get/constituents?symbols=equity:XLK&limit=10` |
| option_flow | an underlying's option prints with the quote at each, an hour at most | `get/option_flow?symbols=equity:SPY&from=1796398200&to=1796400000` |
| economic | the economic calendar, 31 days at most | `get/economic?from=2026-12-01&to=2026-12-31` |
| series | a table registered with `verb/data/register` | `get/series?symbols=series:<name>` |
| ipos | the market's IPOs, 31 days at most | `get/ipos?from=2026-12-01&to=2026-12-31` |
| taji.sessions | each session's gap and prior, week, month and swing levels | `get/taji.sessions?symbols=equity:SPY` |
| taji.paths | a path study's bands and paths | `get/taji.paths?symbols=equity:SPY&study=<id>` |
| calc | one row of sums Taji works out, on no product's rows; the word `calc` on any other read adds them to its rows (`references/view.md`, Sums) | `get/calc?calc=size = floor(usd(500) / (price(450) - price(440)))` |

## Before anything is linked

- Yahoo answers on a new install: 1m-and-up `bars` (an option's too), `quotes` and `search`. It ranks after every linked provider, so linking one moves its reads to that provider; `provider` still pins the source.
- Who answers is the user's to pick and yours to change when asked: `commit verb/desk/<id>/chart/<n>/set_provider {pane_id, provider}` pins one pane or answer (`null` is Auto): a chart, an option chain, the ladder, news, filings, financials, the calendar, the screener, or a view, table, card, profile or levels pane, whose reads that name no `provider` then ask it. Any other (the watchlist, Details, a stored table, a study's card) is 400 `kind`. `commit verb/link/prefer {kind: "data", product | class, value: [providers]}` orders the sources every unpinned read tries, theirs and live ones too, for one kind of data or one class. A figure whose provider reads `taji` is Taji's own arithmetic: say so.
- It is switched off with the setting `data.yahoo` (false), EDGAR (which serves no tool here) with `data.edgar`: it then answers nothing, as if unlinked.
- Truth: `read read/data/coverage` on the running kernel: what answers, per class, and what Yahoo gives and its limits.

## Cache first

- Every answer but a tick span is stored under the provider that gave it. A repeat is served from the store, and a span past what is held fetches only the rest. The `{meta, rows}` answers say so in `meta.source`.
- Before choosing a provider or a span: `read read/data/coverage` (who serves what per class; a `null` cell is unmeasured, never a no), `data/coverage/<class>` (how far back), `data/freshness` (how late live data arrives), `data/datasets` and `data/cache` (what this device holds).
- `commit verb/data/dump` drops one dataset's stored rows and coverage (a `dataset_id` off `data/datasets`); its pulls and cost stay, and the next read of the range fetches and pays again. Ask the user first.
- A read never buys. A metered provider (Databento), or any provider under `store_only: true`, answers 409 `fetch_first` with `gaps` (each `{product, provider, symbol, timeframe, from, to}`) and `quote_usd`, what buying them costs. `commit {route: "fetch", body: {…, dry_run: true}}` prices it; buy only on the user's yes; it is held to the data budget.
- An answer's equity bars are on one basis: the `adjustment` asked, else a pinned provider's own, else split-spinoff; a symbol held only on another basis is a gap, and a pinned provider that does not state the basis is `not_served` (Databento serves raw alone, Massive raw and split); unpinned, where no linked provider of the class serves it (a basis, an interval, reach, a session or a word it lacks), the read is 501 `not_served`, `skipped` naming each and why. Every refusal is one body `{error: <code>, reason, …}`; `describe {route}`'s `refusals` names a route's codes.

## The tape

- The recorder keeps a symbol's quotes, book and prints a row a second, window or none, once the user names it: `commit verb/ui/settings/set {key: "recorder_tape", value: ["equity:SPY"]}` (the whole list).
- Read that tape with `tape=1s` and `from`, `to` on `get/quotes`, `get/depth` or `get/trades`, off the store and unbilled; `read/recorder` says what is held and why a stream is refused.
- A study's product column reads the tape with `words: {tape: "1s"}`: on `trades` its seconds' `close`, `volume`, `buy_volume` and `sell_volume`, on `quotes` its `bid` and `ask`, over any span.

## Anti-patterns

- **Building candles from quotes.** A quote samples state and misses the prints between updates. Read `get/bars`; coarser timeframes come from cached 1m, 5m, 30m, 1h, 4h or D bars.
- **One call per symbol.** `get/bars` and `get/quotes` take the whole comma list in one call.
- **Reading an empty answer as "no data".** No provider serving the ask is 501 `not_served`, naming each linked provider passed over and why. A `hold` read answers `rows: []` when nothing arrived in the window, a closed market included. `data/coverage` says what is served.
