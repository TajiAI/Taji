# Financial Modeling Prep: how it works

Financial Modeling Prep (FMP) is a market-data vendor served over a key-authenticated REST API at `financialmodelingprep.com`. Taji takes a stock's daily bars on three price bases and its last-price quote from it. The crate `taji-fmp` (`plugins/fmp/`) is a compiled-in data source: one HTTP client, one `Source`, no stream, no orders.

## The vendor

**Host.** One production host, `https://financialmodelingprep.com`, every route under `/stable/` ([docs](https://site.financialmodelingprep.com/developer/docs/stable), read 2026-12-22). There is no sandbox: every call reads production.

**Auth.** One static key from the [dashboard](https://site.financialmodelingprep.com/developer/docs/dashboard), sent in the `apikey` header. FMP also takes it in the query, which Taji never uses.

**Plans.** They are on the [pricing page](https://site.financialmodelingprep.com/developer/docs/pricing). A plan gates routes, and on a route it has, symbols, periods and limits. FMP says so request by request, as a 402 in plain text (measured 2026-12-22): `Restricted Endpoint: …` for a route, `Premium Query Parameter: …` for a value. Basic, the free plan, answers 250 requests a day.

**API families Taji calls.** Each answers a JSON array, `[]` meaning none (shapes measured 2026-12-22, `batch-quote`'s assumed):

| Endpoint | What it answers |
|---|---|
| `GET /stable/quote?symbol=` | One row: the last regular `price` and its `timestamp` (Unix seconds), the day's `open`, `dayHigh`, `dayLow` and `volume`, `previousClose`, `change`, `changePercentage`. No bid or ask |
| `GET /stable/batch-quote?symbols=A,B` | Taken to be `quote`'s row, one a symbol. Off Basic |
| `GET /stable/historical-price-eod/full` | Daily rows adjusted for splits and spin-offs: `open`, `high`, `low`, `close`, `volume`, `vwap` |
| `GET /stable/historical-price-eod/non-split-adjusted` | Daily rows as traded: `adjOpen`, `adjHigh`, `adjLow`, `adjClose`, `volume` |
| `GET /stable/historical-price-eod/dividend-adjusted` | The same names, adjusted for dividends too |

The three daily routes take `symbol`, `from` and `to` (dates, both inclusive), and answer newest first, at most 5,000 rows.

**What Taji does not use, and why.** A daily row's `vwap` is the mean of its four prices, not a traded average. A quote's `priceAvg50`, `priceAvg200`, `yearHigh`, `yearLow` and `marketCap` have no column on a quote.

### Offered, not read

What Taji reads, down to each field it fills, is [`docs/reference/coverage/fmp.md`](../../docs/reference/coverage/fmp.md). What FMP's [docs](https://site.financialmodelingprep.com/developer/docs/stable) offer past that, read 2026-12-22:

| Offered | Why not read |
|---|---|
| Stocks: news, earnings, fundamentals, corporate actions, IPOs, a screener, filings, insider trades, holdings, political trades, executive pay | Not built yet |
| Index, crypto and forex bars and quotes | Not built yet |
| Live quotes and trades over a WebSocket | Not built yet |
| Commodity prices | Continuous symbols only: none names a dated contract |
| Bulk CSV files | A whole market's file, where a Taji ask names its symbols |
| ESG scores, discounted cash flows | No Taji product holds them |
| FMP's own technical indicators | The kernel computes indicators from bars ([0001](../../docs/decisions/0001-kernel-computes.md)) |

## Code map

| File | What it owns | Read first |
|---|---|---|
| `plugins/fmp/taji-plugin.toml` | The manifest: id, the one `[[sources]]`, the `fmp` link form with its steps and the key field. | `[[link]]` |
| `plugins/fmp/ui/mark.svg` | The drawn mark on its Connections card. | none |
| `plugins/fmp/src/lib.rs` | `Plugin`; the HTTP `Client` (quote, quote list, daily bars, key check) and its `HistoricalData`; `FmpError` and the status mapping; the routes a plan lacks; the per-login `Budget` table and `rate_limits`; `parse_bars`; `spell`; `scrub`, which masks a key-shaped run in an error. | `Client::get` |
| `plugins/fmp/src/source.rs` | `Fmp`, the `Source` the hub seats; `READS`, `FILLS`, `CAP` and `FACTS`; the quote and forming-day mappers. | `quotes` |
| `plugins/fmp/src/offer.rs` | `OFFER`: what `data/coverage` lists FMP as offering by class. | `offered` |
| `plugins/fmp/src/tests.rs`, `plugins/fmp/src/source/tests.rs` | The offline tests of each, over a mock FMP. | none |
| `plugins/fmp/tests/egress.rs` | The bytes FMP is sent, a redirect left unfollowed, and a refused send to an ungranted host. | `rest` |
| `plugins/fmp/tests/egress/rest.txt` | The golden of every request `rest` sends. | none |
| `plugins/fmp/tests/live.rs` | The live suite against your key, one `CELL` per read. | `quote` |

## How it plugs into Taji

**Composition.** `taji_fmp::Plugin`'s `build` registers `source::Fmp` as the hub provider `fmp`. Its only Taji dependency is `taji-plugin`, with its `vendor` feature ([0003](../../docs/decisions/0003-plugin-on-sdk-alone.md)).

**Traits.** `Fmp` implements the SDK's `Source`: `facts`, `seat`, `probe`, `error`, `hosts`, `check`, `quote`, `quotes_now`, `forming_day`, `rate_limits`, and `read`, which answers `NoSource`. `Client` implements `HistoricalData`, and each seat files a new one as its `history`.

**`FACTS`** (`source.rs`):

- `seat: Seat::Key { anew: false }`: seated on its own key, sealed under `fmp`.
- `reads`: `(Equity, Bars, History)` and `(Equity, Quotes, Now)`; `fills` names a quote's `last`, `volume`, `prev_close`, `change` and `change_pct`, and no optional column of a bar.
- `quote_batch: 100`: the hub cuts a quote list there.
- `bars: Some(("fmp.bars.v1", …))`: a pull is stored as FMP sent it and parsed by `parse_bars`.
- `bars_cap`: daily bars on `SplitSpinoff`, `Raw` and `SplitDividendSpinoff`, no measured depth, `forms_day`.
- `offer: Some(&OFFER)`. There is no `VenueFacts`: FMP is no venue.

**Link form.** The manifest's one form, `fmp` (`kind = "fields"`), takes one secret field, `key`; its steps are the manifest's ([`taji-plugin.toml`](taji-plugin.toml)).

| Taji surface | Vendor call | Made in |
|---|---|---|
| `GET /get/bars`, daily | `historical-price-eod/{full,non-split-adjusted,dividend-adjusted}?symbol=<S>&from=<d>&to=<d>` | `Client::bars_raw` (`lib.rs`) |
| The forming daily bar | `quote?symbol=<S>` | `Fmp::forming_day` (`source.rs`) |
| `GET /get/quotes`, one symbol | `quote?symbol=<S>` | `Client::quote`, asked by `quotes` |
| `GET /get/quotes`, more | `batch-quote?symbols=<S>,<S>` | `Client::quotes`, asked by `quotes` |
| `POST /verb/link/data/link`, the key check before sealing | `quote?symbol=AAPL` | `Source::check`, within `CHECK_TIMEOUT` (5 s) |
| `GET /read/link/rate_limits`, scope `requests`, draws `bars`, `quotes` | none | `rate_limits` (`lib.rs`) |

**One read, wire to vendor and back.** `GET /get/bars` of `equity:BRK.B`, daily:

1. The hub finds `fmp` among the providers of equity daily bars and asks the seat's client for `get_bars_session_raw` over the missing piece, through the provider's gate.
2. `Client::daily_raw` refuses another class, timeframe or session unsent, and `spell` makes the symbol `BRK-B`.
3. `Client::bars_raw` picks the basis's route and asks the dates whose UTC midnight is inside `[from, to)`. While a page holds 5,000 rows it asks again, `to` the day before the page's oldest date.
4. Every request goes through `Client::get`: refused unsent where the plan was said to lack the route, else one charge on the login's budget an attempt. The `apikey` header carries the login's marker, which `Login::send` swaps for the key toward the granted host alone.
5. The hub stores the pages and `parse_bars` reads them: ascending, clipped to the span, each volume a whole count.

FMP takes no orders and sends no messages, so there is no order path.

## Why it is built this way

- **No plan is named in code.** FMP says what a plan lacks per request, so Taji asks and reads the refusal; a new plan or a moved route needs no change here. `probe` answers an empty `Plan`.
- **A 402 is read by its shape.** `PlanRefused` makes the hub pass over FMP for a whole class and product, so only a route off the plan raises it. A symbol, period or limit off the plan is `NoSource`, which passes on that ask alone.
- **A route off the plan is asked once a seat.** The client remembers it with FMP's words, so a refused read costs Basic one request, not one an ask. Each seat builds a new client, so a relink on a better plan asks again.
- **A refused quote list is `NoSource`, never a fan-out.** One symbol is still served on `quote`, so `PlanRefused` would take that away; a request a symbol would spend Basic's day on a watchlist.
- **An unlimited budget until a 429.** No answer names the cap. A 429 holds the login 60 s, the paid plans' window, or its `Retry-After`, a day at most.
- **No VWAP.** A mean of four prices served as `vwap` would be a wrong figure.
- **The key never leaves the egress table.** The client holds a `Login` and puts its marker in the header. `Debug` for `Client` prints only the base, and `scrub` masks a run of exactly 32 letters and digits, a key's form, in FMP's words before they are cut short ([0005](../../docs/decisions/0005-no-key-reaches-a-client.md)).
- **Through the hub as platform products.** No client sees an FMP shape ([0004](../../docs/decisions/0004-capabilities-through-the-hub.md)).

## Constraints and limits

- **Classes.** Stocks alone: `spell` answers none for any other item.
- **Bars.** Daily and regular session only. A page rate limited after one has landed answers the part that did, as `RateLimitedPart`.
- **Forming day.** `None` where the quote's `timestamp` falls on another UTC day than the session's open: before the open it is still the last session's.
- **Budget.** One per login, shared by every client on it, never waiting; a held budget refuses unsent.
- **Timeout.** Each GET is bounded at 15 s; a key check at 5 s.
- The numbers FMP holds Taji to are in the README's [Transport and limits](README.md#transport-and-limits).

## Examples

No capture yet. A run of `plugins/fmp/tests/live.rs` with `FMP_API_KEY` set makes the real exchanges this section needs. What Taji sends is held offline by `plugins/fmp/tests/egress/rest.txt`, recorded against a loopback upstream with a synthetic key.

## Testing

| What | Command | Needs |
|---|---|---|
| Client, mapping and source, offline | `cargo test -p taji-fmp` | nothing; runs the `src/` tests over a mock FMP and `tests/egress.rs` |
| Re-record the egress golden after a deliberate request change | `EGRESS_RECORD=1 cargo test -p taji-fmp --test egress rest` | nothing |
| Live suite | `cargo test -p taji-fmp --test live -- --ignored --test-threads=1` | `FMP_API_KEY` (SKIP without it; a read the plan lacks prints `SKIP plan`); `check` reaches FMP with a made-up key and needs none |

Every live call reads production and spends your plan's requests.

## References

- API docs: https://site.financialmodelingprep.com/developer/docs/stable (read 2026-12-22)
- Plans: https://site.financialmodelingprep.com/developer/docs/pricing
- Dashboard: https://site.financialmodelingprep.com/developer/docs/dashboard
