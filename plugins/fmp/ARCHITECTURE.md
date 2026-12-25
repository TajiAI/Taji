# Financial Modeling Prep: how it works

Financial Modeling Prep (FMP) is a market-data vendor served over a key-authenticated REST API and WebSockets at `financialmodelingprep.com`. Taji takes prices of stocks, indexes, crypto and forex from it, live ones of all but indexes, and of a stock or of the whole US market its statements, analyst targets, earnings, corporate actions, news, screens and disclosures; of a stock alone its analysts' estimates and rating changes and its earnings calls, and of a fund its holdings; it also takes the IPO and economic calendars. The crate `taji-fmp` (`plugins/fmp/`) is a compiled-in data source: one HTTP client, a socket a class, one `Source`, no orders.

## The vendor

**Hosts.** The API is `https://financialmodelingprep.com`, every route under `/stable/` ([docs](https://site.financialmodelingprep.com/developer/docs/stable), read 2026-12-22). There is no sandbox: every call reads production.

Live prices are on three sockets: `wss://websockets.financialmodelingprep.com` for stocks, `wss://crypto.…` and `wss://forex.…`.

**Auth.** One static key from the [dashboard](https://site.financialmodelingprep.com/developer/docs/dashboard), sent in the `apikey` header, and on a socket in its first frame, `login`. FMP also takes it in the query, which Taji never uses.

**Plans.** They are on the [pricing page](https://site.financialmodelingprep.com/developer/docs/pricing). A plan gates routes, and on a route it has, symbols, periods and limits. FMP says so request by request, as a 402 in plain text (measured 2026-12-22): `Restricted Endpoint: …` for a route, `Premium Query Parameter: …` for a value. Basic, the free plan, answers 250 requests a day.

**API families Taji calls.** Each answers a JSON array, `[]` meaning none (shapes measured 2026-12-22, `batch-quote`'s assumed). All are under `/stable/`:

| Routes | What they answer |
|---|---|
| `quote?symbol=` | One row: the last regular `price` and its `timestamp` (Unix seconds), the day's `open`, `dayHigh`, `dayLow` and `volume`, `previousClose`, `change`, `changePercentage`. No bid or ask |
| `batch-quote?symbols=A,B` | Taken to be `quote`'s row, one a symbol. Off Basic |
| `historical-price-eod/{full,non-split-adjusted,dividend-adjusted}` | Daily rows on each price basis, newest first, `from` and `to` inclusive, 5,000 at most |
| `historical-chart/{1min,5min,30min}` | Regular-session bars of a stock or an index, stamped on New York's clock; `nonadjusted=true` is as traded |
| `search-symbol`, `search-name`, `profile` | A text search's listings; a stock's listing, company and day figures |
| `income-statement`, `balance-sheet-statement`, `cash-flow-statement` | A filing's figures a row, `period=annual` or `quarter`, with `acceptedDate` |
| `shares-float`, `price-target-consensus`, `grades-consensus` | One row as it stands |
| `earnings`, `dividends`, `splits`, and each one's `-calendar` | A stock's newest events by `limit`; the market's by `from` and `to` |
| `ipos-calendar`, `economic-calendar` | The market's offerings; every country's releases |
| `news/stock`, `news/press-releases`, `news/stock-latest` | Stories by symbol, and the market's latest |
| `biggest-gainers`, `biggest-losers`, `most-actives`, `company-screener` | The day's ranked lists; a stock screen on FMP's tags |
| `insider-trading/{search,latest}` | Lines of Forms 3, 4 and 5, by symbol or `reportingCik`, and the market's latest |
| `{senate,house}-trades`, `-trades-by-name`, `-latest` | Congress's disclosed trades by symbol, by last name, and the latest |
| `governance-executive-compensation` | A proxy's pay table, a row an executive and year |
| `{sp500,nasdaq,dowjones}-constituent` | An index's members as they stand, with no weight |
| `etf/holdings` | A fund's holdings as they stand, `asset`, `name` and `weightPercentage`; cash has a blank `asset` |
| `analyst-estimates` | A fiscal period's low, average and high of revenue, EPS, EBITDA, EBIT and net income, `period=annual` or `quarter`; analysts counted for the first two |
| `grades`, `grades-latest-news` | A firm's grade and the one before it: a stock's by day, the market's latest by instant |
| `price-target-news`, `price-target-latest-news` | A firm's price target, its analyst, the price then and the story |
| `earning-call-transcript-dates`, `earning-call-transcript` | A stock's calls; one call's text, each turn a line `Name: words` |

**What Taji does not use, and why.** A daily row's `vwap` is the mean of its four prices, not a traded average. A quote's `priceAvg50`, `priceAvg200`, `yearHigh`, `yearLow` and `marketCap` have no column on a quote. A statement field that is a net or a mix of lines (`longTermNetDebtIssuance`, `accruedExpenses`) states no line. `adjDividend` changes on old rows at each split; the amount as paid does not.

### Offered, not read

What Taji reads, down to each field it fills, is [`docs/reference/coverage/fmp.md`](../../docs/reference/coverage/fmp.md). What FMP's [docs](https://site.financialmodelingprep.com/developer/docs/stable) offer past that, read 2026-12-22:

| Offered | Why not read |
|---|---|
| SEC filings and 13F holdings | EDGAR serves them keyless off the filing itself |
| Extended-hours bid and ask (`aftermarket-quote`) | Not built yet |
| Crypto and forex minutes | Their clock is unmeasured |
| Treasury rates, commitment of traders, revenue by segment, sector performance | No Taji product holds them |
| Commodity prices | Continuous symbols only: none names a dated contract |
| Bulk CSV files | A whole market's file, where a Taji ask names its symbols |
| ESG scores, discounted cash flows | No Taji product holds them |
| FMP's own technical indicators | The kernel computes indicators from bars ([0001](../../docs/decisions/0001-kernel-computes.md)) |

## Code map

| File | What it owns | Read first |
|---|---|---|
| `plugins/fmp/taji-plugin.toml` | The manifest: id, the one `[[sources]]`, the `fmp` link form with its steps and the key field. | `[[link]]` |
| `plugins/fmp/ui/mark.svg` | The drawn mark on its Connections card. | none |
| `plugins/fmp/src/lib.rs` | `Plugin`; the HTTP `Client`: `get`, `limited` (a plan's `limit` learned), `paged`; `FmpError` and the status mapping; the routes a plan lacks; the per-login `Budget` table and `rate_limits`; `spell` and `stock`; `scrub`, which masks a key-shaped run in an error. | `Client::get` |
| `plugins/fmp/src/source.rs` | `Fmp`, the `Source` the hub seats; `READS`, `FILLS`, `CAP` and `FACTS`; the quote and forming-day mappers; `answer`, which sends each product to its module. | `answer` |
| `plugins/fmp/src/live.rs` | `FmpStream`, one login's socket on one host: login, subscribe and unsubscribe, ping, redial and refusal. | `connected` |
| `plugins/fmp/src/bars.rs` | The client's `HistoricalData`: each class's daily routes, the minute routes, `parse_bars`. | the `//!` header |
| `plugins/fmp/src/lookup.rs` | `search`, `instrument`, `details`. | `profile` |
| `plugins/fmp/src/statements.rs` | `fundamentals`: `LINES`, the fields each line sums, and `SNAPSHOTS`. | `rows` |
| `plugins/fmp/src/calendar.rs` | `earnings`, `corporate_actions`, `ipos`; `calendar`, a market calendar read whole. | `calendar` |
| `plugins/fmp/src/economic.rs` | The economic calendar: `HEADLINE`, FMP's names of the kernel's headline events; units and period endings. | `event` |
| `plugins/fmp/src/market.rs` | `news`; the hotlists and the screen, with its `TAGS`. | `screener` |
| `plugins/fmp/src/disclosures.rs` | `insider_trades`, `political_trades`, `executive_comp`, and an index's or a fund's `constituents`. | the `//!` header |
| `plugins/fmp/src/analysts.rs` | `estimates`, `ratings`, `transcripts`. | `actions` |
| `plugins/fmp/src/offer.rs` | `OFFER`: what `data/coverage` lists FMP as offering by class. | `offered` |
| `plugins/fmp/src/tests.rs`, `plugins/fmp/src/*/tests.rs` | The offline tests of each, over a mock FMP. | none |
| `plugins/fmp/tests/egress.rs` | The bytes FMP is sent, over HTTP and a socket, a redirect left unfollowed, and a refused send to an ungranted host. | `rest` |
| `plugins/fmp/tests/egress/*.txt` | The golden of every request each egress test sends. | none |
| `plugins/fmp/tests/live.rs` | The live suite against your key, one `CELL` per read. | `every_read_answers_or_is_off_the_plan` |

## How it plugs into Taji

**Composition.** `taji_fmp::Plugin`'s `build` registers `source::Fmp` as the hub provider `fmp`. Its only Taji dependency is `taji-plugin`, with its `vendor` feature ([0003](../../docs/decisions/0003-plugin-on-sdk-alone.md)).

**Traits.** `Fmp` implements the SDK's `Source`: `facts`, `seat`, `probe`, `error`, `hosts`, `check`, `quote`, `quotes_now`, `forming_day`, `rate_limits`, `open_ticks`, and `read`, which `answer` serves. `Client` implements `HistoricalData`, and each seat files a new one as its `history`.

**`FACTS`** (`source.rs`):

- `seat: Seat::Key { anew: false }`: seated on its own key, sealed under `fmp`.
- `reads`: bars and quotes of the four classes, live quotes and trades of all but indexes, a stock's other products, and an index's and a fund's `Constituents`; `market_wide` names those asked with no `symbols`, `unclassed` the IPO and economic calendars; `fills` names each row's optional columns.
- `quote_batch: 100`: the hub cuts a quote list there.
- `bars: Some(("fmp.bars.v1", …))`: a pull is stored as FMP sent it and parsed by `parse_bars`.
- `bars_cap`: 1m, 5m, 30m and daily, crypto and forex daily alone; `SplitSpinoff`, `Raw` and `SplitDividendSpinoff`; 5m and 30m `native`, asked at their own size; no measured depth; `forms_day`.
- `now_only`: search, listing, details, screens, estimates and IPOs, which FMP answers as they stand.
- `unranged: [News]`: an answer cut at 250 stories does not cover its span.
- `releases: Role::Calendar(HEADLINE)`: the calendar the kernel's `economic` join asks first.
- `offer: Some(&OFFER)`. There is no `VenueFacts`: FMP is no venue.

**Link form.** The manifest's one form, `fmp` (`kind = "fields"`), takes one secret field, `key`; its steps are the manifest's ([`taji-plugin.toml`](taji-plugin.toml)).

**Order among providers.** `engine/crates/taji-open/ties/src/lib.rs` writes it: FMP comes after each exchange-fed vendor and before Yahoo; EDGAR's own filings lead its copies of them. It leads `economic`, whose estimates Yahoo leaves empty, and its fundamentals come before Robinhood's, which state no balance sheet or cash flow. Its quote read states no book, so it comes after every venue's on any plan, a delayed one too (`now_last`). Its stream, which has one, comes after Alpaca's and Schwab's, before a delayed Alpaca's and before Yahoo's. Its volume leaders state no volume, so they come after Yahoo's (`HOTLISTS`, `market.rs`). A fund's holdings come after SSGA's, the issuer's own file.

| Taji surface | Vendor call | Made in |
|---|---|---|
| `GET /get/bars`, daily | `historical-price-eod/{full,non-split-adjusted,dividend-adjusted}` | `bars.rs` |
| `GET /get/bars`, 1m to 4h | `historical-chart/{1min,5min,30min}`; the kernel folds the other sizes | `bars.rs` |
| The forming daily bar | `quote` | `Fmp::forming_day` (`source.rs`) |
| `GET /get/quotes` | `quote` for one symbol, `batch-quote` for more | `quotes` (`source.rs`) |
| `/ws/market` quotes and trades | `login`, then `subscribe`, on the class's socket | `Fmp::open_ticks` (`source.rs`), `live.rs` |
| `GET /get/{search,instrument,details}` | `search-symbol`, `search-name`; `profile` | `lookup.rs` |
| `GET /get/fundamentals` | The statement of `kind`, annual then quarterly; float and analyst off their one-row routes | `statements.rs` |
| `GET /get/{earnings,corporate_actions}` | `earnings`; `dividends` and `splits`; with no `symbols`, their `-calendar` | `calendar.rs` |
| `GET /get/ipos` | `ipos-calendar` | `calendar.rs` |
| `GET /get/economic` | `economic-calendar`, the kernel joining FRED's values (`hub/sources/economic.rs`) | `economic.rs` |
| `GET /get/news` | `news/stock` and `news/press-releases`; with no `symbols`, `news/stock-latest` | `market.rs` |
| `GET /get/screener` | `biggest-gainers`, `biggest-losers`, `most-actives`, `company-screener` | `market.rs` |
| `GET /get/insider_trades` | `insider-trading/search`; with neither `symbols` nor `insider`, `/latest` | `disclosures.rs` |
| `GET /get/political_trades` | Both chambers' `-trades`, `-trades-by-name` or `-latest` | `disclosures.rs` |
| `GET /get/executive_comp` | `governance-executive-compensation` | `disclosures.rs` |
| `GET /get/constituents` | `{sp500,nasdaq,dowjones}-constituent`; of a fund, `etf/holdings` | `disclosures.rs` |
| `GET /get/estimates` | `analyst-estimates`, annual and quarterly at once, or the `period` asked | `analysts.rs` |
| `GET /get/ratings` | `grades` and `price-target-news`; with no `symbols`, `grades-latest-news` and `price-target-latest-news` | `analysts.rs` |
| `GET /get/transcripts` | `earning-call-transcript-dates`; with `call`, `earning-call-transcript` | `analysts.rs` |
| `POST /verb/link/data/link`, the key check before sealing | `quote?symbol=AAPL` | `Source::check`, within `CHECK_TIMEOUT` (5 s) |
| `GET /read/link/rate_limits`, scope `requests` | none | `rate_limits` (`lib.rs`) |

**One read, wire to vendor and back.** `GET /get/bars` of `equity:BRK.B`, daily:

1. The hub finds `fmp` among the providers of equity daily bars and asks the seat's client for `get_bars_session_raw` over the missing piece, through the provider's gate.
2. The client refuses a class, timeframe or session FMP lacks unsent, and `spell` makes the symbol `BRK-B`.
3. It picks the basis's route and asks the dates whose UTC midnight is inside `[from, to)`. While a page holds 5,000 rows it asks again, `to` the day before the page's oldest date.
4. Every request goes through `Client::get`: refused unsent where the plan was said to lack the route, else one charge on the login's budget an attempt. The `apikey` header carries the login's marker, which `Login::send` swaps for the key toward the granted host alone.
5. The hub stores the pages and `parse_bars` reads them: ascending, clipped to the span, each volume a whole count.

FMP takes no orders and sends no messages, so there is no order path.

## Why it is built this way

- **No plan is named in code.** FMP says what a plan lacks per request, so Taji asks and reads the refusal; a new plan or a moved route needs no change here. `probe` answers an empty `Plan`.
- **A 402 is read by its shape.** `PlanRefused` makes the hub pass over FMP for a whole class and product, so only a route off the plan raises it. A symbol, period or limit off the plan is `NoSource`, which passes on that ask alone.
- **A route of several is `NoSource` too.** Where a product is read off more than one route (statements, news, the calendars, disclosures), a refused one passes on that ask alone (`one_of`), so the routes the plan has are still served.
- **A `limit` off the plan is learned.** The refusal names the most the plan allows; the client keeps it per route and asks again at it once (`Client::limited`). No plan's number is written here.
- **A page the plan refuses ends the paging.** The rows before it stand (`Client::paged`), five pages at most: a screen of insiders is not worth a free plan's day.
- **A calendar is read whole or not at all.** FMP drops a calendar's oldest rows and those past 90 days in silence, so `calendar` asks windows the answer cannot cut.
- **A blank stays a blank.** FMP writes a missing statement figure as 0 and a zero economic print as null. The first is left out and the second left empty: a wrong figure is worse than none.
- **A disclosure is known at its day's end.** FMP states the day filed, not the time, so a row is never shown to a replay before anyone could have read it.
- **A route off the plan is asked once a seat.** The client remembers it with FMP's words, so a refused read costs Basic one request, not one an ask. Each seat builds a new client, so a relink on a better plan asks again.
- **A refused quote list is `NoSource`, never a fan-out.** One symbol is still served on `quote`, so `PlanRefused` would take that away; a request a symbol would spend Basic's day on a watchlist.
- **An unlimited budget until a 429.** No answer names the cap. A 429 holds the login 60 s, the paid plans' window, or its `Retry-After`, a day at most.
- **A socket's 401 is the plan's.** FMP answers a plan without streams and an unknown key alike. The key passed its check at link, so the refusal is final and `PlanRefused`: the hub streams from the next provider.
- **Nothing is subscribed before the login is answered.** An ask sent sooner could be dropped in silence, and the symbol would wait for good.
- **No VWAP.** A mean of four prices served as `vwap` would be a wrong figure.
- **A grade and a target are one action only where they must be.** FMP states them on two routes with no key between them. One of each by one firm on one New York day is one row; more than one of either stays apart, for a wrong pairing would invent an action.
- **A stamp's `Z` is not believed.** The rating routes stamp instants with a `Z`, and every FMP stamp measured was New York time. Read so, a row is never known early.
- **The key never leaves the egress table.** The client holds a `Login` and puts its marker in the header. `Debug` for `Client` prints only the base, and `scrub` masks a run of exactly 32 letters and digits, a key's form, in FMP's words before they are cut short ([0005](../../docs/decisions/0005-no-key-reaches-a-client.md)).
- **Through the hub as platform products.** No client sees an FMP shape ([0004](../../docs/decisions/0004-capabilities-through-the-hub.md)).

## Constraints and limits

- **Classes.** Stocks, indexes, crypto and forex: `spell` answers none for any other item, or for an index FMP lists no ticker of.
- **Bars.** Regular session only. A page rate limited after one has landed answers the part that did, as `RateLimitedPart`.
- **Forming day.** `None` where the quote's `timestamp` falls on another UTC day than the session's open: before the open it is still the last session's.
- **Budget.** One per login, shared by every client on it, never waiting; a held budget refuses unsent.
- **Timeout.** Each GET is bounded at 15 s; a key check at 5 s.
- The numbers FMP holds Taji to are in the README's [Transport and limits](README.md#transport-and-limits).

## Examples

No capture yet. A run of `plugins/fmp/tests/live.rs` with `FMP_API_KEY` set makes the real exchanges this section needs. What Taji sends is held offline by the goldens in `plugins/fmp/tests/egress/`, recorded against a loopback upstream with a synthetic key.

## Testing

| What | Command | Needs |
|---|---|---|
| Client, mapping and source, offline | `cargo test -p taji-fmp` | nothing; runs the `src/` tests over a mock FMP and `tests/egress.rs` |
| Re-record the egress golden after a deliberate request change | `EGRESS_RECORD=1 cargo test -p taji-fmp --test egress <name>` | nothing |
| Live suite | `cargo test -p taji-fmp --test live -- --ignored --test-threads=1` | `FMP_API_KEY` (SKIP without it; a read the plan lacks prints `SKIP plan`); `check` reaches FMP with a made-up key and needs none |

Every live call reads production and spends your plan's requests.

## References

- API docs: https://site.financialmodelingprep.com/developer/docs/stable (read 2026-12-22)
- Plans: https://site.financialmodelingprep.com/developer/docs/pricing
- Dashboard: https://site.financialmodelingprep.com/developer/docs/dashboard
