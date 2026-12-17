# Unusual Whales: how it works

Unusual Whales (UW) is an options-data vendor served over a token-keyed REST API at `api.unusualwhales.com`. Taji takes three things from it: the day's option tape, each underlying's chain with its NBBO, greeks and open interest, a daily implied-volatility series, and daily call and put volume and open interest. The crate `taji-unusual-whales` (`plugins/unusual-whales/`) is a compiled-in data source: one HTTP client, one `Source`, no bars, no stream, no orders. It fills the platform products `option_flow`, `chains` and `statistics`, and the kernel computes every figure with trading meaning off them, GEX and IV rank included.

## The vendor

**Host.** One production host, `https://api.unusualwhales.com`, every route under `/api/`; there is no version segment and no sandbox ([docs](https://api.unusualwhales.com/docs), fetched 2026-12-11). Every call reads the real feed.

**Socket.** `wss://api.unusualwhales.com/socket?token=<token>`, on API Advanced and above ([websocket](https://api.unusualwhales.com/docs/websocket.md), fetched 2026-12-11). A client joins `{"channel":"option_trades:<ROOT>","msg_type":"join"}`; every frame is `[channel, payload]`, a join's ack a payload `{"response":…,"status":"ok"}`, a print one `option_trades` object (`executed_at` epoch milliseconds). No leave is documented. A missing token is a 401 before the upgrade. From 2026-12-20 00:00 New York a handshake that does not offer permessage-deflate is refused with a 400; `&checkCompression=true` asks for that refusal early.

**Auth.** `Authorization: Bearer <token>`; the OpenAPI document's scheme is `http` `bearer` ([OpenAPI](https://api.unusualwhales.com/api/openapi), fetched 2026-12-11). A token is a UUID created at [the dashboard](https://unusualwhales.com/dashboard/api); one that is not a UUID is 401 `malformed_token`. A token has no expiry or refresh in the docs. Query-string keys are not accepted on REST (the WebSocket takes its token in the query). `UW-CLIENT-API-ID` is named only by [`skill.md`](https://unusualwhales.com/skill.md) (fetched 2026-12-11), never by the OpenAPI document or docs, so Taji does not send it.

**Plans and entitlements.** Plans are on the [pricing page](https://unusualwhales.com/public-api) (fetched 2026-12-11; prices change): API Options Starter ($99 a month, 25,000 requests a month, 1 year of history, no GEX routes), API Basic ($150, unlimited requests, 3 in flight, 2 years), API Advanced ($375, adds the WebSocket and further route groups), Startup ($750, 160,000 a day, 5 in flight) and Enterprise. A plan gates routes, not classes: a refused route is a 403 with `api_feature_access_required`, `advanced_tier_required`, `historic_data_access_missing`, `missing_access`, `route_not_permitted` or a `*_scope_required` code ([errors](https://api.unusualwhales.com/docs/errors.md), fetched 2026-12-11). A trial subscription gets a 403 for a day more than 30 days back.

**API families Taji calls** (all JSON `{"data": [...]}`, empty `[]` on a 200 meaning none):

| Endpoint | What it answers | Doc (fetched 2026-12-11) |
|---|---|---|
| `GET /api/option-trades` | The full option tape of the **latest trading day** only. `limit` up to 500, paged by an `older_than` cursor (Unix s or ms, or ISO 8601); a cursor before the latest day is a 400 `historical_data_not_supported`. A row is a print with its NBBO, venue, condition and a `canceled` flag. | [OpenAPI](https://api.unusualwhales.com/api/openapi) |
| `GET /api/stock/{ticker}/option-contracts` | Every listed contract with live NBBO, last price, volume, open interest, `implied_volatility` and greeks. `limit` up to 500 and `page` from 0; `date` for a past day's end of day; `expiry`. | [OpenAPI](https://api.unusualwhales.com/api/openapi) |
| `GET /api/stock/{ticker}/iv-rank` | One row a date, oldest first: `volatility`, `iv_rank_1y`, `updated_at`; `timespan` and `date`. | [OpenAPI](https://api.unusualwhales.com/api/openapi) |
| `GET /api/stock/{ticker}/options-volume` | Up to 500 daily rows (`limit`; no `date`; order unstated) of `call_volume`, `put_volume`, `call_open_interest`, `put_open_interest`, integers; `SPX` and `SPXW` are kept apart. | [OpenAPI](https://api.unusualwhales.com/api/openapi) |
| `GET /api/stock/{ticker}/stock-state` | The latest session state; Taji reads its `close` as the underlying's spot. | [OpenAPI](https://api.unusualwhales.com/api/openapi) |
| `GET /api/stock/{ticker}/ohlc/1d` | Daily candles, one row per session part (`ov`, `pr`, `r`, `po`); Taji reads the `r` row of the day asked as that day's spot. | [OpenAPI](https://api.unusualwhales.com/api/openapi) |

**Spot is partial.** An index's quote and OHLC answer 422, and its prices are `null` with `missing_periscope` unless the account is Cboe-approved ([conventions](https://api.unusualwhales.com/docs/conventions.md), fetched 2026-12-11). A chain read therefore asks the spot, and a 422 or a null `close` leaves the chain without one.

**Numbers and times.** Prices, IV, greeks and premiums are decimal strings or, on some routes, JSON numbers, any may be null; counts are integers. Times are UTC in `YYYY-MM-DD HH:MM:SS UTC` or ISO 8601; `date` is a New York trading date.

**Limits.** No per-minute cap. UW holds requests in flight per account across tokens: 3 on API Basic and Advanced, 5 on Startup; over it a 429 `concurrent_limit_exceeded` whose rejected request does not count. A capped plan's cap is a 429 `daily_request_limit_hit` until the 8 PM New York reset ([conventions](https://api.unusualwhales.com/docs/conventions.md), fetched 2026-12-11). Capped tokens' responses carry `x-uw-token-req-limit` and `x-uw-daily-req-count`, never on a 429. A 429 documents no `Retry-After`; a 503 on the exposure routes does. Error bodies: 401 and 403 `{code, reason, message, ...}`, 422 `{msg, path, query, url}`, a history 400 `{error: {code, message}}`, a 500 plain text.

**Terms.** The self-serve API is for personal, non-professional use; sharing the token or any data, derived data included, is redistribution; on termination you "delete any stored or cached Data" ([API terms](https://unusualwhales.com/api-terms-of-service), [terms](https://unusualwhales.com/terms), fetched 2026-12-11). The conventions page says you may keep data after cancelling; the terms control. The [README](README.md#terms) holds them.

**What Taji does not use, and why.** `UW-CLIENT-API-ID` (see Auth). `x-uw-req-per-minute-*`, deprecated and removed after 2026-12-31. `iv_rank_1y`: the kernel derives rank and percentile ([0001](../../docs/decisions/0001-kernel-computes.md)). The other `option-contracts` filters and the per-trade fields of a print beyond what `OptionPrint` holds.

### Offered, not read

What Taji reads, down to each field it fills, is [`docs/reference/coverage/unusual-whales.md`](../../docs/reference/coverage/unusual-whales.md). What UW serves past that, all fetched 2026-12-11 from the [OpenAPI document](https://api.unusualwhales.com/api/openapi) and the [docs](https://api.unusualwhales.com/docs) unless a row names another page:

| Offered | Endpoint | Plan | Why not read |
|---|---|---|---|
| The socket's other channels: prices, quotes, greeks, flow alerts, GEX, news, market tide, net flow and more | `wss://api.unusualwhales.com/socket?token=…`, [websocket](https://api.unusualwhales.com/docs/websocket.md) | Advanced and above | Only `option_trades:<ROOT>` is read; no platform product streams the others |
| Dark pool prints, recent and per ticker, and per-ticker price levels | `GET /api/darkpool/recent`, `/api/darkpool/{ticker}`, `/{ticker}/price-levels` | Basic and above | Only prints of $100,000 or more on Nasdaq TRF; a partial `trades` tape would answer a full-tape read wrong |
| Lit-venue flow | `GET /api/lit-flow/recent`, `/api/lit-flow/{ticker}` | Basic and above | No platform product reads it as a partial tape |
| OHLC candles, 1 minute to 1 week; the latest quote and NBBO | `GET /api/stock/{ticker}/ohlc/{candle_size}`, `/quote` | Basic and above | Bars and quotes are served by Massive, Databento and the others; an index's answer 422, and a candle just closed can still be revised. Only the `1d` regular-session close is read, as a chain's spot |
| UW's own GEX, greek exposure, spot exposures, GEX levels, max pain, greek flow | `GET /api/stock/{ticker}/greek-exposure`, `/spot-exposures`, `/gex-levels`, `/greek-flow`, max pain | Basic and above (not Starter) | The kernel computes exposure from the chain ([0001](../../docs/decisions/0001-kernel-computes.md)) |
| Flow alerts, net premium and per-strike or per-expiry flow, market tide | `GET /api/option-trades/flow-alerts`, `/api/stock/{ticker}/net-prem-ticks`, `/flow-per-strike`, `/flow-per-expiry`, `/api/market/market-tide` | Basic and above | UW's own rule-based aggregations of the tape; the kernel classes sides and computes premium |
| Per-contract history and intraday, volume profile, flow | `GET /api/option-contract/{id}/historic`, `/intraday`, `/volume-profile`, `/flow` | Basic and above | No platform product asks per contract |
| Open-interest by strike and expiry, term structure, interpolated IV, realized volatility, volatility stats | `GET /api/stock/{ticker}/oi-per-strike`, `/oi-per-expiry`, `/volatility/*`, `/interpolated-iv` | Basic and above | No platform product reads them; `options-volume` is read for the equity `statistics` totals |
| Earnings, calendars, news, insiders, congress trades, short interest, institutions, screener, FDA and economic calendars, seasonality | `/api/earnings/*`, `/api/news/headlines`, `/api/insider/*`, `/api/congress/*`, `/api/shorts/*`, `/api/institution/*`, `/api/screener/*`, `/api/market/economic-calendar` | by route; some Advanced-tier groups | Other providers serve each platform product they would fill (EDGAR, Yahoo, Massive); UW's rows are not read |
| Advanced-tier groups: company fundamentals, commodities, economy, forex, digital currencies, market movers, IPO calendar, analytics | `/api/companies/*`, `/api/commodities/*`, `/api/economy/*`, `/api/forex/*`, `/api/market/movers`, `/api/analytics/*` | API Advanced, Startup, Enterprise | No Taji product reads them |
| A day's whole option tape as a zip, since 2022-01-01 within the plan's lookback | `GET /api/option-trades/full-tape/{date}` | plan lookback | A file download, not JSON, and a bulk copy Taji's no-storage rule forbids |
| Kafka feed of all trade reports, 72-hour retention | [kafka](https://api.unusualwhales.com/docs/kafka.md) | Startup + Kafka | A separate protobuf transport on a $3,000 plan |
| Historical option trades as Parquet | Data Shop ([pricing](https://unusualwhales.com/public-api)) | $250 a month, sold apart | A purchase outside the API |

## Code map

| File | What it owns | Read first |
|---|---|---|
| `plugins/unusual-whales/taji-plugin.toml` | The manifest: id, the one `[[sources]]`, the `unusual-whales` link form with its steps, `risk` and the token field. | `[[link]]` |
| `plugins/unusual-whales/src/lib.rs` | `Plugin`; the HTTP `Client` (tape, contracts, IV, daily totals, spot, token check); `UwError` and the status mapping; the per-login `Budget` table, its folding of the cap headers, and `rate_limits`; `scrub`, which masks a UUID-shaped run in an error. | `Client::once` |
| `plugins/unusual-whales/src/source.rs` | `UnusualWhales`, the `Source` the hub seats; `READS`, `FILLS` and `FACTS`; `answer`, which turns an ask into the three bodies, `iv_rows` and `volume_rows`; the weekly-root table; `open_ticks` and `relay`, which turn the socket's frames into live prints. | `answer` |
| `plugins/unusual-whales/src/live.rs` | `UwStream`, the login's one socket: dial, joins, acks, ping, redial and the channels held. | `session` |
| `plugins/unusual-whales/src/offer.rs` | `OFFER`: what `data/coverage` lists UW as offering by class. | `offered` |
| `plugins/unusual-whales/tests/egress.rs` | The bytes UW is sent, a redirect left unfollowed, and a refused send to an ungranted host. | `rest` |
| `plugins/unusual-whales/tests/egress/rest.txt` | The golden of every request `rest` sends. | none |
| `plugins/unusual-whales/tests/live.rs` | The live suite against your token, one `CELL` per product. | `option_flow` |
| `plugins/unusual-whales/ui/mark.svg` | The mark Connections draws. | none |

## How it plugs into Taji

**Composition.** `taji-open` adds `taji_unusual_whales::Plugin` (`engine/crates/taji-open/src/lib.rs`), whose `build` registers `source::UnusualWhales` as the hub provider `unusual-whales`. Its only Taji dependency is `taji-plugin`, with its `vendor` feature ([0003](../../docs/decisions/0003-plugin-on-sdk-alone.md)).

**Traits.** `UnusualWhales` implements the SDK's `Source`: `facts`, `seat`, `probe`, `history`, `hosts`, `check`, `read`, `rate_limits` and `open_ticks`. `history` refuses `unusual-whales serves no bars`; it implements no `LiveStream`, no `VenueReads`, `ExecutionOps` or `ReconcileOps`.

**`FACTS`** (`source.rs`):

- `seat: Seat::Key { anew: false }`: seated on its own token, sealed under `unusual-whales`.
- `reads`: `(Option, OptionFlow, History)`, `(Option, OptionFlow, Live)`, `(Option, Chains, History)` and `(Equity, Statistics, History)`; `fills` names each cell's columns (`statistics`: `iv`, `call_volume`, `put_volume`, `call_oi`, `put_oi`, each on the row's `price`).
- `permits: IN_FLIGHT` (3): the hub's gate holds the requests UW holds in flight per account on Basic and Advanced, so the gate, not a rate, is the bound.
- `stores_none: true`: no answer is pulled into the hub's store, because the terms say to delete stored data on termination and Taji cannot see one end.
- `rows`: reads a `statistics` body back as its rows, each naming its `stat`.
- `offer: Some(&OFFER)`. There is no `VenueFacts`: UW is no venue.

**Link form.** The manifest's one form, `unusual-whales` (`kind = "fields"`), takes one secret field, `key`, labelled "API token"; its steps are the manifest's ([`taji-plugin.toml`](taji-plugin.toml)). The form posts to `POST /verb/link/data/link` with `provider: unusual-whales`.

**Ranking.** `engine/crates/taji-open/ties/src/lib.rs` ranks UW after Massive for `statistics`, and for `option_flow` as Massive, Databento, then UW. Its `stream` row (1) puts it after Databento and Massive.

| Taji surface | Vendor call | Made in |
|---|---|---|
| `GET /get/option_flow` | `option-trades?ticker_symbol=<root>&limit=500&older_than=<cursor>`, one root, or two for an index | `Client::tape` (`lib.rs`), asked by `answer` |
| `GET /get/option_flow?hold=`, a `/ws/market` `option_flow` stream | `socket?token=<token>`, then a join of `option_trades:<root>`, one root, or two for an index, on the login's one socket | `UwStream` (`live.rs`), joined by `open_ticks` |
| `GET /get/chains` | `stock/<root>/option-contracts?limit=500&page=<n>[&date=<d>][&expiry=<e>]`, one root, or two for an index; then the spot | `Client::contracts`, `Client::spot` |
| The chain's spot, now | `stock/<T>/stock-state`, its `close` | `Client::spot` |
| The chain's spot, a past day | `stock/<T>/ohlc/1d?end_date=<d>&limit=5`, the `r` row of `<d>` | `Client::spot` |
| `GET /get/statistics`, equity `iv` | `stock/<T>/iv-rank?timespan=1y[&date=<d>]` | `Client::iv_rank` |
| `GET /get/statistics`, equity `call_volume`, `put_volume`, `call_oi`, `put_oi` | `stock/<T>/options-volume?limit=500`, rows kept by their `date` inside the span | `Client::options_volume`, `volume_rows` |
| `POST /verb/link/data/link`, the token check before sealing | `stock/SPY/option-contracts?limit=1`, one request on any plan | `Source::check`, within `CHECK_TIMEOUT` (5 s) |
| `GET /read/link/rate_limits`, scope `requests`, draws `option_flow`, `chains`, `statistics` | none | `rate_limits` (`lib.rs`) |
| `GET /read/data/coverage`, its entries; [coverage page](../../docs/reference/coverage/unusual-whales.md) | none | `OFFER`, `FACTS` |
| `GET /read/link/forms`, the `unusual-whales` form | none | `taji-plugin.toml` |

The route rows that own each answer's full shape are in the `//!` header of `engine/crates/taji/src/wire/mod.rs`.

**One read, wire to vendor and back.** `GET /get/chains?symbols=equity:SPY`:

1. The wire builds the `Get`; the hub finds `unusual-whales` among the providers that read an `option` `chains` ask and calls `Source::read`.
2. `UnusualWhales::read` takes the seated client, or answers `NoStoredCredentials` while none is seated, and runs `answer` through `Cx::call`, the provider's gate of 3.
3. `answer` names the roots (`SPY` alone; `SPX` adds `SPXW`) and, for a window in the past, a New York `date`. For each root `Client::contracts` pages from 0 while a page holds 500 rows.
4. `Client::spot` asks `stock-state` for the `close` (a past day: `ohlc/1d`). A 422 or a null close is no spot; any other error fails the read.
5. Every request goes through `Client::once`: one charge on the login's budget, refused unsent as `RateLimited` while held; the bearer header carries the login's marker, which `Login::send` swaps for the token toward the granted host `api.unusualwhales.com` alone.
6. `chain_row` parses each `option_symbol` (OSI: root, `yymmdd`, `C` or `P`, strike × 1000) into a `ChainRow`, deduping by contract, and `chain::chain_body` windows the rows by the ask's words and attaches the spot.

An option-flow read is the same path with `Client::tape`: newest first from `min(to, now)`, each page's oldest `executed_at` the next `older_than`, stopping at a print older than `from`, a short page or 40 pages. `flow_rows` drops `canceled` prints and dedupes by `id`.

A live read joins each root on the login's one socket (`UwStream::subscribe`; the first subscription dials it, through `Login::dial_deflate` with a `taji/<version>` `User-Agent`). `relay` sends each print once by `id` across both roots, as an `OptionPrint` (`trade_code` split on `,`, `ts_event` `executed_at`, `ts_init` its receipt), and the hub's hold classes it. A 401 or 403 on the upgrade is `PlanRefused` naming the Advanced plan, a refused join that channel's `PlanRefused` in UW's words, and a 400 `Lapsed`.

UW takes no orders and sends no messages, so there is no order path.

## Why it is built this way

- **A concurrency gate, not a rate.** UW documents no per-minute cap, only requests in flight per account, so `permits` is 3 and the budget is unbounded until a response names a cap: it counts every request for the `requests` scope and is the place a 429 hold lands. A capped token's `x-uw-token-req-limit` and `x-uw-daily-req-count`, where both come, set its quota (a day's window) and what remains until the next 8 PM New York, so a spent plan is refused unsent; Starter's monthly window has no visible anchor and is paced as daily.
- **A 429 is never resent.** `concurrent_limit_exceeded` and any other 429 hold the budget 1 s, since no `Retry-After` is documented; `daily_request_limit_hit` holds until the next 8 PM New York, the reset the conventions page states. Calls in the hold are refused unsent as `RateLimited`.
- **5xx, timeouts and failed connects are resent up to five times, each re-admitted;** a 503 that names `Retry-After` is not, because UW documents it only on routes Taji does not call, where it means retry later.
- **Nothing stored.** The terms say to delete stored or cached data on termination, which Taji cannot see, so `stores_none` keeps every answer out of the hub's store and each read asks UW again. Every answer goes through `read`, never a raw path.
- **The token never leaves the egress table.** The client holds a `Login`, puts its marker in the bearer header and lets `Login::send` substitute the token toward the granted host. `send`'s errors carry no URL, `Debug` for `Client` prints only the base, and `scrub` masks a UUID-shaped run in UW's error text, since the client holds no token to match against ([0005](../../docs/decisions/0005-no-key-reaches-a-client.md)).
- **Plan refusals and "none here" are different answers.** A 403 plan code is `PlanRefused`, learned per route; a 400 `historical_data_not_supported` and a 422 are `NoSource`, so the hub asks the next provider that serves the cell (Massive or Databento for a past tape).
- **Both roots for an index.** UW stores `SPXW`, `NDXP`, `RUTW` and `VIXW` apart from their index on `options-volume`; the tape and contracts routes are unconfirmed, so both roots are asked and merged by contract or print `id`, which is correct whether or not the root already holds the weeklies.
- **IV, not UW's rank; totals, not ratios.** `statistics` carries `iv` and the four volume and open-interest totals, each stamped at the date's UTC midnight, knowable once its New York day has ended (open interest restates the next morning and is served as given); the kernel derives rank, percentile and the put/call ratios ([0001](../../docs/decisions/0001-kernel-computes.md)).
- **A spot, where UW has one.** GEX needs the underlying's price; the chain's body carries it so the exposure the kernel computes has it without a second provider. Where UW holds none, the chain goes without and the kernel's other sources fill it.
- **Through the hub as platform products, never a UW route.** No client sees a UW shape; a second provider fills the same cells ([0004](../../docs/decisions/0004-capabilities-through-the-hub.md)).
- **A fresh client at each seat,** so a relinked token is the one read. The socket is kept while the login is the same, since UW supports one machine a token; a relink ends it, its consumers `Lapsed`.
- **Deflate through the egress.** tungstenite 0.30 cannot read a compressed frame, so the socket dials `Login::dial_deflate` (on `yawc`), which keeps the token a marker the egress swaps in the query.
- **Silence is checked, not trusted.** A quiet channel sends nothing, so 30 s without a frame sends a ping, and 10 s more redials; a redial waits 5 s doubling to 60 s with up to 10% jitter (UW's examples' figures).

## Constraints and limits

- **Concurrency.** The gate holds 3 calls; a fourth waits in the hub, so UW's 429 `concurrent_limit_exceeded` is the exception, from another client on the account.
- **Statistics.** One read is two requests, `iv-rank` and `options-volume`; `options-volume` takes no `date`, so a past ask reads up to 500 days and keeps those in span. An index has none: UW holds `SPX` and `SPXW` volume apart and no sum is built.
- **Budget.** One per login, shared by every client on it, never waiting and never retrying; a held budget refuses unsent.
- **Tape.** At most 40 pages of 500 a root, then the answer carries `clamped: true`. A cursor before the latest trading day is `NoSource`. A wire `option_flow` read spans an hour at most.
- **Live tape.** No replay or resume: prints during a drop are lost, and each held hold is told `Shut` until the next print. The socket states no cancel, so a print canceled later stays. One machine a token: a second machine on the same token drops connections. A channel no consumer holds is forgotten here, but its frames keep coming until the socket closes. The handshake offers permessage-deflate, which UW requires from 2026-12-20; whether UW accepts this offer is unproven until a live Advanced-token run.
- **Chains.** Every page is read; a chain of a busy underlying is many requests, each on the account's 3 in flight.
- **Dates.** `date` is passed only for a past day, in New York time; the present names none. UW's open interest restates the next morning.
- **Timeout.** Each GET is bounded at 15 s; a token check at 5 s.
- **Symbology.** UW takes the bare root; `$SPX` loses its `$`. Contracts are parsed from OSI `option_symbol`; a row that does not parse is dropped.
- **Entitlements.** `probe` returns an empty `Plan`: a token grants routes, not classes, and a refused route is learned off its 403. The plan's numbers are in the README's [Transport and limits](README.md#transport-and-limits).

## Examples

No capture yet. Nothing here has run against UW: a live run of `plugins/unusual-whales/tests/live.rs` with `UNUSUAL_WHALES_KEY` set, one test per product, would be the first, and its answers would be the real exchanges this section needs, ids masked. What Taji sends is held offline by `plugins/unusual-whales/tests/egress/rest.txt`, recorded against a loopback upstream with a synthetic token.

## Testing

| What | Command | Needs |
|---|---|---|
| Client, mapping and source, offline | `cargo test -p taji-unusual-whales` | nothing; runs the `src/` tests over a mock UW and `tests/egress.rs` |
| Re-record the egress golden after a deliberate request change | `EGRESS_RECORD=1 cargo test -p taji-unusual-whales --test egress rest` | nothing |
| Live suite | `cargo test -p taji-unusual-whales --test live -- --ignored --test-threads=1` | `UNUSUAL_WHALES_KEY` for `option_flow`, `chains` and `statistics` (SKIP without it); `check` reaches UW with a made-up token and needs none |

`spx_option_contracts_name_their_roots` (ignored, key needed) prints which OSI roots `option-contracts` for `SPX` lists, settling whether the second root is redundant there.

UW has no paper or sandbox: every live call reads production and spends your plan's requests. Nothing here places an order.

## References

- API docs: https://api.unusualwhales.com/docs (fetched 2026-12-11)
- OpenAPI document: https://api.unusualwhales.com/api/openapi (fetched 2026-12-11)
- Conventions: https://api.unusualwhales.com/docs/conventions.md (fetched 2026-12-11)
- Errors: https://api.unusualwhales.com/docs/errors.md (fetched 2026-12-11)
- WebSocket: https://api.unusualwhales.com/docs/websocket.md (fetched 2026-12-11)
- Kafka: https://api.unusualwhales.com/docs/kafka.md (fetched 2026-12-11)
- Plans: https://unusualwhales.com/public-api (fetched 2026-12-11)
- Agent skill file: https://unusualwhales.com/skill.md (fetched 2026-12-11)
- API terms acknowledgement: https://unusualwhales.com/api-terms-of-service (fetched 2026-12-11)
- Terms: https://unusualwhales.com/terms (fetched 2026-12-11)
