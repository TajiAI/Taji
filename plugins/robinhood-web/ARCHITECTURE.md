# Robinhood Web: how it works

Robinhood Web is Robinhood's Legend page in a Chrome window Taji owns, read for its live 1-minute bars. Taji opens that window when you switch the provider on, shows it for your own sign-in, parks it off every screen, steers its one 1m chart to the symbol a chart of yours reads and takes the page's live `Candle` rows. It is a data source only, never a venue: it places and cancels no order and reads no account. Taji holds no Robinhood token and sends Robinhood no request of its own. The plugin is one Rust crate, `taji-robinhood-web` (`plugins/robinhood-web/`), and one helper program, `taji-robinhood-window` (`plugins/robinhood-web/window-helper/`), which starts your Chrome and relays its DevTools socket. The library crate `taji-robinhood-reads` (`plugins/robinhood-reads/`), which this page also covers, holds the decoders robinhood-agentic reads through.

## The vendor

**No published API.** Robinhood publishes no documentation for the page's md socket or for Legend's controls. Robinhood does not support driving its page this way, and it can stop without notice (the README says so; [0009](../../docs/decisions/0009-robinhood-web-ships-unofficial.md)). Every Robinhood fact on this page comes from the web app's own traffic, captured as HARs on 2026-11-04 and 2026-11-05 and audited panel by panel on 2026-11-06, and Taji's dated measurements in the README.

**The web app.** The web app is Robinhood Legend, reached at robinhood.com/legend after you log in on the web ([Get started with Robinhood Legend](https://robinhood.com/us/en/support/articles/get-started-with-robinhood-legend), fetched 2026-12-02). Robinhood names the feeds behind it ([Market data sources for Robinhood Legend](https://robinhood.com/us/en/support/articles/market-data-sources-for-robinhood-legend), fetched 2026-12-02):

- stocks and ETFs from Nasdaq Basic, NYSE BQT, Cboe One, MEMX and others;
- options from OPRA;
- futures from CME;
- crypto from "a mix of different exchanges".

**Hosts and environments.** Robinhood has one environment, live, with no paper or sandbox. The window is your real login on `robinhood.com` and the hosts its page calls. Taji's own requests go to none of them.

**Auth.** You sign in on `https://robinhood.com/login` in Taji's Chrome window, once; the session lives in Chrome's profile, `<state dir>/robinhood-window/profile`. The login page renders nothing without JavaScript (a fetch on 2026-12-02 returned an empty page). Taji never sees a password, a code, a cookie or a token: its client sends a closed list of DevTools methods and passes on only market-data frames and allowlisted response bodies ([K1](../../docs/architecture/constraints.md#k1-every-key-lives-in-the-vault-and-only-the-kernel-opens-it)).

**The page's md socket is dxFeed's dxLink.** Legend opens it, to `wss://api.robinhood.com/marketdata/streaming/legend/v2/`, protocol version `0.1-DXF-JS/0.5.1`; Taji reads its frames off the page and never dials it. dxLink runs one control channel (0) and numbered virtual channels, one `FEED` channel per event type:

1. `SETUP` negotiates the version and keepalive timeouts.
2. `AUTH` carries the token and is answered by `AUTH_STATE`.
3. `CHANNEL_REQUEST` opens a channel, answered by `CHANNEL_OPENED`.
4. `FEED_SETUP` names each channel's fields, data format and aggregation period.
5. `FEED_SUBSCRIPTION` adds and removes `{type, symbol}` entries; `reset` clears a channel's set.
6. Rows arrive as `FEED_DATA`, and either side sends `KEEPALIVE` to stay inside the other's timeout.

dxFeed documents the WebSocket API only at overview level ([dxFeed WebSocket API](https://kb.dxfeed.com/en/market-data-api/data-access-solutions/websocket.html), fetched 2026-12-02). Its protocol page on `demo.dxfeed.com` answered 400 to a fetch on 2026-12-02. The message order and the 60 s keepalive above are as tastytrade documents its own dxLink feed ([tastytrade: stream market data](https://developer.tastytrade.com/docs/guides/stream-market-data/), fetched 2026-12-02).

**dxFeed's event model**, which every row on the page's socket follows:

- *Candle symbols* carry attributes in braces. `{=m}` is one minute and `{=d}` a day. `tho=true` limits a candle to regular trading hours. Midnight alignment is the default, and `price` defaults to `last` ([CandleSymbol](https://docs.dxfeed.com/dxfeed/api/com/dxfeed/event/candle/CandleSymbol.html), fetched 2026-12-02). The futures root's `cfmc=category` attribute is not on that page; it is read off the web app's HAR.
- *A `Candle`* carries `time`, `sequence`, `count`, OHLC, `volume`, `vwap`, `impVolatility` and `openInterest`. Its `eventTime` is zero on live network events ([Candle](https://docs.dxfeed.com/dxfeed/api/com/dxfeed/event/candle/Candle.html), fetched 2026-12-02).
- *`eventFlags`* are bits: `TX_PENDING` 1, `REMOVE_EVENT` 2, `SNAPSHOT_BEGIN` 4, `SNAPSHOT_END` 8 and `SNAPSHOT_SNIP` 16 (more data exists but will not be sent). A snapshot is delivered as one transaction from its begin to its end or snip ([IndexedEvent](https://docs.dxfeed.com/dxfeed/api/com/dxfeed/event/IndexedEvent.html), fetched 2026-12-02). Robinhood's end marker is `10` or `18`: end or snip with the remove bit set, the row's prices `"NaN"`.
- *An `Order`* names its book by `source`. `NTV` is "NASDAQ Total View", `GLBX` is "CME Globex", and `AGGREGATE` is the "Aggregate order book (futures depth and NASDAQ Level II)" ([OrderSource](https://docs.dxfeed.com/dxfeed/api/com/dxfeed/event/market/OrderSource.html), fetched 2026-12-02).

**Account and entitlement model.** The page's, and so your account's: what you see in Legend is what it streams. Legend holds at most 8 layouts, and Taji needs one of its own. Taji probes no plan.

**Stated limits.** Robinhood states no rate limit and no per-socket symbol cap. The window's own numbers are under [Constraints and limits](#constraints-and-limits).

### Offered, not read

What Taji reads, down to each field it fills, is [`docs/reference/coverage/robinhood-web.md`](../../docs/reference/coverage/robinhood-web.md). Taji used to read most of the rest below itself, through a client of its own holding your sign-in, and no longer does: the window serves live 1-minute bars alone, for now (history, quotes, chains and depth are a later release). Robinhood publishes no docs for any of it, so each line is what a recorded row or a dated probe held; the client, its tests and its walk are in git history before this change.

| Offered | Socket or endpoint | Evidence, date |
|---|---|---|
| The token grant and the streaming token: a browser login's refresh token and `device_token`, `POST oauth2/token/` with `grant_type=refresh_token`, `scope=internal`, the web `client_id` and `expires_in=734000` (about 8.5 days, single-use, rotating); the dxLink token `GET marketdata/token/v1/?session_id=<uuid>&session_type=blackwidow`, `ttl_ms` as text (`"14400000"`); the socket upgrade authenticates by `Sec-WebSocket-Protocol: bearer, <access>` and `Origin: https://robinhood.com` | `api` `oauth2/token/`, `marketdata/token/v1/`, the md socket upgrade | the 2026-11-04 HAR; not the agentic token, neither works on the other's API |
| Orders, positions, account panels and the account-event socket | `wss://api-streaming.robinhood.com/wss/connect`, the account REST | never read: the manifest's `about` says no orders |
| Quotes and trades off the md socket: `Quote`, `Trade` and an equity's `TradeETH` rows at an aggregation of 0.25 s (`Greeks` 1 s), `FULL` data format; a `Quote`'s `bidSize` and `askSize` and a non-equity `Trade`'s `size` unmeasured in unit (an equity's `Trade` `size` is shares of a conflated last-sale feed, 15-52% of volume, measured 2026-12-11); a `Trade`'s `dayVolume`; closed market, `Trade` and `Quote` are silent; a missing number is `"NaN"` | md socket | the 2026-11-04 HAR, the SPX option page's HAR 2026-12-03; 2026-11-06 `CELL` rows (equity `Quote` 137, 73 ms, 251 ms median gap; future 240, 73 ms, 250 ms; crypto 113, 73 ms, 270 ms) |
| Depth: `Order` events by `source`, `NTV` for an equity, `AGGREGATE` for a pair and `GLBX` for a future, one row per order keyed by `index` (a 17-digit string), a snapshot opened by flag `4` and closed by `10`; a joined book re-asks its snapshot | md socket `Order` | AAPL 2026-11-06: about 32,200 orders a frame at 3.1 frames a second over 30 s; `crypto:BTC/USD` 2026-11-07: 89 frames in 30 s, 2,000 `bid` and 2,000 `ask` levels each, about ±30% of the mid; Nasdaq's overnight book arrives unsized (2026-11-06) |
| Bar history: every chart's bars are `Candle` snapshots asked twice, the visible window and `fromTime: 10000000000`, newest first, flag `4` begins, `10` ends and `18` ends snipped; a subscription answers at most 8,000 candles; reach by interval: 1m 43 days, 5m 89 days, 30m 89 days, 1h and 4h 285 days, 1d from the listing (AAPL from 1995, BTC from 2018-03-17); `tho=false` keeps every session; a daily candle's `time` is 00:00 UTC; NVDA's 2024-06-07 daily close is split-adjusted; a future's daily close is CME's settlement; a listed contract's 5m starts 2026-09-28 | md socket `Candle`, symbols as `AAPL{=m,tho=false,a=m}`, `.NFLX260618C95`, `BTC/USD:CXBITS`, `/MNQZ26:XCME` | 2026-11-05 HAR (488 requests, no REST history), probes 2026-11-06 to 2026-11-08 |
| Equity and index statistics: `Configuration` `{type=optstat}`, one row of `iv`, `hv`, `ivPercentile`, `52wIVHigh`, `52wIVLow`, `callVolume`, `putVolume`, `putCallRatio`; a daily `Candle`'s `impVolatility` is its `iv` and equalled `Underlying.volatility` (SPY and SPX, 251 rows each, 2026-12-03) | md socket `Configuration`, `Candle` | the SPX option page's HAR, 2026-12-03; SPY probe 2026-12-04 |
| Live chain: each contract's `Quote`, `Trade`, `Greeks` and `Summary` on its option spelling `.NFLX260618C95`; one socket held 8 `SPXW` expiries at 40 contracts each, 320, every one with IV, delta and open interest; one socket held 1,000 symbols with no refusal; `Summary`'s `dayId` and `dayClosePriceType` (SPY's close typed `FINAL` by 16:54 ET on 2026-12-04); `Underlying` and `Series` states `iv`, `call_volume`, `put_volume` and `expiry_iv` | md socket `Quote`, `Trade`, `Greeks`, `Summary`, `Underlying`, `Series` | the SPX option page's HAR 2026-12-03; probe 2026-12-04 about 12:30 ET |
| Futures: `arsenal/v1/futures/products` (`id`, `symbol`, `displaySymbol`, `activeFuturesContractId`) and `contracts?productIds=<id>` (the listed contracts and at most one just expired); a front continuous (`/MNQ:XCME{=m,tho=false,a=m,cfmc=category}`) is the root's stitched, unadjusted series rolling on CME's roll date, its quotes and book the front contract's | `api` `arsenal/v1/futures/*`, md socket | the 2026-11-05 HAR; `continuous:@MNQ` stated `MNQZ26` until 2026-12-18 (2026-11-07) |
| Point quotes and reference: `marketdata/quotes/`, `marketdata/indexes/values/v1/`, `marketdata/options/`, `marketdata/forex/quotes/` (no sizes), `instruments/` (`list_date`, `market`, `tradable`, `internal_halt_*`), `indexes/` (33 rows, `simple_name`, `description`), `options/chains/`, `options/instruments/`, `marketdata/fundamentals/<id>/`, `marketdata/earnings/` (`call`, `report.time`), nummus `currency_pairs/` (140 pairs; a pair's day open, high, low, volume and mark) | `api`, `nummus` REST | probes 2026-11-06; SPX's index value took 4 to 32 `GET`s a second, all 200, no rate header |
| News: `dora` `feed/instrument/<id>/` (a story's `authors`, `related_assets`, `popularity`, `content_type`) | `dora` | probe 2026-11-06 |
| Mark candles (`price=mark`): at most 14 days | md socket `Candle` | SPY, 2026-04-14 |
| `quotes/historicals/`: it gave wrong intraday candles against other providers | `api` `quotes/historicals/` | SPY 5m, 2026-04-15 |
| `indexes/closes/v1`, `marketdata/options/chains/stats/v1/` (expected move), short interest, `Profile`, scanner (`beacon/scan`), the AI digest and `bonfire` search, `forex/fundamentals`, `forex/historicals`, `forex/estimated_price`, `marketdata/halts`, `equities/ssr`, bonfire `warnings`, arsenal `trading_sessions` and `atc_schedule` | `api` REST, md socket | the HAR audit, 2026-11-06; `beacon/scans` rows `{activeScanConfiguration,conversationId,id,title}` |
| Analyst ratings: the web app shows none | none | the web app, 2026-11-06 |

## Code map

Read `plugins/robinhood-web/src/window/mod.rs`'s `//!` first, then `Shared` and `run`.

**`plugins/robinhood-web/`:**

- `plugins/robinhood-web/taji-plugin.toml`: the manifest, with one `[[sources]]` and one `[[sidecars]]` row, `window`, running `taji-robinhood-window`. It has no `[[link]]`: the provider is a switch.
- `plugins/robinhood-web/Cargo.toml`: crate `taji-robinhood-web`.
- `plugins/robinhood-web/src/lib.rs`: `Plugin` (registers the source), `ID` and `provider()`.
- `plugins/robinhood-web/src/source.rs`: `RobinhoodWeb`, the `Source` impl: `FACTS` (one `static`), `seat`, `switch` (starts and stops the window), `down`, `reopens` and `reopen`.
- `plugins/robinhood-web/src/window/mod.rs`: `Shared`, one task per switch-on: the helper's launch, the page flow, the health (`Health`) and its words, the retries. Start at `run`.
- `plugins/robinhood-web/src/window/cdp.rs`: the only way the plugin talks to Chrome: `Method`, a closed list of DevTools calls, and the checks each passes (`reduce`, `body_allowed`, `url_ok`, `key_ok`).
- `plugins/robinhood-web/src/window/legend.rs`: steering Legend by role and accessible name, each click against a closed list (`NEVER`, `clickable`) and hit-tested first.
- `plugins/robinhood-web/src/window/tap.rs`: what the page's own traffic says: its live `=m` rows, whether the page is visible, the latest layouts.
- `plugins/robinhood-web/src/dxlink.rs`: the dxLink frame and candle row decoders the tap reads.
- `plugins/robinhood-web/src/offer.rs`: `OFFER`, what the web app asks per class, for coverage.
- `plugins/robinhood-web/window-helper/`: `taji-robinhood-window <profile dir> <port>`: starts your Chrome on a fixed DevTools port, checks the listener is that Chrome and relays one WebSocket as lines on stdin and stdout.
- `plugins/robinhood-web/ui/mark.svg`: the provider's mark.

**Outside the crate:**

- `engine/crates/taji-open/src/lib.rs`: adds `taji_robinhood_web::Plugin` to Open's kernel.
- `engine/crates/taji-open/ties/src/lib.rs`: `BUILD`, the robinhood-web rows of the seat, listing and live-bar rankings.
- `engine/crates/taji/src/wire/settings.rs`: `data_off`, which lists an `opt_in` provider until its `data.<id>` is `true`.
- `ui/src/connections/`: the Connections row, its switch and its Reopen.

### `taji-robinhood-reads`

`plugins/robinhood-reads/` is a library with no manifest and no README. It registers nothing and does no I/O of its own. Robinhood's agentic MCP tools and its web REST paths answer the same bodies: agentic's tool frame carries under `data` what web's `GET` returns bare. It was written for both transports; only agentic reads through it now. Its users:

- `taji-robinhood` (`plugins/robinhood-agentic/`);
- `taji-trading`'s tests (a dev-dependency), which decode agentic frames with it.

Its files:

- `plugins/robinhood-reads/src/lib.rs`: `spell` (an item as agentic's tools name it, a pair dashed `BTC-USD`), `point_row` and `quote_row` (a quote body as a `Pair`, the last print beside the book), `earnings_json` and `earnings_reach`, `DETAILS_FROM`, and `reference_rows`, the mappers to `reference` rows (`fundamentals_rows`, `earnings_rows`, `details_rows`, `details_of`, `frames`). Start here.
- `plugins/robinhood-reads/src/frame.rs`: the tool frame's vocabulary, its envelope, `data`, `McpError` and the rate-limit text test. Agentic uses it.
- `plugins/robinhood-reads/src/market.rs`: the body decoders, each row stamped `ts_utc`. They cover quotes (`equity_quote_row`, `decode_option_quotes`, `decode_index_quotes`, `decode_crypto_quotes`), chains (`decode_option_chains`, `decode_option_instruments`, `join_chain`), fundamentals, search, currency pairs and tradability. Also here: the raw formats (`CHAINS_FORMAT`, `FUNDAMENTALS_FORMAT`, `EARNINGS_FORMAT`, …) and `raw_of`.
- `plugins/robinhood-reads/src/chain.rs`: one chain read composed over a transport. A provider implements `ChainCalls` (`spot`, `listing`, `instruments`, `quotes`, `held`), and `chains_raw` and `chain_answer` do the rest. Agentic's is `AgenticChain` in `plugins/robinhood-agentic/src/source/chain.rs`.
- `plugins/robinhood-reads/src/earnings.rs`: one decoder for the earnings body shared by `get_earnings_results` and `get_earnings_calendar`.

## How it plugs into Taji

**SDK traits.**

- `taji_plugin::Plugin` (`plugins/robinhood-web/src/lib.rs`) registers one source.
- `taji_plugin::vendor::Source` is `RobinhoodWeb` (`plugins/robinhood-web/src/source.rs`): `facts`, `seat`, `switch`, `down`, `reopens`, `reopen`.

It implements no `VenueReads`, `ExecutionOps` or `ReconcileOps`, and no `VenueFacts`. Its `OFFER` (`plugins/robinhood-web/src/offer.rs`, `FACTS.offer`) is what the web app asks, as no spec is published, and feeds its [coverage page](../../docs/reference/coverage/robinhood-web.md). The measured behaviour is the README's.

**`FACTS`** (`plugins/robinhood-web/src/source.rs`):

- `seat: Seat::Keyless` and `opt_in: true`: the provider is off until `data.robinhood-web` is `true`, and no key is asked or stored.
- `reads`: live bars for equity, crypto and future, nothing else.
- `capacity: 1`: one symbol at a time, the window's one chart.
- `bars_cap`: 1m over the three classes.
- `offer: OFFER`, the rows that are true of those bars.

**The switch.** `ui/settings/set data.robinhood-web true` is the one on, the Connections switch posts it. The hub tells the source it is read (`Source::switch(on)`, at the end of `Hub::file` and from `Hub::data_off`, a level told again with the same value):

1. On: `down` becomes "starting", and a task is spawned unless one runs. It launches the helper through the sidecar supervisor, which starts Chrome on the profile, and waits for the page at a Legend layout or at the login; at the login it shows the window and waits for you. Once a layout loads it parks the window and turns the tap on.
2. Off: the task is aborted. Dropping it drops its `Run`, and the supervisor closes Chrome. `down` and the logged health clear and one line `robinhood-web: window off` is logged. The profile stays.
3. Each health change calls `Cx::moved`, so `data/liveness` is framed with its `down` (`provider`, `reason`, `reopen` and `state`: `starting`, `sign_in`, `retrying`, `stopped`). The hub passes a down provider over, and Connections shows the reason.
4. `link/data/reopen` retries at once, and while signed out brings Taji's page forward. The hub refuses it (409 `not_reopenable`) for a provider that is off or not seated.

**Where it ranks** (`engine/crates/taji-open/ties/src/lib.rs`, `BUILD`): its seat, listing and live-bar rows alone. The order of the live 1m bars is [`docs/reference/coverage/ranks.md`](../../docs/reference/coverage/ranks.md), generated off the ties.

**Surfaces:**

| Taji surface | Vendor call | File and entry |
|---|---|---|
| `GET /ws/market` `product: "bars"`, 1m live | the page's own `Candle` `<sym>{=m,tho=false,a=m}` rows, the chart steered to `<sym>` | `plugins/robinhood-web/src/window/mod.rs` `run`, `tap.rs` |
| `GET /read/data/liveness` `down` | none: the window's health | `plugins/robinhood-web/src/window/mod.rs` `Health`, `Source::down` |
| `POST /verb/link/data/reopen` | none: a new page or Chrome, or `Page.bringToFront` while signed out | `plugins/robinhood-web/src/window/mod.rs` `Shared::reopen` |
| `POST /verb/ui/settings/set` `data.robinhood-web` | none: starts or ends the task | `plugins/robinhood-web/src/source.rs` `switch` |

**One read, wire to window and back.** A chart asks `GET /ws/market` for `equity:AAPL` bars at 1m with the switch on:

1. The hub ranks robinhood-web among the providers whose live bars it reads and subscribes its seated stream to `AAPL`.
2. The window task sees the held symbol and steers Legend's one 1m chart to it by named clicks and keys from the closed set (`legend.rs`), confirming the steer through the tap.
3. The page's md socket sends `Candle` frames for `AAPL{=m,tho=false,a=m}`; Chrome's DevTools events carry them through the helper's stdout to the tap, which decodes them to rows (`dxlink::candle`).
4. The stream hands each row to the hub as the forming bar; another provider's history covers what came before.

**One order.** There is none. `Method` is a closed list with no `Runtime.*`, `Fetch.*`, cookie or emulation call, `key_ok` sends no key with Shift or Option, and `clickable` refuses any control named buy, sell, order, trade, ladder, position, account, auto-send or delete (`refusals_write_nothing` and `urls_and_keys_are_checked` in `plugins/robinhood-web/src/window/cdp.rs`).

## Why it is built this way

- **The window alone.** Taji holds no Robinhood token and sends Robinhood no request of its own: the session is your Chrome's, in a profile on disk, and the plugin only reads the page's frames ([0005](../../docs/decisions/0005-no-key-reaches-a-client.md), [0009](../../docs/decisions/0009-robinhood-web-ships-unofficial.md)). The direct client, its captured sign-in and its environment switch are gone.
- **Off until you turn it on.** A Chrome window appears and a Robinhood session runs, so `FACTS.opt_in` keeps `data.robinhood-web` unset or false until you say so; the default lives in the provider's facts, never in a settings key or a hard-coded id.
- **The task lives while the source is read.** The hub tells the source (`Source::switch`) rather than not seating an off provider, which would change seating for every provider; the orders' receiver is held in a `tokio::sync::Mutex` so a second task after an abort still gets it.
- **The first wait ends at the login too.** The sign-in window appears within about 2 s of the switch, not after the layout wait.
- **The profile stays when the switch goes off.** The next switch on needs no sign-in. A sign-out that removes it is a later act.
- **Plain keys and named clicks only.** Legend's trading hotkeys need Shift or Option, and the window is signed in to an account that can trade, so the fence is the plugin's own code ([O4](../../docs/architecture/constraints.md#o4-no-plugin-places-an-order-on-its-own-a-pane-stages-one-and-asks-and-you-send-it)).
- **A `Candle` row is the whole bar.** Each live row goes out as the forming bar. Nothing replays across a restart: a missed minute is history's to fill, from another provider.
- **A front continuous future is the root's stitched series.** Robinhood's root is unadjusted and rolls on CME's roll date; Taji follows the web app's chart for it.

## Constraints and limits

**One symbol at a time.** `capacity: 1`: Legend's one 1m chart.

**Timers.** The page flow's waits are constants at the head of `plugins/robinhood-web/src/window/mod.rs`: `SIGN_IN` 20 s, `LAYOUTS` 20 s, `FRONT` 15 s, `NEW_LAYOUT` 10 s, `SEEN` 30 s, `READY_TICK` 5 s, `STEER_GAP` 3 s and `CONFIRM` 6 s. A closed or drifted window retries after 5 s, 15 s, 60 s, then every 300 s, and a life ready for 600 s resets the waits. The DevTools port is picked once per install from 10000 to 32767. The helper gives Chrome 20 s to open its port and 5 s to end after `Browser.close` (`window-helper/src/main.rs`).

**Errors.** The helper exits 3 when Chrome ends or its socket closes (Chrome closed with it) and 4 when the port is taken or not Chrome's. A layout cap waits for Reopen alone. A drifted page says why in its `down`.

**Refusals.**

- Live bars are 1m only.
- A continuous later than the front is refused, since only the front trades.
- A continuous's quotes and book belong to the next provider.
- Everything but live bars is refused: history, quotes, chains, depth and reference come from the other providers.

**Entitlements.** Your account's.

## Examples

**The window's words.** From `plugins/robinhood-web/src/window/mod.rs`'s tests, a window started while signed out says, in order, as `Shared::down`:

```text
Robinhood's window is starting
Sign in to Robinhood in Taji's Chrome window
```

**A wire read served by robinhood-web.** No capture yet. A kernel with the switch on and a signed-in window makes one: a `GET /read/data/liveness` while signed out (its `down`), then a `GET /ws/market` bars frame after sign-in.

## Testing

**Offline, no key, no network.** Every test answers from an in-process fake: a fake helper, a fake Chrome and a paused clock.

```sh
cargo test -p taji-robinhood-web
cargo test -p taji-robinhood-window
cargo test -p taji-robinhood-reads
```

The hub's ranking and composition tests live in `taji-trading`: `cargo test -p taji-trading --lib hub::`. The rank is checked by the generated `docs/reference/coverage/ranks.md`.

**On a kernel.** There is no scripted walk. Start a kernel on fresh state (`FRESH=1 make dev`, never your own Taji), switch Robinhood Web on in Connections and sign in in the window it opens; a 1m chart then reads Robinhood Web, and the switch off ends the `taji-robinhood-window` and Chrome processes of that state dir. It needs Google Chrome and a Robinhood login; there is no key.

**Against Robinhood.** `tests/live.rs` builds the plugin as a kernel does, its supervisor a launcher of the helper, on a state dir of its own whose profile a person signed in to by hand: the switch on, one SPY 1m bar within 90 s, the switch off, then the helper and the profile's Chrome gone within 10 s. Without `TAJI_ROBINHOOD_WINDOW_STATE` it is SKIP.

```sh
cargo build -p taji-robinhood-window
TAJI_ROBINHOOD_WINDOW_STATE=<dir> cargo test -p taji-robinhood-web --test live -- --ignored --test-threads=1
```

## References

- [Market data sources for Robinhood Legend](https://robinhood.com/us/en/support/articles/market-data-sources-for-robinhood-legend), fetched 2026-12-02.
- [What's Level II Market Data?](https://robinhood.com/support/articles/level-ii-market-data), fetched 2026-12-02.
- [Get started with Robinhood Legend](https://robinhood.com/us/en/support/articles/get-started-with-robinhood-legend), fetched 2026-12-02.
- [Robinhood login](https://robinhood.com/login), fetched 2026-12-02: renders nothing without JavaScript.
- [dxFeed WebSocket API](https://kb.dxfeed.com/en/market-data-api/data-access-solutions/websocket.html), fetched 2026-12-02.
- [dxFeed CandleSymbol](https://docs.dxfeed.com/dxfeed/api/com/dxfeed/event/candle/CandleSymbol.html), fetched 2026-12-02.
- [dxFeed Candle](https://docs.dxfeed.com/dxfeed/api/com/dxfeed/event/candle/Candle.html), fetched 2026-12-02.
- [dxFeed IndexedEvent (event flags)](https://docs.dxfeed.com/dxfeed/api/com/dxfeed/event/IndexedEvent.html), fetched 2026-12-02.
- [dxFeed OrderSource](https://docs.dxfeed.com/dxfeed/api/com/dxfeed/event/market/OrderSource.html), fetched 2026-12-02.
- [tastytrade: stream market data](https://developer.tastytrade.com/docs/guides/stream-market-data/) (a dxLink message sequence and keepalive), fetched 2026-12-02.
