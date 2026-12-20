# Robinhood: how it works

Robinhood's Agentic Trading gives an AI agent its own funded brokerage account and one hosted MCP endpoint, `https://agent.robinhood.com/mcp/trading`. Taji signs in to that endpoint as an OAuth public client and uses it for two things. It trades the account: equity, option (1 to 4 legs) and crypto orders, an equity OCO, and option exercise. It also reads Robinhood's market data; what Taji reads, down to each field, is [the coverage page](../../docs/reference/coverage/robinhood-agentic.md). The plugin is one Rust crate, `taji-robinhood`, at `plugins/robinhood-agentic/`. It registers a data source, a venue arm and a link auth under the one id `robinhood-agentic`. Its source also owns the optional Legend window, the option `window`: Taji's own Chrome on Robinhood's Legend page, which feeds a future's quotes, trades, book and 1m bars, a crypto pair's book and 1m bars and an equity's book off its three charts, and, off the rows of Taji's two watchlists on the account, equity, index and crypto prints and equity quotes; off its asset insights widget, an equity's news, off a chart's symbol search, a future's search listing, and the earnings call times and a pair's forex fundamentals where that widget loaded them ([The Legend window](#the-legend-window)). The helper `taji-robinhood-window` (`window-helper/`) starts that Chrome. The library crate `plugins/robinhood-reads` holds the response decoders.

## The vendor

**Hosts and environments.** Two hosts, both in `HOSTS` (`src/mcp/mod.rs`):

- `agent.robinhood.com` serves the MCP endpoint `/mcp/trading` and the client registration `/oauth/trading/register`.
- `api.robinhood.com` serves the token endpoint `/oauth2/token/`.

The consent screen is `https://robinhood.com/oauth`. There is one environment, live. Robinhood has no paper or sandbox account for agents, so every order Taji sends is real money.

**Account model.** An Agentic account is "a type of self-directed individual investing account". You open it beside a primary individual account that must be in good standing, and it counts toward Robinhood's limit of 10 self-directed accounts. The agent trades only with funds you deposit into that account. A connected agent can read all of your Robinhood accounts: account numbers, positions, balances and order history. It can place trades only in the Agentic one ([onboarding an external agent](https://robinhood.com/us/en/support/articles/onboarding-an-external-agent/), fetched 2026-12-02). In the account listing, the row an agent may trade carries `agentic_allowed: true`.

Robinhood lets agents place long equity, option and crypto orders: market (by shares or by dollars), limit, stop limit and stop market. That page says agents cannot place multi-leg option orders ([trading with your agent](https://robinhood.com/us/en/support/articles/trading-with-your-agent/), fetched 2026-12-02), but `place_option_order`'s own description now offers 2 to 4 legs at option level 3 on a margin or limited-margin account, and none on a cash or retirement account (`tools/list`, 2026-12-17). Crypto needs a matching Robinhood Crypto account and is unavailable in some states, New York among them (same page).

**Trade approvals.** With approvals on, the agent proposes and you place each order in the app. They default off for an external (MCP) agent and on for Robinhood's built-in agent. Robinhood adds that "certain trades may still require your approval even when trade approvals are turned off" (same page). The account reports the setting as `data.setting.human_must_approve_trades`.

**Auth model.** The endpoint follows the MCP authorization profile: OAuth 2.1, Dynamic Client Registration (RFC 7591), PKCE and a bearer token on every request. For public clients the authorization server must rotate refresh tokens ([MCP authorization, 2025-06-18](https://modelcontextprotocol.io/specification/2025-06-18/basic/authorization), fetched 2026-12-02). Robinhood's support pages say only "follow the authentication steps": they name no scope, token lifetime or revocation path. What Taji relies on is measured and recorded in the README's [The credential](README.md#the-credential) and [MCP has no read-only scope](README.md#mcp-has-no-read-only-scope):

- The server issues one scope, `internal`, and it can place orders.
- Each refresh token works once. Every grant returns a new one, and a second grant with the old token is answered 401.
- The token is valid at that MCP client alone. On every other Robinhood surface it gets 401.

`TOKEN_REFRESH_MARGIN` in `src/mcp/mod.rs` refreshes one hour before expiry. A grant's `expires_in` is read; one with no positive value is taken as 5.0 days, an assumed floor under the lifetimes measured (README, [The credential](README.md#the-credential)).

**The API family.** One API: MCP over Streamable HTTP, protocol `2025-06-18` ([MCP transports](https://modelcontextprotocol.io/specification/2025-06-18/basic/transports), fetched 2026-12-02). Each message is a JSON-RPC 2.0 POST. A request is answered as `text/event-stream`, and a notification as 202. A session id is optional, and a server that forgets one answers 404. A `tools/call` answer carries `structuredContent.data`. The server lists 104 tools in its `tools/list`, each with an `inputSchema` that sets `additionalProperties: false`. `tests/fixtures/tools-list.json` holds that list as read on 2026-12-17. The tool families are accounts and portfolio, equity, options, crypto, market data, watchlists, alerts, scans, banking, and seventeen `*_legend_*` tools for Robinhood's own web charts: layouts, charts and the bars they draw, indicators, custom indicator scripts and drawings. The [trading with your agent](https://robinhood.com/us/en/support/articles/trading-with-your-agent/) page lists them. Robinhood publishes no separate API reference, so the tool list is the contract.

**Stated limits.** Robinhood states three caps, all in tool descriptions: real-time quotes for up to 20 equity symbols, a "Level 2 order book … for up to 4 stocks", and 75 symbols per `get_equity_historicals` call with an interval, 20 without (76 refused, 2026-12-17). Taji always sends an interval. It publishes no rate limit and no concurrency limit. The ones Taji uses are measured: see [MCP rate limit](README.md#mcp-rate-limit).

**What Taji does not use, and why:**

- **Alert and scan writes** (`AGENT_TOOLS`). Taji spells and dispatches them, but no engine node calls them: not yet built. Watchlist writes go only to Taji's two lists, by stored id, from the window's ready tick.
- **`decline_trade_approval`.** Taji refuses to place an order while approvals are on rather than driving the approval queue (see [Why it is built this way](#why-it-is-built-this-way)).
- **Disconnecting.** Robinhood's app is the only place a grant is revoked; a disconnect from Taji is not yet built.

### Offered, not read

What Taji reads, down to each field it fills, is [`docs/reference/coverage/robinhood-agentic.md`](../../docs/reference/coverage/robinhood-agentic.md). What Robinhood serves past that. Every row is a tool on the one Agentic endpoint, and the pages name no data tier (no Gold or Level 2 requirement), so a plan is no column. `Page` is [trading with your agent](https://robinhood.com/us/en/support/articles/trading-with-your-agent/); the fields of a tool's answer are the keys its decoder in `plugins/robinhood-reads/src/market.rs` reads off the tool's `outputSchema`.

| Offered | Endpoint | Source, fetched |
|---|---|---|
| A quote's prior close (`previous_close`, `adjusted_previous_close`, `previous_close_date`) and venue state (`has_traded`, `state`; an index value's `state`): `point_row` drops them, and `quotes` holds no prior-close column | `get_equity_quotes`, `get_index_quotes` | Page ("real-time equity quotes and prior close for up to 20 symbols"), 2026-12-04; `equity_quote_row`, `decode_index_quotes` |
| A crypto quote's `mark_price` (a pair's mid is the kernel's, off the bid and ask) and previous close; its `open_price` fills `statistics` `open`, and it states no high, low or volume | `get_crypto_quotes` | Page ("real-time bid/ask/mark prices plus previous close"), 2026-12-04; `crypto_quote_row` |
| An option quote's `mark_price`, `adjusted_mark_price`, `break_even_price` and previous close; its `bid_size` and `ask_size` fill `quotes` but `chains` holds no size column | `get_option_quotes` | Page ("real-time quotes for option contracts"), 2026-12-04; `decode_option_quotes` |
| A listed chain's `settle_on_open` (`SPX` true, `SPXW` false, README [Order handling](README.md#order-handling), 2026-11-19) and `can_open_position`: `contract_row` fills no `settlement` | `get_option_chains` | `decode_option_chains` |
| A listed chain's `min_ticks` (`below_tick`, `above_tick`, `cutoff_price`): the ladder each of its contracts states again, which fills `ticks` per contract. The chain states no multi-leg ladder, so a spread's net ladder is Taji's table | `get_option_chains` | Live read, 2026-12-07 (SPX, SPXW, NDX, NDXP, XSP, VIX, VIXW, F, BRKB): each `{below_tick, above_tick, cutoff_price}`, the cutoff 3.00, or 0.00 with the two ticks equal |
| A fundamentals row's day figures (`open`, `high`, `low`, `volume`, `overnight_volume`; `forming_day` reads the first four), `average_volume` (names no horizon, measured equal to the 2-week figure), `thirty_day_sec_yield`, `distribution_frequency`, `record_date`, `payable_date` and the `financial_status_*` pair: `details` holds no column for them | `get_equity_fundamentals` | Page ("valuation ratios, market cap, 52-week range, dividend info, and today's OHLCV"), 2026-12-04; `decode_fundamentals` |
| An analyst row's `num_buy_ratings`, `num_hold_ratings`, `num_sell_ratings`, `high_price_target` and `low_price_target`: `fundamentals` states the mean target alone (`target_price`) | `get_equity_analyst_ratings` | Page ("analyst price targets and Buy/Hold/Sell ratings"), 2026-12-04; `decode_ratings` |
| A scan's result columns, which are the user's own words: `screener` rows state rank, symbol and, off the default display names (`Name`, `Last`, `Net change`, `% Change`, `Volume`), `name`, `last`, `change`, `change_pct` and `volume`; a renamed column is missed. `get_scanner_datapoints` and `get_scanner_filter_specs` list the columns and filters a scan can take | `run_scan`, `get_scanner_datapoints`, `get_scanner_filter_specs` | Page ("get data points returned by a scanner"), 2026-12-04; `screener_rows` |
| Technical indicators ("RSI, MACD, Bollinger Bands, moving averages, and more"): spelled in `DataCall`, read by nothing, Taji computes its own | `get_equity_technical_indicators` | Page, 2026-12-04 |
| The GAAP facts extracted from SEC filings: spelled, read by nothing | `get_sec_filing_facts`, `get_sec_filing_facts_catalog` | Page, 2026-12-04 |
| The account's tax lots, realized P&L and trade-by-trade P&L history, margin and options upgrade info, bank and credit card accounts and activity, the approval queue, popular and option watchlists, and alerts and their log: spelled, read by nothing (`get_watchlists` and `get_watchlist_items` read back Taji's own lists). The page also lists `get_crypto_tax_lots`, which the `tools/list` of 2026-12-17 does not | `get_equity_tax_lots`, `get_realized_pnl`, `get_pnl_trade_history`, `get_limited_margin_upgrade_info`, `get_option_level_upgrade_info`, `get_bank_accounts`, `get_banking_transactions`, `get_credit_card_account`, `get_credit_transactions`, `get_trade_approvals`, `get_popular_watchlists`, `get_option_watchlist`, `get_alerts`, `get_alert_log` | Page, 2026-12-04 |
| News and earnings call transcripts, which the page shows with a single check, so for built-in agents alone; `get_equity_news` answers `unknown tool`, and the `tools/list` of 2026-12-17 has no transcript tool. An equity's news is read off the Legend window instead | `get_equity_news`, `get_earnings_transcript` | Page, 2026-12-04; README [MCP has no read-only scope](README.md#mcp-has-no-read-only-scope) |
| Robinhood's own web charts, twelve `*_legend_*` tools: the user's charts, the bars a chart draws, indicators, custom indicator scripts and drawings. `tests/official_schema.rs` names them as not Taji's. The window uses the other five for its own layout and chart: `get_legend_layouts`, `get_legend_charts`, `get_legend_indicators`, `set_legend_chart_settings` and `add_legend_indicator` ([The Legend window](#the-legend-window)) | `get_legend_chart_values` and the other eleven | `tools/list`, 2026-12-17 |

## Code map

Paths below are under `plugins/robinhood-agentic/`.

| File | Owns | Read first |
|---|---|---|
| `src/lib.rs` | `ID`, `provider()`, `venue()`, and `Plugin`, which registers the source, the arm and the auth | `Plugin::build` |
| `src/link.rs` | The link `Auth`: the PKCE sign-in declaration, client registration, and the one tradable account a grant names | `Auth::check`, `rows` |
| `src/venue.rs` | `FACTS` (`VenueFacts`), the fee table, and the `VenueArm` that binds the broker and the reads to one session | `Arm::bind` |
| `src/offer.rs` | `OFFER` and `VENUE_OFFER`, the `data/coverage` cells | `offered`, `orders` |
| `src/source.rs` | `RobinhoodAgentic` as a `Source`: its `FACTS`, the bars `CAP`, the seat and poll, the `get/<product>` reads and the window's tick holds (`open_window`, `ntv_scoped`) | `READS`, `FILLS`, `Source::seat`, `raw` |
| `src/source/bars.rs` | `WindowBars`, the hub's bars client (`Source::history`): a future's or a pair's history at each interval from the window's deep store while it runs, a refusal the hub's no source; every other ask `RhAgenticBars` | `carried_bars` |
| `src/source/chain.rs` | `ChainCalls` for the shared chain read | `AgenticChain` |
| `src/source/live.rs` | `Live`, the seat's one `LiveStream`: a future's or a crypto pair's bars from the window while it runs, every other bars ask from the poll | `Live::subscribe_bars` |
| `src/window/mod.rs` | `Shared`, one task per switch-on: the helper's launch, the page flow, the health (`Health`) and its words, the retries, the silent-page reload, the Escape-once dialog stop, the parked place, the new-tab hand-over and the launch's `seen` line; Taji's layout found through `get_legend_layouts`, its chart set to 1 minute through `set_legend_chart_settings`, or to a history read's interval and read back through `get_legend_charts` (`retime`), and given Level 2 through `add_legend_indicator` (`LegendMcp`, `level_two`); the ready tick: Taji's lists, the charts' steers, Taji's futures list and the health note | `run`, `taji_layout`, `level_two`, `Rows::tick` |
| `src/window/live_set.rs` | Which held symbols Taji's two lists carry: pure, time a parameter; trades before quotes, eviction, unrendered members, drift, day caps, read-backs and refusals | `LiveSet::want`, `LiveSet::observe` |
| `src/window/list_rows.rs` | Taji's futures list in its own widget: made through the MCP, its rows window actions, a future's quotes and trades off chart 1's main on its root's row; the plan pure, time a parameter; the id and Taji's rows kept in `<state dir>/robinhood-window/futures-list` | `FutureRows::plan`, `FutureList::tick` |
| `src/window/lists.rs` | Taji's two lists on the account: writes through the lane, read-backs on the data budget, the ids and Taji's members kept in `<state dir>/robinhood-window/lists`, the pair ids | `Lists::write`, `Lists::read` |
| `src/window/chart.rs` | `Chart`, the pure chooser of the chart's main and up to 9 comparisons off the stream's holds, and what each product refuses | `Chart::want` |
| `src/window/steer.rs` | What bounds steering across Chrome lives: `Budget`, 20 steers a minute and 1000 a day, spent by every steer, comparison and the Level 2 reload, and the ring whose tenth steer-back in 30 minutes stops steering until Reopen | `Budget::spend` |
| `src/window/cdp.rs` | The only way the plugin talks to Chrome: `Method`, a closed list of DevTools calls, and the checks each passes (`reduce`, `body_allowed`, `url_ok`, `key_ok`, `text_ok`) | `Method` |
| `src/window/legend.rs` | Steering Legend by role and accessible name, each click against a closed list (`NEVER`, `clickable`) and hit-tested first: the main's symbol, a comparison's add and remove | `clickable`, `check` |
| `src/window/tap.rs` | What the page's own traffic says: its live and deep rows at each hub interval, its `Quote`, `Trade`, `TradeETH` and `Order` rows, every row it subscribes, whether the page is visible, the scripts it loaded | `Tap`, `Tap::subscribed` |
| `src/window/stream.rs` | `WindowStream`, the window's live 1m bars as a `LiveStream` (the chart's main and comparisons), its quote and trades holds off the watchlists' rows and a future's front contract, its book holds off `Order` rows, and the deep store (8,000 rows a carried series, by symbol and interval) that answers history at each interval, a read at another than 1m refused while a live hold rides the chart (`read`); the quotes and equity books it serves leave the poll's rotation | `attach`, `deliver`, `serve`, `history_by` |
| `src/window/refusals.rs` | `REFUSALS`, the process-wide set `FACTS.refuses` reads: why an ask the plan grants is passed over, per product (hidden, a steer cap, the chart held by another symbol, or a trades symbol Taji's lists have no room for or the page does not draw) | `refuses` |
| `src/window/dxlink.rs` | The dxLink frame, candle and `Order` row decoders the tap reads | `frame`, `candle`, `order` |
| `src/window/dxlink/book.rs` | `Book`, which folds a frame's `Order` rows (a snapshot replaces, a removal deletes by index) into depth rows | `Book::frame` |
| `window-helper/` | `taji-robinhood-window <profile dir> <port>`: starts your Chrome on a fixed DevTools port, checks the listener is that Chrome and relays one WebSocket as lines on stdin and stdout | `main` |
| `src/mcp/mod.rs` | The containment rule, `HOSTS`, the endpoint constants and the three tool lists `ALLOWED_TOOLS`, `ORDER_TOOLS` and `AGENT_TOOLS` | the module doc |
| `src/mcp/authorize.rs` | RFC 7591 registration of a public client; `AUTHORIZE_URL` and `SCOPE` | `register_at` |
| `src/mcp/session.rs` | `McpSession`: the one session per login, the refresh grant, the handshake, the two rate budgets, the three private dispatches and order send-once | `send`, `exchange`, `order_raw` |
| `src/mcp/calls/mod.rs` | The sealed `DataCall`, `OrderCall` and `AgentCall` enums, their argument building, and the typed decoders | `DataCall::arguments` |
| `src/mcp/calls/{account,agent,crypto,equity,options,orders}.rs` | One request type per tool, each with constructor checks taken from the tool's description | `orders.rs` `EquityOrder` |
| `src/mcp/broker.rs` | `RhAgenticBroker` as `ExecutionOps`: the approvals check, the long-only refusal, the equity place and its read-back, cancels, status, positions, and the capability and protection matrices | `place_impl` |
| `src/mcp/broker/{option,crypto,advanced}.rs` | Option orders (a contract resolved to its instrument UUID) and exercise; crypto on `rhs_account_number`; the equity OCO | `option::order` |
| `src/mcp/venue_reads.rs` | `RhAgenticVenueReads` (the money, off `get_portfolio`), and the quote, book and minute fetches the poller calls | `VenueReads for RhAgenticVenueReads` |
| `src/mcp/history.rs` | `RhAgenticBars` as `HistoricalData`: equity, index and option bars and their decoding | `get_bars_many`, `parse_bars` |
| `src/mcp/poll.rs` | `RhPoller` as `LiveStream`: one 500 ms tick polls bars, quotes and books for every subscription | `poll_step`, `RhPoller::new` |
| `src/mcp/market.rs` | The market reads behind `get/<product>`, decoded into rows stamped `ts_utc` | `point_quote`, `financials_raw` |
| `src/mcp/earnings.rs` | `get_earnings_results`, one symbol per call | `results` |
| `src/mcp/egress_tests.rs` | The byte goldens of what the session sends | `read` |
| `tests/official_schema.rs` | The schema gate against `tests/fixtures/tools-list.json` | `the_three_lists_partition_the_servers_own_list` |
| `tests/mcp_wire_shape.rs` | A refusal for any price basis other than split plus spin-off | the one test |

## How it plugs into Taji

**Composition.** `engine/crates/taji-open/src/lib.rs` adds `taji_robinhood::Plugin`. `Plugin::build` registers three things:

- `source::RobinhoodAgentic` as a `Source`;
- `venue::Arm` as a `VenueArm`;
- `link::Auth` as the link's `Auth`.

The manifest `taji-plugin.toml` declares one `[[sources]]` and one `[[link]]` form, `robinhood-agentic`, `env = "live"`, `kind = "start"`. Its step and its refusal words (`no_agentic`, `many_agentic`) are the link sheet's (see the manifest). The README's [Linking](README.md#linking) table names what each step opens.

**Traits implemented.**

| Trait | Type | File |
|---|---|---|
| `Source` | `RobinhoodAgentic` | `src/source.rs` |
| `HistoricalData` | `RhAgenticBars` | `src/mcp/history.rs` |
| `LiveStream` | `RhPoller` | `src/mcp/poll.rs` |
| `VenueArm` | `Arm` | `src/venue.rs` |
| `ExecutionOps` | `RhAgenticBroker` | `src/mcp/broker.rs` |
| `VenueReads` | `RhAgenticVenueReads` | `src/mcp/venue_reads.rs` |
| `Auth` | `link::Auth` | `src/link.rs` |
| `ChainCalls` | `AgenticChain` | `src/source/chain.rs` |

The traits themselves live in `substrate/taji-brokerage/src/traits/` and `engine/crates/taji-plugin/src/vendor/`. The crate implements no `ReconcileOps`: reconcile reads `ExecutionOps::positions` and `orders_since`.

**Statics.**

- `source::FACTS` (`plugin::Facts`, seat `Venue`) lists every `(class, product, span)` the source answers in `READS` and the optional columns it fills of each in `FILLS`, held by the tests' decoded rows. It also sets capacities of 75 bars symbols, 60 quote symbols (the poll rotates them), 20 trades symbols (the window's rows) and 4 book symbols; `class_capacity` for the window's three charts (5 future and 4 crypto bars symbols a chart, one future symbol of depth and one pair of depth, both on chart 1) and Taji's futures list (25 future symbols of quotes and trades); `overnight_live: true`, a polled book, and `live_lag_s: Some(1)`.
- `CAP` is the bars row:
  - classes equity, index, option, future and crypto;
  - basis `SplitSpinoff` alone;
  - option bars `volumeless`;
  - `rate_per_min: 960`;
  - native 5m and 30m bars (a future's and a pair's off the window's chart set to each), plus equity 1h on extended and 24h; a future's and a pair's 1h and 4h fold off 30m, their starts unmeasured;
  - future and crypto depth declared at 1m alone, `Rolling(5)` days: the window's 8,000-row deep series.
- `venue::FACTS` (`VenueFacts`):
  - one record, `(Env::Live, "robinhood-agentic")`;
  - `public_client: true`;
  - an OAuth `LinkFacts`;
  - a fee function citing Robinhood's fee schedule;
  - the capability and protection matrices from `src/mcp/broker.rs`.
- `OFFER`, `VENUE_OFFER` and `FILLS` fill the [coverage page](../../docs/reference/coverage/robinhood-agentic.md), cell by cell and field by field.

**The credential.** The link runs the kernel's own sign-in engine. `Auth::sign_in` declares PKCE, `AUTHORIZE_URL`, `TOKEN_URL`, scope `internal` and resource `MCP_URL`, with no client secret. `Auth::client` registers a fresh public client for the kernel's loopback redirect. Registration adds a client: it does not invalidate the one your own agent platform already holds. `Auth::check` lists accounts and accepts exactly one with `agentic_allowed: true`. It refuses `no_agentic` for none, `many_agentic` for more than one, `invalid_key` on a 401 and `exchange` on any other failure. The record holds `client_id` and `refresh_token`, and a grant seals `access_token` beside them. The kernel's authorize trip and code exchange and the plugin's refresh grant each carry `resource=https://agent.robinhood.com/mcp/trading`, which MCP authorization requires on the authorization request and every token request (RFC 8707).

**Surfaces and the calls behind them.**

| Taji surface | Vendor tool | File |
|---|---|---|
| `POST /verb/link/venue/start` | `/oauth/trading/register`, `robinhood.com/oauth`, `/oauth2/token/`, `get_accounts` | `src/link.rs`, `src/mcp/authorize.rs` |
| `GET /read/trading/<acct>/account` | `get_portfolio` | `src/mcp/venue_reads.rs` |
| positions (reconcile and the account's reads) | `get_equity_positions`, `get_option_positions`, `get_crypto_positions` | `src/mcp/broker.rs` |
| `GET /read/trading/<acct>/orders` | `get_equity_orders`, `get_option_orders`, `get_crypto_orders`, `get_advanced_orders` | `src/mcp/broker.rs`, `src/mcp/broker/advanced.rs` |
| `POST /verb/trading/orders/<class>/place` | `get_trade_approval_setting`, then `place_equity_order`, `place_option_order`, `place_crypto_order` or (an OCO, or a bracket's pair once its entry is done) `review_advanced_order` and `place_advanced_order` | `src/mcp/broker.rs` and `src/mcp/broker/` |
| `POST /verb/trading/orders/<class>/preview` | `review_equity_order`, `review_option_order`, `preview_crypto_order` | `src/mcp/broker.rs` |
| `POST /verb/trading/<acct>/orders/<id>/cancel` | `cancel_equity_order`, `cancel_option_order`, `cancel_crypto_order`, `cancel_advanced_order` | `src/mcp/broker.rs` |
| `POST /verb/trading/<acct>/positions/<contract>/exercise` | `exercise_option` | `src/mcp/broker/option.rs` |
| `GET /get/bars` (history) | `get_equity_historicals` (75 symbols a call), `get_index_historicals`, `get_option_historicals` | `src/mcp/history.rs` |
| live bars and quotes (the hub's ticks) | `get_equity_historicals` `minute`, `get_equity_quotes`, `get_crypto_quotes`, `get_index_quotes` (an index's 1m bar is Taji's fold of these), `get_option_historicals`, `get_option_quotes`, `get_equity_price_book` | `src/mcp/poll.rs`, `src/mcp/venue_reads.rs` |
| `GET /get/quotes`, `GET /get/depth` | the same quote tools; `get_equity_price_book` | `src/source.rs`, `src/mcp/market.rs` |
| a future's quotes, trades and book, a pair's book, an equity's book while its `Order` is subscribed, and a future's or pair's 1m bars live and bars at each interval as history (with the Legend window on) | none: the page's `Quote`, `Trade`, `Order` and `Candle` rows | `src/window/stream.rs`, `src/source/bars.rs` |
| `GET /get/chains` | `get_option_chains`, `get_option_instruments`, `get_option_quotes` | `src/source/chain.rs` |
| `GET /get/fundamentals` (`kind` `analyst`, `float`, `income`) | `get_equity_analyst_ratings`, `get_equity_fundamentals`, `get_financials` | `src/source.rs`, `src/mcp/market.rs` |
| `GET /get/earnings` | `get_earnings_calendar`, `get_earnings_results` | `src/source.rs`, `src/mcp/earnings.rs` |
| `GET /get/screener` (`scan`) | `get_scans`, `run_scan` | `src/mcp/market.rs` |
| `GET /get/filings` (by symbol; the index's first page) | `get_sec_filing_index` | `src/mcp/filings.rs` |
| `GET /get/filing_sections` (by `accession`, with `section` for its text; only a filing the index states `has_content`, listed on a symbol's first page by an earlier filings read this run) | `get_sec_filing_index`, `get_sec_filing` | `src/mcp/filings.rs` |
| `GET /get/political_trades` (by symbol; the first 25) | `get_politician_trades` | `src/mcp/political_trades.rs` |
| `GET /get/search`, `GET /get/instrument`, `GET /get/details` | `search`, `get_equity_tradability`, `get_currency_pairs` | `src/mcp/market.rs` |

**A read, end to end.** Take `GET /get/bars?symbols=equity:AAPL&provider=robinhood-agentic`. The hub serves from its store first. For a gap, it asks `Source::history`, which returns a `WindowBars` whose equity asks go to an `RhAgenticBars` on the login's one `McpSession`.

1. `get_bars` splits the window into chunks of at most 5,000 bars a symbol. For each chunk it builds a `HistoricalsRequest` and calls `McpSession::historicals_frame`, which wraps the request as `DataCall::EquityHistoricals`.
2. The private `dispatch` asserts the tool name is in `ALLOWED_TOOLS`.
3. `send` admits the call on the `rh-agentic-data` budget.
4. `exchange` makes sure a fresh access token is held, granting one under the session's `token` mutex if not, and opens the MCP session if needed. It then POSTs `tools/call`. A 400 or 404 re-handshakes once.
5. The frame is kept as `robinhood.bars.v1`, `parse_bars` decodes it, and the hub cuts and stores the bars.

**An order, end to end.** `POST /verb/trading/orders/equity/place` passes Taji's risk gate, then reaches `ExecutionOps::place_order` on the `RhAgenticBroker` bound to the account.

1. `place_impl` reads `get_trade_approval_setting` and refuses unsent if approvals are on.
2. `admit` validates the intent and checks the account.
3. For a sell, `refuse_a_short` reads `get_equity_positions` and refuses a quantity above what you hold.
4. `equity_order` builds the `EquityOrder` with its `market_hours` word. Its `ref_id` is the intent id.
5. `McpSession::order` sends it through `dispatch_order`, which asserts the tool is in `ORDER_TOOLS`, and decodes the ack `data.order.{id,state}`.

If the send died in transport, was throttled, or came back with no readable ack, the broker never re-POSTs. `readback_equity` waits out any throttle hold, reads `get_equity_orders`, and adopts the one row opened since the place that matches the symbol, side, quantity and limit. With no match or several, the place fails as `AckedUnconfirmed`, which calls for manual reconciliation.

A live row binds as any venue's does. One live order has run here, a two-leg option spread placed, read back and cancelled (2026-12-17), so the option cells read `sent`; no equity or crypto order has, so `FACTS.unwalked` keeps those cells `offered`.

### The Legend window

The window is the source's option `window` (`FACTS.options`), which `Source::option` starts and stops, off until `data.robinhood-agentic.window` is `true`. It is not officially supported by Robinhood and can stop without notice ([0009](../../docs/decisions/0009-robinhood-window-ships-unofficial.md)). Robinhood publishes no documentation for Legend's md socket or controls: what Taji reads comes from the web app's own traffic, captured as HARs on 2026-11-04 and 2026-11-05.

- **The MCP first.** Wherever a tool does it, the window does it through the MCP (`LegendMcp`, the seat's session): `get_legend_layouts` (the data budget) lists the account's layouts and their widgets, `set_legend_chart_settings` (the lane, like a list write) sets Taji's chart to 1 minute or a history read's interval, `get_legend_charts` (the data budget) reads that interval back, and `get_legend_indicators` and `add_legend_indicator` give it Level 2; Taji's lists are made, written and read back through the watchlist tools. No tool creates, renames or deletes a layout or a widget, sets a watchlist widget's list, adds or removes a future's row (`add_to_watchlist` and `remove_from_watchlist` take symbols, pairs and indexes alone), sets a chart's symbol (its link group's), adds or lists its comparisons or reloads a page, so these stay window actions: the layout's build (`Page::begin_layout`) and rename (`Page::rename_layout`), a widget's add (`Page::add_chart`, `Page::add_watchlist`) and its list pick (`Page::repick`), a future's row (`Page::add_row`, `Page::remove_row`), the symbol steer (`Page::steer`), the comparisons (`Page::compare`, `Page::uncompare`) and the reload. The order, quote, trade and deep-candle rows have no MCP stream either.
- **One task per start.** `Shared::start` spawns `run`: it waits for the person's own sign-in in Chrome's profile (`<state dir>/robinhood-window/profile`), turns the tap on, reads the layouts, and brings Taji's layout to the front: the id kept in `<state dir>/robinhood-window/layout` if `get_legend_layouts` lists it, else the account's layout named "Taji" (adopted, its id kept), else one built (Legend names it "Untitled layout"). One not named "Taji" is renamed "Taji" in the window (`Page::rename_layout`): its tab, the button named exactly as `get_legend_layouts` lists the layout, double-clicked (`Page::double_click_tab`, never a name holding `Delete`), turns into the "Layout name input field" textbox, which takes select-all, "Taji" as text and an Enter whose keyDown carries `\r`; Escape does not close that field, so a miss sends none. A layout just built is renamed once the layouts list it, and a rename that misses is logged and the window streams on. It adds a chart if the layout shows none, puts Level 2 on it, adds the layout's further charts after its other widgets (below), steers them as `Charts` chooses, and hands the page's rows to `WindowStream`; the first ready ticks set each chart to 1 minute, its id the chart widget's `widget_id`, until the lane admits the write (a page showing the chart writes its own interval back over a stale MCP write, E3, so the steer's check of each deep add's period stays). `Shared::stop` aborts it; its helper's run is ended on a task of its own, the helper closing Chrome, and counted in `Shared::helpers` until it exits, which a sign-out waits for before it deletes the profile. A sign-out keeps the layout's id, so the next sign-in finds the same layout and no sign-out spends one of the account's 8.
- **Another layout in front.** Each ready tick reads the page's URL first: on another layout, Taji counts a steer-back and navigates back to Taji's layout's URL, and streams on once it lands; one that does not land within `FRONT` is `LayoutMissing`, run again after its wait.
- **What it serves.** With the window ready, its charts serve a future's quotes, trades and book, a pair's book, an equity's book, and a future's or pair's 1m bars live and bars at each interval as history; Taji's lists serve equity, index and crypto trades (20 a class) and an equity's quotes while the page draws them, and Taji's futures list a future's quotes and trades off chart 1's main (below). An equity's daily implied volatility history (`statistics` `iv`) is a chart at D: its `Candle` rows state `impVolatility` (RH7 X2), read as a history ask at another interval is (below), one equity at a time (`class_capacity` `(Equity, Statistics, 1)`). An equity's live statistics are the chain widget's `Underlying` (`iv`, `call_volume`, `put_volume`), `Series` (`expiry_iv`) and `Summary` (`open`, `high`, `low`) rows while it holds that underlying (`Shared::hold_statistics`). A future's and an option's live statistics are its `Summary` rows (`open`, `high`, `low`, `open_interest`; no `close` or `settlement`, as Legend's `Summary` states no final-close flag, RH7 X6): a future's chart 1's main alone, its root or the front contract its button shows, any other refused naming the main (`Refusals::summary_why`); an option's a contract in the chain's target, refused as its trades are; neither steers a widget. A new statistics hold is first sent the newest `Summary`, `Underlying` and `Series` rows already come for its symbol (`WindowStream::keep_stated`): kept only while the page subscribes that symbol, forgotten at a lapse, and an `Underlying` row stating a time before the current trading day is not replayed. Every other product keeps the MCP poll. A future's quotes and trades are the page's `Quote` and `Trade` rows of a dated contract, chart 1's front contract or one a futures row streams, and a continuous ask for its depth is spelled as that contract. A book is the chart's `Order` rows folded a frame at a time (`Book`): a future's is `GLBX`, a pair's `AGGREGATE`, an equity's `NTV`, whose batches state the scope one venue, `XNAS` (unconfirmed), and no levels. An equity's book is the window's while the page subscribes that symbol's `Order` rows (it follows the chart's main), else the poll's unscoped, one hold across the switch. `Live` routes a future's and a pair's bars to the window while it runs and refuses them otherwise; with the window off, a future's or pair's quotes, trades or book hold is refused ("Robinhood serves depth with Robinhood Legend on"). A pair's bid and ask are `get_crypto_quotes`', so the page's own crypto quote poll (Legend's forex REST, no sizes) is not read. The source seats its `plan` at seat and at each change of `Shared::ready`: the option's products `Realtime` while ready, else `Refused`, which routing passes over unasked; going not ready lapses the stream, so a held chart re-opens on the next provider. The window never sets `Source::down`: its health is `Source::option_state` (`OptionState::Down`, which reads `Shared::down`, else the ready tick's `OptionState::Note`), and `Source::reopen` is `Shared::reopen`.
- **Three charts.** Taji's layout carries `CHARTS` (3) chart widgets (RH4 X7 (a): each subscribes its own `Candle` series on the page's one socket; ~17 MB heap a chart, 120 frames a second at 3). The build adds those the layout neither lists nor shows after its other widgets, the futures list's last: Add Widgets, then `Add chart` (`Page::add_another_chart`), each unlinked as it comes up in `Green`; a miss leaves the rest to the next run, and `Charts` steers only the charts the page shows. Chart `i` on the page, in tree order, is taken to be the `i`th chart `get_legend_layouts` lists (unconfirmed live): its interval writes and read-backs go by that id. Each chart is a `Chart`; `Charts` places each held bars symbol on the chart that carries it, else the first with a free slot, else the first that evicts a comparison; a future's quotes, trades and book and a book's main ride chart 1 alone, the one Level 2 is on; further futures' quotes and trades ride Taji's futures list (below).
- **Each chart's main and comparisons.** Each ready tick feeds `Charts::want` the stream's holds (`WindowStream::chart_holds`) and runs one `Steer`, the first chart's in order that has one, under the one `steer::Budget` (20 a minute, 1000 a day, `STEER_GAP` apart). The main is the first held of a future's quote, trade or book, a future's or pair's bars, a pair's book, an equity's book; an equity-book main yields at once to a future's quote, trade or book hold, and the equity's book is the MCP's then. A future main is keyed by its root: a continuous ask matches it, a dated ask only when it is the chart's front contract (read off the symbol button), and a back month is refused. Any further bars symbol rides a comparison, at most 9: a full chart evicts the least recently used comparison that nothing holds and has been there 60 s, else refuses. A `Main` steer is `Page::steer`, its deep add's period read back against the chart's interval; `Compare` is `Page::compare` (Comparisons menu, Add symbol, a search, the result's menu item), confirmed by the page's deep add of the symbol; `Uncompare` is `Page::uncompare` (hover, "Remove Comparison"). A comparison promoted to main is uncompared first. A step that misses is asked again; the third miss in a row is a `Drift`. `REFUSALS` is told each tick what the charts refuse per product (`Refusals::chart`): another symbol of a product chart 1's main holds is refused naming it ("Robinhood Legend's chart is showing /MES for another pane"), but for another future's quotes and trades, which Taji's futures list takes, and once every chart is full (9 comparisons, none evictable) another bars symbol is refused naming chart 1's main. Every resident comparison streams, hidden too; a removed one streams on.
- **Level 2.** `level_two` runs once the layout is Taji's, before any steer, comparison or ready tick, on chart 1 alone, the first chart listed. If `get_legend_indicators` (the data budget) lists no "Level 2" on its widget id, it sends `add_legend_indicator` with the vendor's defaults (the lane, a busy or paused one waited out), reloads the page once (spent on the steer budget) and reads the indicators again; Level 2 is confirmed when they list it and the main's `Order` row is subscribed within `LEVEL_TWO_CONFIRM` (30 s). A miss repeats once; a second miss, an unlisted chart or an unreadable indicator list ends the step, and the health note reads "Legend's chart has no Level 2". No tool reloads a page, which is why the reload is a window action.
- **1m history.** A 1m bars ask for a future or pair is answered from the stream's deep store, which keeps each carried symbol's deep snapshot plus the live rows after it, 8,000 rows at most (about 5.5 days of a future's session), clipped to the ask's range and answered once the snapshot is whole. For a symbol no chart carries, the ask is a bars need under the class's `class_capacity`: the ready tick steers a chart to it, the ask waits up to `HISTORY_WAIT` (15 s) and is then refused with the chart's cause, and the need stays `HISTORY_KEPT` (60 s) past its answer so the live stream that follows finds the symbol carried. A window that is not ready refuses the ask at once with its down sentence; charts at capacity do too.
- **History at another interval.** A chart has one interval, so an ask at another than 1m is a read at that interval (`WindowStream::read`) on a chart no live hold rides (a live bars hold on its main or a comparison, or on chart 1 a tick or book hold), which `Charts` gives it and keeps while its needs last; refused at once, "Robinhood Legend's charts all hold live 1m bars", while every chart is ridden (`WindowStream::free`, as `Charts` last said); else a bars need as above. Live holds are placed on the other charts meanwhile. An equity's implied volatility read is one at D, its chart's main only after a future's or pair's read there, and like every read it leaves chart 1 once a tick or book hold needs it, for another chart no live hold rides, else waits for one within its wait. Once the steers are settled, the ready tick sets each chart to what `Charts::wanted` says, the read's interval on the read's chart and 1m on one a live hold rides (`retime`): `set_legend_chart_settings` by the chart's id, one reload spent on the steer budget (none while capped or hidden), then `get_legend_charts` and the page's `Candle` subscription of its main at that interval within `INTERVAL_CONFIRM` (10 s); a miss is a `Drift`, never written again. The ask is answered from that interval's deep series, waiting up to `INTERVAL_WAIT` (30 s), its refusal naming the cause. While it reads, a read at another interval than 1m is refused ("Robinhood Legend's chart is reading 1h history"). A chart's interval stays until a live 1m hold needs it, which sets it back to 1m the same way; steers and comparisons are confirmed by a deep add at that chart's interval.
- **Taji's lists and the ready tick.** The layout carries two full-height watchlist widgets (33 rows each, E19), each on one of Taji's lists, "Taji" and "Taji 2", created through the MCP and kept by id with the members Taji added in `<state dir>/robinhood-window/lists`, so after a restart those rows are not counted as the person's. Every `READY_TICK` while ready (`Rows::tick`): the held trades and quote symbols (`WindowStream::held`; a pair by its id, `get_currency_pairs` read once) go to `LiveSet::want`, trades first; its one write goes through the lane (`McpSession::background`), which never waits: a busy or paused lane leaves it for a later tick. `LiveSet::observe` takes the rows the page subscribes (`Tap::subscribed`): an equity's quote is the window's while its `Quote` row is subscribed and the poll's otherwise (`WindowStream::serve`, which also sets the poll's rotation), one hold across the switch; a pair's and an index's quotes stay the poll's, since their rows carry no bid and ask. A trades symbol with no room, or whose add Robinhood refused (never retried, as a refused remove is not), is written to `REFUSALS` with that cause, so its next ask passes Robinhood over; a slot whose list was not made (refused login, busy lane) is made again on the ready tick at most once a minute; one listed but not drawn 30 s after its add (or a reload) is written there too and its hold lapsed once, so its re-ask goes elsewhere and does not come back. Each entry leaves when room returns. Each list is read back every 5 minutes and after an unexplained drop in served rows (`get_watchlist_items`, the data budget); the person's rows are kept and counted. A list the account no longer lists is created again at most once a day, and picked again by name in the widget that fell off it (E23: to the person's newest list): its list chooser (a button sharing a container with an `Add symbol` button outside every chart, so a layout tab is none), the first named for another list `get_watchlists` names (one of exactly two for Taji's other list), then the menu item named for Taji's list (`Page::repick`), at most once a minute. A slot whose list was never made, while the layout already holds two watchlist widgets, is made and picked into a widget on another list the same way; a widget that draws none of its rows is drift, never written again. The health note (`OptionState::Note`) names a list no widget shows, a drifted widget, one drawing fewer rows than it holds, a paused lane, and the 200-a-day write cap.
- **Taji's futures list.** A third watchlist widget shows Taji's list "Taji futures" (`list_rows::NAME`), built when the layout shows none after the asset insights widget and before the further charts: the list adopted by name or made through the MCP (`Lists::own_or_made`), then the widget added, opening on it as the newest list (E13), else picked into it by name. A kept list the account no longer lists is made again with no rows. Each ready tick, after the charts' choice, the dated futures held for quotes or trades whose root is not chart 1's main's (`WindowStream::chart_holds`) are planned (`FutureRows::plan`): a row (the root, `/MNQ`) for each, at most `CAP` 25, which the widget draws with no scroll (X7 b, decision 2026-12-20), and a remove for each row nothing holds. The writes are window actions, since the MCP takes no future: `Page::add_row` (the widget's own `Add symbol`, the root typed, `Futures`, the one continuous row, done once the widget draws it) and `Page::remove_row` (the row hovered, its "Remove from list", unmeasured), adds first, each on a visible page and spending `rh-agentic-lists` alone (`McpSession::window_list_write`), so the page's writes and the lane's share 6 a minute; what it turns away waits. A contract is served while the page subscribes its own `Quote` or `Trade` rows; one unsubscribed 30 s after its row's add or the last reload (a back month, as the row streams its front), one whose root's add missed three times in a row, or one with no room is written to `REFUSALS` (`Refusals::future_rows`) and its holds lapsed once (`WindowStream::lapse_futures`); with no widget showing the list there is no room. A hidden window refuses a future no row carries. The health note names a list not made or not shown.
- **Futures search.** `search` of a future is Legend's own: `Shared::futures_search` answers a `bonfire /search/` body for the asked word (`search`, 1 to 16 keys) received within 10 s, else queues for the ready loop, which with the chart idle types the word once (`Page::type_futures`: a chart's symbol button, the `Futures` class, the keys; the chart no live hold rides, else chart 1), spent from the steer budget after the steer gap, waits up to `BODY_WAIT` for the body the page loads (kept by the tap under `tap::SEARCH`, by the query as typed, only for a call that lists `futures_products`) and presses Escape; a result row is never pressed. Each keystroke's body is kept, so a prefix just typed is answered with no typing. A blocked, capped or not-ready window refuses the ask at once, in a sentence; a loop that keeps steering refuses it after `QUEUE_WAIT`. Its `futures_products` items are roots (`@MES`) and its `active_futures` and `non_active_futures` items contracts (`MESH27`); the listing states no exchange, so `exchange` is the MIC of the page's dxLink spelling of the root or contract where it subscribes one, else none, and `expiry_date` is a `expiration_mmy` that states a day.
- **No order, no token.** `Method` is a closed list with no `Runtime.*`, `Fetch.*`, cookie or emulation call, `key_ok` sends no key with Shift or Option, `text_ok` puts in a field (`Input.insertText`, no key event) only letters, digits and spaces, and `clickable` refuses any control named buy, sell, order, trade, ladder, position, account, auto-send or delete. The one double-click is Taji's layout tab's, named exactly as listed; the comparison menu's items are clickable by name, `Add symbol` and "Remove from list" as buttons only inside the futures list's widget (`futures_scope`), and `NEVER` is unchanged. Taji holds no Robinhood token for the window and sends Robinhood no request of its own through it.
- **Timers.** The page flow's waits are constants at the head of `src/window/mod.rs`: `SIGN_IN` 20 s, `FRONT` 15 s, `NEW_LAYOUT` 10 s, `SEEN` 30 s, `READY_TICK` 5 s, `STEER_GAP` 3 s, `CONFIRM` 6 s, `LEVEL_TWO_CONFIRM` 30 s, and for history `HISTORY_WAIT` 15 s and `HISTORY_KEPT` 60 s (`src/window/stream.rs`); an md socket silent `SILENCE` 120 s while ready reloads the page once, and `SILENCE_AFTER_RELOAD` 60 s more is not ready; retries wait 5 s, 15 s, 60 s, then 300 s, and a life ready for 600 s resets them.
- **The helper** exits 3 when Chrome ends or its socket closes and 4 when the port is taken or not Chrome's.
- **Testing.** Offline, `cargo test -p taji-robinhood` answers every window test from a fake helper, a fake Chrome, a fake Legend MCP (`LegendMcp`) and a paused clock. Against Robinhood: `cargo build -p taji-robinhood-window`, then `TAJI_ROBINHOOD_WINDOW_STATE=<dir> cargo test -p taji-robinhood --lib window::live_tests -- --ignored --test-threads=1`, on a state dir of its own whose profile a person signed in to by hand; it reads BTC/USD's bars once the window is ready and checks Chrome is gone after the stop.

## Why it is built this way

- **Tool names are types, not data.** Robinhood issues one order-capable scope, so nothing at the protocol layer stops a read path from placing an order. The crate makes the separation structural. No function takes a tool name as a value; names come from exhaustive matches on `DataCall`, `OrderCall` and `AgentCall`. Each of the three private dispatches `assert!`s its own `const` list. These are release-mode asserts, because `[profile.release]` strips `debug_assert!`. A unit test pins each list literally, and `tests/official_schema.rs` holds every variant to exactly one list (`src/mcp/mod.rs`).
- **One session per login.** A refresh token works once, so two refreshers would leave the loser permanently 401'd, and the only repair is a browser trip (measured 2026-08-21). `McpSession::of` keeps a weak table keyed by login. The source, the poller and the arm share that one session, and its `token` mutex is the only place a grant happens. A grant's answer is sealed into the `Login` before anything reads it, so the host's vault keeps the rotated token at once. A 401 on a grant gets no retry.
- **Endpoints are `const`.** `MCP_URL`, `TOKEN_URL` and `REGISTRATION_URL` have no override through an environment variable, argument or registry. A mis-set variable therefore cannot point an order-capable credential at another host. The test endpoint exists only under `cfg(test)` or the `test-endpoint` feature.
- **Send once, reconcile by what was asked.** Robinhood dedupes on `ref_id`, but its order rows state the venue's own `ref_id`, not the one sent (2026-11-20, [Order handling](README.md#order-handling)). A lost ack is therefore resolved by matching symbol, side, quantity and limit. That follows TradeStation's read-back floor (`readback_equity`).
- **Long only, refused here.** The credential has no short surface. Refusing before send gives an answer you can read, where the venue would reject three seconds later (`src/mcp/broker.rs` module doc).
- **Approvals are checked on every place.** An order placed while approvals are on waits in the Robinhood app, where Taji cannot see it. The setting is read on every place and exercise, never cached, because you can switch it at any time.
- **Polling, not streaming.** The endpoint is request and answer only. One task polls for the whole process, not one per symbol, because the rate ceiling is account-wide (`src/mcp/poll.rs`). An index's 1m bar is folded from its polled quotes, not read from `get_index_historicals`. The venue prints an index minute only after it ends and revises it for 14 s or more ([As a hub history provider](README.md#as-a-hub-history-provider)).
- **Bars are served as given.** Robinhood's 5m and 30m bars are not always the fold of its 1m bars. `CAP.native` declares them native, and Taji serves the vendor's own bars ("Served as given" in [As a hub history provider](README.md#as-a-hub-history-provider)). The basis is fixed at split plus spin-off. `adjustment_type: "split"` is baked into every call, so any other basis refuses (`tests/mcp_wire_shape.rs`).
- **No key reaches a client** ([0005](../../docs/decisions/0005-no-key-reaches-a-client.md)). The session's `Debug` prints nothing. Grant failures carry status lines, never bodies. Captures under `TAJI_RH_CAPTURE_DIR` are an operator's tap, and they log only the tool name when a write fails.
- **No vendor shape reaches a client** ([0004](../../docs/decisions/0004-capabilities-through-the-hub.md)). Every read leaves as a hub product's rows (`taji_robinhood_reads::market`, `reference_rows`), and every order arrives as a neutral `OrderIntent`.

## Constraints and limits

- **Rate budgets.** Every call is admitted on one of two per-login budgets in `McpSession`:
  - `rh-agentic-data`, 16 a second: bars, quotes, books and every other market read. A call over this budget is refused unsent.
  - `rh-agentic-account`, 5 a second: accounts, portfolio, positions, orders and every write. A read over this budget waits once for the second to free; a write goes into debt.
  - `rh-agentic-lists`, 6 a minute: a background list write (`McpSession::background`), charged with `rh-agentic-account` and refused, never waited for. The lane admits none while an order, cancel or order read-back runs, for 2 s after, or for 60 s after a throttle.

  A `RATE_LIMITED` answer or an HTTP 429 holds both budgets for `RATE_LIMIT_HOLD` (5 s), and nothing is re-sent; on a list write it holds the lists budget alone and pauses the lane 60 s, so it never holds an order. The 16/s figure is the highest rate measured clean, and 5/s is assumed. Both numbers are in [MCP rate limit](README.md#mcp-rate-limit).
- **The poller's spend.** At one tick every 500 ms, bars run 2 calls a second, quotes 2 a second a class (a chunk of 20 of at most 60 held, so each is asked every 1.5 s; one the window serves is not asked) and the book 1 a second: at most 7 a second. Options add at most 2 a second in the regular session. After a throttle the poller skips 10 ticks (5 s). After 30 consecutive failed polls the stream ends (`src/mcp/poll.rs`).
- **Idle connections.** The MCP host drops a connection left idle for 180 to 240 s. `WARM_EVERY` sends a `ping` every 120 s, and a warm never spends a grant.
- **Per-call caps.**
  - `get_equity_quotes`: 20 symbols. Above that, every row loses `closes`, and unknown symbols are dropped silently. `venue_reads::quotes` checks that each asked symbol came back.
  - `get_equity_price_book`: 4 symbols.
  - `get_equity_historicals`: 75 symbols (76 is refused, 2026-12-17) and 5,000 bars per symbol; Taji chunks a longer window.
  - `get_option_historicals` and `get_index_historicals`: 10 ids; the poller holds index quotes to 10 too.
  - `get_index_historicals`: the tool states 1,500 intervals. Taji chunks at the measured 1,440.
- **Account.** One Agentic account per grant, live only, cash or margin as its `get_accounts` row's `type` says. Equity and crypto are long only. Crypto routes on the numeric `rhs_account_number`, so an account row without one trades no crypto.
- **Orders.** These are the venue's rules, listed in the [coverage page](../../docs/reference/coverage/robinhood-agentic.md) and [Order handling](README.md#order-handling):
  - Sessions are `regular_hours`, `extended_hours` and `all_day_hours`. Outside regular hours only a plain limit is accepted.
  - `Pre` and `Post` alone have no venue word and are refused.
  - An option order is 1 to 4 legs in whole contracts, in the regular session or `regular_curb_overnight_hours`, never extended. A spread is one `place_option_order` of its legs: a limit at its net, sent as `price` with its `direction`. Opening more than one leg needs option level 3 on a margin or limited-margin account; the kernel refuses a spread below level 3.
  - An OCO goes over held shares only, in regular hours, one deep. A bracket's entry goes plain, and the kernel seats its nearest pair as that OCO once the entry is done, over the whole shares filled; any farther pair Taji holds (`SeatOnFill` in `substrate/taji-brokerage/src/residency.rs`).
- **Symbology.**
  - An equity is its ticker.
  - A crypto pair is dashed (`BTC-USD`, `taji_robinhood_reads::spell`).
  - An option is resolved from its OCC terms to Robinhood's instrument UUID through `get_option_instruments`, once per subscription. An index chain is spread over its sibling chains (`SPX`/`SPXW`, `NDX`/`NDXP`, `RUT`/`RUTW`).
  - An index is `$SPX`, resolved to its venue id.
- **Not served.** No forex, and no past quotes, trades or books (`src/offer.rs`); no tool answers them. A future or pair is served only as the charts and Taji's futures list carry it: with the window off, none; with it on, at most 15 futures' and 12 pairs' bars (5 and 4 a chart), one future's book and one pair's book at a time, 25 futures' quotes and trades, and 1m history of 8,000 rows a symbol. Any other ask goes to your other providers.

## Examples

**The session's first read, as sent.** From `plugins/robinhood-agentic/tests/egress/read.txt`, a golden recorded against a loopback upstream with synthetic credentials. Headers are trimmed and the synthetic tokens masked.

```
http POST /oauth2/token/
content-type: application/x-www-form-urlencoded
body grant_type=refresh_token&client_id=p1&refresh_token=p2&resource=https%3A%2F%2Fagent.robinhood.com%2Fmcp%2Ftrading

http POST /mcp/trading
authorization: Bearer p3
body {"id":2,"jsonrpc":"2.0","method":"initialize","params":{"capabilities":{},"clientInfo":{"name":"taji-robinhood","version":"0.1.0"},"protocolVersion":"2025-06-18"}}

http POST /mcp/trading
mcp-protocol-version: 2025-06-18
body {"jsonrpc":"2.0","method":"notifications/initialized"}

http POST /mcp/trading
body {"id":1,"jsonrpc":"2.0","method":"tools/call","params":{"arguments":{},"name":"get_accounts"}}

http POST /mcp/trading
body {"id":3,"jsonrpc":"2.0","method":"tools/call","params":{"arguments":{"symbols":["AAPL"]},"name":"get_equity_quotes"}}
```

`tests/egress/rotation.txt` shows the second grant sending the rotated refresh token, not the first one.

**An income read.** The Taji call is `GET /get/fundamentals?symbols=equity:AAPL&kind=income&provider=robinhood-agentic`. `market::income_calls` turns it into two `get_financials` calls, `period` `annual` then `quarterly`, each with `limit` 40. The answer frames, shaped as the tool's with their figures made up, from `plugins/robinhood-agentic/tests/fixtures/financials.json`, trimmed:

```json
{"annual": {"data": {"results": [{"symbol": "AAPL", "period": "annual", "financials": [
  {"fiscal_year": 2026, "fiscal_quarter": null, "period_end_date": "2026-09-26",
   "revenue": "400000000000.000000", "gross_profit": "200000000000.000000",
   "net_income": "100000000000.000000", "net_margin": "25.000000"}, …]}]}},
 "quarterly": {"data": {"results": [{"symbol": "AAPL", "period": "quarterly", "financials": [
  {"fiscal_year": 2026, "fiscal_quarter": 4, "period_end_date": "2026-09-26",
   "revenue": "100000000000.000000", …}, …]}]}}}
```

The kernel answers `provider: "robinhood-agentic"` with four rows, one per period. Each row has `symbol`, `period`, `fiscal_year`, `fiscal_quarter`, `period_end_date`, and numeric `revenue`, `gross_profit` and `net_income`. Decimal text becomes a number (`engine/crates/taji-trading/src/hub/agentic_tests/income.rs`).

**An equity OCO, as sent.** From the test body `an_oco_is_reviewed_then_placed_under_the_intents_ref` in `src/mcp/broker.rs`. A sell OCO over 10 held AAPL shares sends the review, then the place with the intent's `ref_id`:

```json
["review_advanced_order", {"account_number": "<ACCT>", "symbol": "AAPL", "side": "sell",
  "quantity": "10", "take_profit_limit_price": "120", "stop_loss_stop_price": "90",
  "time_in_force": "gtc", "market_hours": "regular_hours"}]
["place_advanced_order", {…the same…, "ref_id": "p1"}]
```

The place answers the group, its legs by id alone, as measured 2026-11-20:

```json
{"advanced_order": {"id": "p2", "contingency_type": "oco", "state": "new",
  "advanced_order_links": [{"order_id": "p3", "is_primary": false},
                           {"order_id": "p4", "is_primary": false}]}}
```

**The account as the kernel serves it.** A bound Agentic account in `GET /read/trading/book`, from `engine/crates/taji/tests/fixtures/wire/trading-book.json`, trimmed:

```json
{"brokerage": "robinhood-agentic", "arm": "live", "kind": "cash", "margin": null,
 "classes": ["equity", "option", "crypto"], "equity": "10000.00", "cash": "5000.00",
 "buying_power": "5000", "state": "bound", "id": "p1", "tail": "p2", …}
```

No live order exchange is captured. `TAJI_RH_CAPTURE_DIR` on the strategy's live-order walk would write one.

## Testing

- **Offline: `cargo test -p taji-robinhood`.** It needs no key and no network: every request is answered by `wiremock` or the egress harness. It covers:
  - the unit tests in each module;
  - the byte goldens in `tests/egress/`, which also assert that no order or agent tool name was sent;
  - `tests/official_schema.rs`: every listed tool is spellable or named as not Taji's, every emitted argument conforms to its `inputSchema`, and every declared property is sendable;
  - `tests/mcp_wire_shape.rs`.

  When Robinhood's tool list moves, refresh `tests/fixtures/tools-list.json` and the schema tests name each drift.
- **The hub against a fake Agentic.** `engine/crates/taji-trading/src/hub/agentic_tests/` covers chains, income and raw reads, and `engine/crates/taji-trading/src/arms.rs` tests the bind refusal and the absence of paper. Run them with `cargo test -p taji-trading --lib`.
- **Live, reads only.** `TAJI_LIVE_SIGNIN=1 cargo test -p taji-open --test robinhood_agentic_live -- --ignored --test-threads=1`. It runs the kernel's own sign-in once, so you complete the consent screen in your browser. Tokens stay in memory, and the tests check the hour tiers on SPY. Without the flag each test prints SKIP. `engine/crates/taji-open/scripts/vendor_live.sh` runs this leg with the others.
- **Orders.** There is no paper account, so no automated test places an order. Every order walk is live, during regular hours, with you present and giving a fresh yes.

## References

- [Agentic Trading overview](https://robinhood.com/us/en/support/articles/agentic-trading-overview/), fetched 2026-12-02
- [Onboarding an external agent](https://robinhood.com/us/en/support/articles/onboarding-an-external-agent/), fetched 2026-12-02
- [Trading with your agent](https://robinhood.com/us/en/support/articles/trading-with-your-agent/), fetched 2026-12-02
- [Robinhood Agents](https://robinhood.com/us/en/agentic-trading/), fetched 2026-12-02
- [MCP transports, 2025-06-18](https://modelcontextprotocol.io/specification/2025-06-18/basic/transports), fetched 2026-12-02
- [MCP authorization, 2025-06-18](https://modelcontextprotocol.io/specification/2025-06-18/basic/authorization), fetched 2026-12-02
- [RFC 7591, OAuth 2.0 Dynamic Client Registration](https://datatracker.ietf.org/doc/html/rfc7591), cited by the MCP authorization page
