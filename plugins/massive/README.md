# Massive

Market data from Massive, formerly Polygon.io: bars, quotes, trades and more for stocks, options, futures, indexes and crypto.

## Before you link

You need your Massive API key, from its dashboard. Massive is data only: the key places no orders and reads no account.

### Access

- One static key; no OAuth, expiry or refresh.
- Real-time individual plans carry `qualifications: ["non_professional"]` (P, pricing).
- No sandbox; the spec's `api.staging.massive.com` is internal (U).

### Fees and data subscriptions

From `pricing` (P, 2026-10-20). Entitlements are per asset class.

| Class | Basic $0 | Starter | Developer | Advanced |
|---|---|---|---|---|
| equity | end of day, 2 y, 5/min, no WebSocket | $29, 15 min, 5 y, aggregates on WebSocket, snapshot, flat files | $79, 15 min, 10 y, + trades | $199, real-time, 20+ y, + quotes, financials |
| option | end of day, 2 y | $29, 15 min, 2 y, greeks, WebSocket aggregates | $79, 15 min, 4 y, + trades | $199, real-time, 5+ y, + quotes |
| index | end of day, 1+ y, "Limited Index Tickers" | $49, 15 min, WebSocket minute aggregates, no `V` (`V` 15 min delayed, `indices/value.md`) | not offered | $99, real-time, + `V` |
| future | 2 y, no WebSocket | $29, **10 min**, 2 y, WebSocket aggregates | $79, 10 min, 5 y, + trades, top-of-book REST | $199, real-time, 7+ y, + WebSocket quotes |
| forex + crypto | end of day, 2 y | $49, **real-time**, 10+ y, quotes, crypto trades | not offered | not offered |

Add-ons: Financials & Ratios $29, NYSE Order Imbalances $49, partner data (Benzinga, TMX, ETF Global) $99 each (P, pricing).

Quotes now, per each endpoint's Plan Access table (P, docs `.md` pages, fetched 2026-12-02): an equity's `/v2/last/nbbo` Stocks Advanced only; the option contract snapshot Options Starter and up (15 min below Advanced); `/futures/v1/snapshot` Futures Starter and up (10 min below Advanced); `/v3/snapshot/indices` Indices Starter (15 min) and Advanced; the unified `/v3/snapshot` (crypto, forex) Currencies Starter. No Basic tier.

`massive.com/options` lists "Unlimited API Calls" on Starter, Developer and Advanced (P, fetched 2026-12-03). An `option_flow` read (an underlying's sided option prints, `GET /get/option_flow`) needs Developer for the trades and Advanced for the quotes: on Developer it still answers, with every `bid` and `ask` null and each side the contract's tick rule.

## Link

Start `massive` from Connections in the window, or run `taji link massive`. It takes your API key, which Taji seals in the vault.

### Linking

| Step | URL | Controls | Needs (`yours`?) |
|---|---|---|---|
| `plan` | https://massive.com/pricing, https://massive.com/dashboard/signup | Pricing: `Find your plan` button; `Choose an asset class` (`Stocks`, `Options`, `Indices`, `Currencies`, `Futures`); `Payment frequency` (`Monthly`, `Annually`); tiers `Basic`, `Starter`, `Developer`, `Advanced`; `Get started` links on add-ons (base tier card CTA labels unsourced; [pricing](https://massive.com/pricing), fetched 2026-11-18). Signup: `Create account`, `Sign in`, `Sign up with Email`, `Email address`, `Password`, `Google`, `GitHub`, `Forgot password?` ([signup](https://massive.com/dashboard/signup), fetched 2026-11-18). | `yours` (password to sign up/in; money for paid tiers) |
| `keys` | https://massive.com/dashboard/keys | `Keys` page of the dashboard; create and name a key, up to 100 active keys ([KB](https://massive.com/knowledge-base/article/can-i-create-multiple-massive-api-keys), [REST quickstart](https://massive.com/docs/rest/quickstart), fetched 2026-11-18). Exact button and field labels on the authenticated `Keys` page are unsourced (redirects unauthenticated to signup). | none (agent may create and copy once signed in) |

Terms (`risk`, fetched 2026-11-18):
- Individuals ToS §2 ([individuals ToS](https://massive.com/legal/individuals-terms-of-service)): `"solely for your own personal, non-commercial, and non-business purposes"`; §3.3 forbids sharing credentials (`"You may not share an account or Credentials to give another person independent access."`) while permitting `"automated systems or AI agents you authorize"` in `"systems you control"` `"only for your permitted use"`.
- Market Data Terms §1 ([market data ToS](https://massive.com/legal/market-data-terms-of-service)): `"solely for your own personal, non-business and non-commercial use"`; `"This license does not permit you to share Information with anyone else, develop or provide a service or application to other users, use Information for an employer or any other organization, or use it in professional or commercial work."`

## What you get

Market data (bars, quotes, trades, options chains, fundamentals, news and reference data) for equities, options, futures, indexes, crypto and forex, according to your plan. What it serves, cell by cell: [Massive coverage](../../docs/reference/coverage/massive.md).

## Behaviour and limits

Vendor docs, specs and SDKs read 2026-09-28 (reference paths 2026-09-29, spec pin 2026-10-27); `## Measured` is keyed walks and probes 2026-09-28, 2026-10-08, 2026-10-29 to 2026-10-31.

P = vendor doc, spec or official SDK; S = secondary; U = inferred. `spec` = `https://api.massive.com/openapi` (OpenAPI 3.0.3, 156 paths on 2026-12-02, unauthenticated GET); `pricing` = the JSON embedded in `massive.com/pricing`; `py` = `github.com/massive-com/client-python` @ master.

Polygon.io became Massive on 2025-10-30; keys carry over and `api.polygon.io` "remains supported for an extended period" (P, py `README.md:5`). Market data only.

### Transport and limits

- Over the per-class limit: `429` "You've exceeded the maximum requests per minute" (P, `massive.com/knowledge-base/article/what-is-the-request-limit-for-massives-restful-apis`).
- Measured 2026-09-28: `429` on the 7th request in about 90 s (U: untimed).
- Over a cluster's connection allowance, `/stocks`, `/futures`, `/indices` and `/forex` close the older socket and `/options` refuses the new one at its auth; the closed one gets `max_connections`, "You have reached the connection limit for your account" (P, `massive.com/knowledge-base/article/how-many-massive-websocket-connections-can-i-use-at-one-time`, fetched 2026-12-02). Unread: `/crypto` and the delayed host.
- WebSocket field tables are ms; the overview's "seconds" is wrong (P, 2026-10-20).
- Reference endpoints rate in their own bucket (P, request-limit article).
- Concurrency: the request-limit article (P, 2026-10-31) states none, only per-minute caps per asset class; HTTP/2 (`curl --http2`, 2026-10-31).
- Idle close, 2026-10-31 (keyless GET, idle N s, GET again): `api.massive.com` keeps a connection 70 s; at 75 s the GET failed mid-close, by 80 s it redials. The request-limit article names no reference limit for paid plans, so no key warms today (`MassiveClient::warms`).
- Options `Q` is Options Advanced only; futures `T` Developer and above (P, docs, 2026-09-29).

### Data

- Aggregates' `limit`: default 5,000 (P, spec). Stock minute bars span pre-market to after-hours ET, none for a minute without a trade; futures bars are in CT (P, docs `.md` pages).
- 1 s bars: `range/1/second` (spec `timespan` enum `second`) and a future's `resolution=1sec` (spec: units `sec, min, hour, ...`), asked a day at a time, live the `A` (crypto `XAS`) per-second channel, one bar per second with a qualifying trade (P, spec and the aggregates-per-second `.md` pages, fetched 2026-12-06). Taji reads a second's history and live on every class the minute is read on; unmeasured (U).
- Index aggregates: "Records date back to February 14, 2023" on every indices plan, REST and minute flat files alike (P, [custom bars](https://massive.com/docs/rest/indices/aggregates/custom-bars.md), [minute aggregates](https://massive.com/docs/flat-files/indices/minute-aggregates.md), fetched 2026-12-12): the index minute depth row. VIX's own first bar is not stated (U).
- Stock and crypto snapshots answer `tickers` unpaged; indices page 250, futures 50,000 (P, spec).
- The single-ticker stock snapshot, an equity's forming day, "is cleared at 3:30 AM EST and begins updating [...] as early as 4:00 AM EST"; whether its `day` counts pre-market is not stated (P, `massive.com/docs/rest/stocks/snapshots/single-ticker-snapshot`, fetched 2026-12-02); day volume unmeasured against the SIP (U).

### Measured

Measured through the hub on a history-tier key (P).

- The futures tier probe's plain-date `window_start.gte` is accepted, as are bar reads with `window_start` in ns.
- 1m bars of 2026-09-23, each `source: massive` then `cache`: AAPL 390 rows, `SPY260925C00775000` 399, `MNQZ26` 1380, `BTC/USD` 1440. Indices are not included on that plan tier.
- `range/5/minute` and `range/30/minute` (raw, `limit=50000`, bearer) equal the fold of `range/1/minute`: SPY, 2026-10-29 and 10-30, 04:00-20:00 ET, 384 and 64 bars against 1,877 minutes, every OHLC and volume equal, labelled by start on the 04:00 clock grid; 30 days is one request each (19,729, 4,218 and 704 bars, about 0.5-0.9 s); equity only here (probed 2026-10-31).
- 5m and 30m on the other classes (2026-10-31, UTC day 2026-10-29, `to` inclusive so each count carries the next midnight's row): option `O:SPY261120C00775000` `range/{n}/minute` 80 and 15 bars against 234 minutes; crypto `X:BTCUSD` 289 and 49 against 1,441; forex `C:EURUSD` 289 and 49 against 1,441; future `ESZ6` `resolution=5min|30min` 276 and 46 against 1,380 (the Globex day, `session_end_date` 2026-10-29). Indices return 403 at 5m and 30m without an index plan.
- Hour tiers (`range/{1,4}/hour`, futures `resolution=1hour|4hour`, measured 2026-11-07): the vendor counts from midnight New York, never the session's open (option 1h/4h, forex 4h, future 4h, stock regular and `24h` fall off Taji's grid and fold).
- An option's extended minutes (2026-12-01, `range/1/minute`): `O:SPY261203C00739000` 375 bars 07:30–16:14 ET, 8 before 09:30; `O:AAPL261204C00352500` 6 before 09:30 and 3 from 16:00; `O:QQQ261203C00669000` 2 before 09:30, the bars TradeStation's `USOptPreAndPost` answers. Its facts declare an option's `extended` bars.
- Forex `C:EURUSD` 1m: 1,440 bars a UTC day (24 h, plus the inclusive boundary row); D: stamped 00:00 UTC, `v` equals `n` (a quote count, never a traded size); prices to 5 decimals (2026-10-31).
- Forex, 2026-10-31: `/v3/quotes/C:EURUSD`, `/v1/last_quote/currencies` and the forex gainers answer `NOT_AUTHORIZED` without a forex quotes plan (plan gate), so forex quote history and screener are offered, unread (a forex quote now reads the unified `/v3/snapshot`, unmeasured); the `/v3/reference/tickers` reads answer.
- Older than the plan's window is `403` `NOT_AUTHORIZED`, "Your plan doesn't include this data timeframe".
- 2026-10-08: on history tiers for equity, option, future and crypto (no index or live tier), 1m and D bars, instrument, search, calendar, futures status and statistics, equity news, short interest, short volume and float answered; index, trades, quotes, chains, screeners, option statistics, ratios, financials and earnings returned 403. Live unmeasured: no live tier.

### Not read

- `/v1/summaries`, grouped daily, `/prev`, `/v1/open-close`, `/v2/last/trade`, `/v1/last/crypto`: bars and trades serve these.
- `/v2/ticks/*`, `/v1/historic/*`: deprecated for `/v3/*`; crypto book is `XL2` alone.
- FMV, `LV`, Launchpad, business and alt feeds, `futures/{cme,…}`: business plans.
- Flat files: their own S3 keys (P, py `examples/tools/hunting-anomalies/README.md:27-30`).
- Tickers carry no 52-week range or ISIN.
- OTC, futures `type=combo`, continuous futures, futures options, bonds, CFDs: none offered.

### Symbology and gotchas

- Futures take ONE year digit: `GCJ5` is April 2025 gold (P, spec examples).

## Open

- Whether a delayed-plan key authenticates on `socket.massive.com` or only on `delayed.`.
- Whether a snapshot or aggregate marks itself delayed.
- Seconds: each class's `range/1/second` answer and the live `A` frame against a keyed walk (`equity_bars_1s` in `tests/live.rs` is written, not yet run), and how deep a plan's second history reaches.
- How late a WebSocket `AM` bar arrives, and whether late trades revise it.
- Index, every live feed, and endpoints requiring higher plan tiers (2026-10-08): unmeasured.
- Whether an index option's snapshot underlying is its OCC root (`SPXW`) or the index; Taji sends the root (U).
- Whether `/v3/trades` takes `X:BTCUSD` as the aggregates do (the spec's example is `X:BTC-USD`).
- Whether contracts `expired=true` adds or narrows to expired ones; search sends none, an instrument `as_of` its expiry.
- `option_flow`: whether `as_of` with `expired=true` lists the contracts that expired after the span's day (the read unions it with the unflagged list), and the wall time of a read, thousands of requests for SPY, against the hub's per-call timeout. `option_flow_spy_states_quotes_where_the_plan_does` prints both once run on an Advanced key.
- Massive states `conditions` as numeric ids, and no id-to-OPRA-letter map is read, so a multi-leg or late option print is classed rather than left unclassed.
- `/vX/reference/ipos` types `listing_date` int64, its example `"2024-06-07"`; Taji reads the date string.
- Whether Options Basic's refusal of `/options/v1/open-interest/underlying` is a 403 `NOT_AUTHORIZED` like the other plan gates (the docs name the plans, not the body), and whether the totals of an index underlying (`SPX`, the docs' own example) answer for `index:SPX`: Taji reads equities only.
- Whether `/v3/reference/tickers/{ticker}` and `/v3/reference/options/contracts/{ticker}` answer an unlisted ticker 404 `{"status":"NOT_FOUND"}` (the spec names none; `listed` reads that, else unknown).
- Live `option_flow`: the `Q` socket caps at 1,000 contracts a connection.
- A crypto trade's `XT` frame states the sell and buy side in its `c` codes 1 and 2; Taji keeps them as `conditions` and leaves `aggressor` null, so the side resolves by the tick rule, marked as such.
- The option now-quote decoder drops `last_quote.bid_size` and `ask_size`; an instrument's `currency` is `currency_name` uppercased (`plugins/massive/src/source.rs`), which for a crypto or forex pair is a name, not an ISO code: unverified.

## References

- OpenAPI: https://api.massive.com/openapi
- How the integration works, and why: [ARCHITECTURE.md](ARCHITECTURE.md)
