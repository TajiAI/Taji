# Robinhood

Your Robinhood account, reached through the tools Robinhood gives agents: market data, account reads and orders.

## Before you link

Nothing to type: you approve Taji on Robinhood's page in your browser. You need Robinhood's separate Agentic account, which you fund.

### Fees

The standard retail schedule; the agentic-trading page discloses no agent-specific fee.

| Class | Per order | Per share | Per contract | Regulatory pass-through | Source URL | As of |
|---|---|---|---|---|---|---|
| Equity | $0 | $0 | — | SEC $20.60 per $1,000,000 principal (sells), FINRA TAF $0.000195/share (sells, cap $9.79), CAT $0.000003/listed share | cdn.robinhood.com/assets/robinhood/legal/RHF+Fee+Schedule.pdf | 2026-09-17 |
| Equity option | $0 | — | $0 | TAF $0.00329/contract (sells), ORF + OCC clearing $0.04/contract combined, CAT $0.0003/contract | cdn.robinhood.com/assets/robinhood/legal/RHF+Fee+Schedule.pdf | 2026-09-17 |
| Index option | $0 | — | $0.50 non-Gold, $0.35 Gold | plus index-options exchange fees (separate page, not fetched) | cdn.robinhood.com/assets/robinhood/legal/RHF+Fee+Schedule.pdf | 2026-09-17 |

SEC fee: passed through on sells ("Regulatory Fee: $20.60 per $1,000,000 of total principal amount of sale", collected "to offset various charges assessed on us directly or indirectly by the Securities & Exchange Commission"), `cdn.robinhood.com/assets/robinhood/legal/RHF+Fee+Schedule.pdf`, printed 2026-12-09, read 2026-12-12; declared as `Levy::Sec31`.

## Link

Start `robinhood-agentic` (every order on this account is real money and waits for your approval per the account's setting) from Connections in the window, or run `taji link robinhood-agentic`.

### Linking

Fetched 2026-11-18. `yours`: needs a password, code or money.

| Step | Opens | Controls | Needs |
|---|---|---|---|
| `account` | `https://robinhood.com/us/en/agentic-trading/` (QR / **Get started** to mobile app); `https://robinhood.com/us/en/support/articles/agentic-trading-overview/`, `https://robinhood.com/us/en/support/articles/setting-up-an-agent/`, `https://robinhood.com/us/en/support/articles/onboarding-an-external-agent/` | Needs an individual investing account in good standing; full setup (**Agents**, **Get started**) is in the **Robinhood mobile app** (web Agentic accounts have limited usability) to open and fund a separate **Agentic account** (or prompted during external agent onboarding). Exact open/fund menu and field labels: unsourced | yours: password, code, money (funding) |
| `sign_in` | Registers public PKCE client (`scope=internal`, `token_endpoint_auth_method="none"`) at `https://agent.robinhood.com/oauth/trading/register`, opens `https://robinhood.com/oauth` (`https://robinhood.com/login` if signed out), exchanges at `https://api.robinhood.com/oauth2/token/`, checks `agentic_allowed` on `https://agent.robinhood.com/mcp/trading` (`no_agentic` if 0, `many_agentic` if >1; `plugins/robinhood-agentic/src/link.rs`) | `https://robinhood.com/login` (fetched 2026-11-18): **Email**, **Password**, **Keep me logged in for up to 30 days**, **Log In**, **Continue with Google**, **Continue with Apple**, **Log in with passkeys**, **I need help** / **Need help?**; 2FA **verification code** (SMS/authenticator) or device approval (`https://robinhood.com/us/en/support/`, same day). Consent button labels on `https://robinhood.com/oauth`: unsourced | yours: password, code (2FA) |

## What you get

Your Agentic account's balance, positions and orders, and placing them: every order on this account is real money and waits for your approval per the account's setting. What it serves, field by field: [Robinhood Agentic coverage](../../docs/reference/coverage/robinhood-agentic.md); what it could serve: [Offered, not read](ARCHITECTURE.md#offered-not-read).

## Behaviour and limits

Measured 2026-08-21 to 2026-12-17; each entry carries its own date.

### The Robinhood Legend window

An option on this plugin, off until you turn it on in Connections: a future's quotes, trades, book and bars, a crypto pair's book and bars and an equity's book, read from Robinhood's Legend page in a Chrome window Taji keeps for you, off Taji's three Legend charts: each a main symbol and up to 9 comparisons. A future's bars come live and as history at each interval, 8,000 rows a symbol and interval, and so do a pair's. Its option chain streams a live chain's contracts in view, option prints and statistics and an equity's live statistics; its asset insights widget gives an equity's news; a chart's search lists futures. Off the rows of two watchlists Taji keeps on your account, "Taji" and "Taji 2", it also streams the prints of up to 20 equities, 20 indexes and 20 crypto pairs, and an equity's quotes while Legend draws its row. It places no order and Taji sends Robinhood no request of its own through it. It is not officially supported by Robinhood and can stop without notice ([0009](../../docs/decisions/0009-robinhood-window-ships-unofficial.md)); the MCP serves everything else, and every ask it cannot serve goes to your other providers.

To turn it on you need Google Chrome and a Robinhood login:

1. Switch Robinhood Legend on in Connections, or have your agent set `data.robinhood-agentic.window` to `true` (`ui/settings/set`).
2. Taji opens its own Chrome window on Robinhood's sign-in within a few seconds. Sign in there once: the row reads "Sign in to Robinhood in Taji's Chrome window" until you do.
3. Taji parks the window off every screen and keeps it running. Do not close it; Taji reopens it if it ends.

The window's profile is `<state dir>/robinhood-window/profile`, so the next start needs no sign-in. Taji holds no Robinhood password, cookie or token for it: the session is Chrome's, in that profile ([Security](../../docs/architecture/security.md)). Switch it off and Taji closes its Chrome; the session stays in the profile, and Robinhood's own device list ends it. Sign out of Legend in Connections, with the option off, deletes the profile once Taji's Chrome has exited (within 10 s, else it deletes nothing and says so), and the next start asks for a sign-in again and finds the same layout.

What a pane or the Connections row says, and what happens next. A refused symbol goes to your other providers; the last three rows pause every pane.

| It says | Why | Next |
|---|---|---|
| "Robinhood Legend does not list /ZN" | Legend's search has no such symbol | searched again after 5 minutes |
| "Robinhood Legend's chart is showing /MES for another pane" | the first chart gives one symbol at a time its book, quotes and trades | free once that pane closes |
| "Robinhood Legend's charts all hold live 1m bars" | history at another interval needs a chart with no live bars | free once enough bars panes close |
| "Robinhood Legend's chart is reading 1h history" | history is read at one interval at a time, 1 minute aside | free once that read is answered, 30 s at most |
| "Robinhood Legend is hidden and cannot switch symbols" | Chrome slowed the page | what is held streams on; a new symbol is refused until it is back |
| "Robinhood Legend changed: …" | a switch missed three times in a row, a chart did not take its interval, or a control Taji may not press was in the way | Taji restarts the window after 5 s, 15 s, 60 s, then every 300 s |
| "Robinhood Legend's market data went silent" | no row or keepalive for 120 s, and 60 s more after a reload | the same |
| "A dialog in Robinhood Legend did not close on Escape: close it in Taji's Chrome window, then reopen" | Legend asks you something | you close it, then Reopen |

How the three charts are shared is in [How it works](ARCHITECTURE.md#the-legend-window).

- The window shows the sign-in at 80, 80 and 1280 by 900 while you are signed out, and parks at 100000, 100000 once a layout loads, and is parked again each tick if it moved. It is never minimized. A web page Legend opens in a new tab goes to your own Chrome and closes in Taji's window; any other (a `blob:`, `data:` or blank page) only closes.
- Its words, on `data/liveness` `down` with a `state` that says who acts (`starting`, `sign_in`, `retrying`, `stopped`): "Robinhood's window is starting", "Sign in to Robinhood in Taji's Chrome window", "Robinhood's window is hidden, so Taji cannot switch symbols", "Taji's Robinhood Legend layout is not in front", "Robinhood Legend's market data went silent", "Taji steered Robinhood Legend's chart back 10 times in 30 minutes and stopped: reopen to steer again", "A dialog in Robinhood Legend did not close on Escape: close it in Taji's Chrome window, then reopen", "Robinhood Legend changed: <why>" and "Robinhood's window closed". The steer-backs and the dialog are `stopped`: they wait for Reopen alone.
- Taji retries a closed or drifted window after 5 s, 15 s, 60 s, then every 300 s; a window ready for 600 s starts the waits over. Reopen, or `link/data/reopen`, retries at once; while you are signed out it brings the window forward. A page with no market-data row or keepalive for 120 s is reloaded once, and 60 s more of silence retries as above. A sign-out while running shows the sign-in again.
- The charts carry up to 15 futures' and 12 pairs' bars (5 and 4 a chart, its main and comparisons); the first chart, the one with Level 2, one future's quotes, trades and book and one pair's book at a time (further futures' quotes and trades ride Taji's futures list, below), and an equity's book (Robinhood's Nasdaq TotalView, shown as one venue) while that equity is its main, else the MCP's; a symbol past those goes to your other providers, naming the one the first chart shows. A 1-minute history ask for a future or pair no chart carries steers one there, waits up to 30 s for its bars and keeps it a minute; with the window down it is refused at once. History at another interval takes a chart no live bars ride, set to that interval through the MCP, and is refused at once while every chart carries live bars. Hidden, the window streams what it holds and refuses only a new chart symbol, naming why. Taji switches a chart or a comparison at most 20 times a minute and 1000 a day, all charts together, the Level 2 reload included, and refuses the next, naming when it can again.
- Taji puts Level 2 on its first chart through the MCP (one add, then one reload of the page) at each start that finds it missing, before any switch. If it is not there after a second try the row reads "Legend's chart has no Level 2". Another layout in front is steered back to Taji's at once; ten steer-backs (the page back off Taji's layout or symbol) in 30 minutes stop steering until Reopen. One Escape closes a Legend dialog; one that stays stops the window as needing you and shows it.
- Legend holds 8 layouts and Taji needs one of its own, named "Taji": the one whose id Taji kept, else your layout named "Taji", else one Taji builds. Taji finds them through the MCP and names its layout "Taji" again if it reads otherwise; delete it and Taji builds another. A full account stops at "Robinhood Legend holds 8 layouts: delete one; Taji will retry".
- Taji's layout holds its three charts, each unlinked, two full-height watchlist widgets, one on each of Taji's lists, an option chain and an asset insights widget, the last two unlinked, and a watchlist widget on Taji's "Taji futures" list. A future your panes hold quotes or trades of, past the one the first chart shows, takes a row there: Taji makes the list through the MCP, which takes no future, so it adds and removes each row in the window (the widget's Add symbol, Futures, the continuous row), at most 25 rows, all drawn, sharing the lists' 6 writes a minute, and removes a row once nothing holds it. A contract whose row Legend does not stream within 30 s (a back month: the row streams the front), whose add missed three times (tried again after 5 minutes), or with no room goes to your other providers. Every 5 s Taji adds the symbols your panes hold to those lists, prints first, through the MCP, at most one write each 10 s, 6 a minute and 200 a day, never while an order is in flight or within 2 s of one; it removes only its own rows, only for room, and never your rows, which count against the room. It reads each list back every 5 minutes. A list you delete is made again at most once a day and picked again in the watchlist widget that showed it, through that widget's list chooser; a list never made while the layout already holds two watchlists is made and picked into one on another list. A print with no room, or whose row Legend does not draw, goes to your other providers: "Taji's Robinhood watchlists are full", "Robinhood Legend is not drawing this symbol's row". While ready, the row may carry a note: a list no watchlist shows, a watchlist that draws none of its rows or was deleted twice in a day, one drawing fewer rows than it holds, Robinhood pausing the writes, or the 200-a-day cap. An equity's quote comes from its row while the row is drawn and updated within 30 s, and is polled otherwise; crypto and index quotes are always polled and never take a row.
- Taji's layout also holds an asset insights widget, unlinked from the chart. An equity's news is its feed: a `news` ask for one symbol answers from the feed Legend loaded for it within 5 minutes, else switches that widget to the symbol once (on the chart's budget, after any chart switch) and waits up to 10 s: the feed's 10 stories, the newest first where the ask's `limit` is fewer; a past time is refused ("news is now-only on robinhood-agentic"), as is a hidden window, the cap or a feed that does not come, naming why, and your other providers answer. A crypto pair's `details` switch it the same way for its market cap, 52-week high and low and description; without the window, or when it cannot switch, the row is the MCP's alone. An equity's `earnings` take each quarter's call time, call link and report time from the earnings list Legend loaded with that symbol's feed within 5 minutes, never switching for them; the MCP's figures are never replaced. Taji clicks no headline.
- Taji's option chain shows one equity's expiry at a time, on all strikes (about 70 contracts): the first live option chain your panes hold, else the first equity statistics pane's underlying on its nearest expiry. Taji switches it through its own symbol search and expiry list, on the charts' 20-a-minute budget. A live chain's contracts in view push their quotes, prints, greeks and open interest; the rest, a second live chain and any chain with the window off, poll the MCP. An index chain is the MCP's alone: Legend's chain search takes no index. Option prints and a contract's day range and open interest come only for contracts the chain draws; one it does not show, or stops drawing for 30 s, goes to your other providers, naming why. An equity's live implied volatility, call and put volume, expiry IV and day range come from the chain while it shows that equity, and its daily implied volatility history from a chart at D; a future's day range and open interest come from the first chart's main. No statistic states a close or settlement, as Legend's rows state no final close.
- From what Legend already loaded for a symbol it shows, and never switching for them, Taji fills an equity's short-sale restriction, borrow fee rate, marginability and list date, and for the first chart's future its exchange, the last day its contract trades as the front and its sessions. A futures `search` types the word into a chart's symbol search once, on the charts' budget, and reads the listing Legend loads; it never picks a result.
- Taji sets its charts' intervals and Level 2 through the MCP, and does in the window only what no MCP tool does: build and rename its layout, add a widget and pick a watchlist widget's list, add and remove a future's row on Taji's futures list, switch a chart's, the option chain's and the asset insights widget's symbol, set the chain's strikes and IV, scroll its expiry list and open one, add and remove a chart's comparisons, type a futures search and reload the page. It clicks only a named layout, chart, watchlist, option chain or asset insights control, never a headline, sends no key with Shift or Option, which every Legend trading hotkey needs, and puts only letters, digits and spaces in a name field.
- Measured 2026-11-06: a live candle updates every 330 ms to 1 s, each the whole recomputed bar; the page spells a crypto pair `BTC/USD:CXBITS` (USD pairs only) and a future's front continuous `/MNQ:XCME{=m,tho=false,a=m,cfmc=category}`, the root's unadjusted series, rolled on CME's roll date.
- Each launch logs the Chrome version and a Legend build hash, kept in `<state dir>/robinhood-window/seen`.
- If no Chrome window appears: install Google Chrome, then switch the option off and on. Taji uses Chrome alone.

### Order handling

An order names its session in `market_hours`: `regular_hours`, `extended_hours` (07:00–20:00 ET) or `all_day_hours` (the 24 Hour Market). Only a plain limit executes outside regular hours; a market or stop tagged to another session is rejected.

A stop rests around the clock and executes only in regular hours, as at Alpaca (2026-09-01).

`place_advanced_order`: an equity OCO over held shares, on no entry; whole shares, limit take-profit, stop-market stop-loss, `regular_hours`, legs ≥0.25% off the market and $0.10 apart (D, 2026-11-19). The place answers the group under `data.advanced_order`, `new` with its legs by id; read back it is `confirmed`, each leg its equity row, the stop-loss `type: market, trigger: stop`; cancelling it cancels both legs (2026-11-20).

An option `stop` buying to open is refused: 400 `Stop market orders aren't supported when buying to open` (2026-09-28).

`ref_id` (UUID): the place's idempotency key, deduped upstream (D, `tools/list`, 2026-11-02); a row states the venue's own, not the one sent, with no approval asked (2026-11-20), so a place answered without its order id is found by what was asked: symbol, side, quantity, order type, limit, stop, time in force, and opened since the place.

An option order's session is `market_hours` `regular_hours` or `regular_curb_overnight_hours` (2026-11-19); it previewed 200 on an SPXW 2026-10-02 10000C buy-to-open limit 0.05, echoing `market_hours` with alert `OPTION_NO_BID_PRICE` (2026-09-28, review only).

`get_option_chains underlying_symbol=SPX` answers two chains, both `underlying_instruments: []`: `SPXW` (dailies, `settle_on_open: false`) and `SPX` (monthlies, `settle_on_open: true`); `NDX` answers `NDX`/`NDXP`, `RUT` `RUT`/`RUTW` (2026-11-19); `underlying_symbol=SPXW` answers none; `get_option_instruments` filters by one `chain_symbol`. `get/chains?symbols=index:SPX` read 41 `SPXW` and 20 `SPX` rows; the 10000C preview above is priced off `$SPX.X` with no `ref_price`.

### The credential

Hosted MCP endpoint `https://agent.robinhood.com/mcp/trading` alone; the Legend window below holds no token. Refresh tokens are **single-use**, rotated on every grant (one holder at a time). Live only, no paper account.

Access-token lifetime: a grant answered `expires_in` 502,819 s (5.8 days, 2026-08-21), and two grants five minutes apart answered values 4.1 hours apart. Robinhood states no lifetime. The 5.0 days Taji takes when a grant carries no positive `expires_in` is **assumed**, a floor under those readings; the `expires_in` of every refresh grant over weeks would measure it.

### MCP has no read-only scope

`scopes_supported: ["internal"]` alone: order-capable; containment is Taji's (`tests/official_schema.rs`).

Lists 104 tools: 91 spelled, 13 of the 17 legend tools left out (2026-12-17). Approvals default on (`data.setting.human_must_approve_trades`, 2026-10-20). `get_equity_news` (listed 2026-09-21) answers `unknown tool`.

`get_equity_quotes` silently drops symbols and omits `closes` above 20. Times advance in regular hours (2026-09-25) and overnight (SPY, QQQ, 2026-11-04 20:45 ET).

SPY, 2026-10-29 22:17Z: `last_trade_price` at 19:59:59Z, `last_non_reg_trade_price` at 22:16:49Z; current price is the newer (Robinhood's guide).

Closed positions stay in `data.positions` at `quantity: "0.000000"`, `type: "empty"`, no `average_buy_price` (2026-09-24). Assumed: `exercise_option`, `preview_crypto_order`.

No read states region; `preview_crypto_order` judges regional halts (2026-11-19).

`get_realized_pnl` (live, 2026-09-28): `span=3month` 92 points, `start_date=2026-09-01&end_date=2026-09-28` 28, one a day. `get_pnl_trade_history` repeats its JSON as text under `content[0].text`.

`get_equity_tax_lots` (two symbols not held, 2026-09-29): `data.{symbol, tax_lots: []}` beside a `guide` string, no account number. `get_equity_tradability` (AAPL, 2026-09-28): rows carry no account number and no borrow word.

### As a hub history provider

`get_equity_historicals` for US equities; `get_index_historicals` on a `$` index and `get_option_historicals` on an OCC contract, daily measured 2026-09-24. The index pads weekends and holidays with `interpolated: true` repeats of the session before. An index call takes at most 1,500 intervals (2026-11-19): `minute` over 24 h (1,440) answered, `5minute` over 7 days (2,016) refused `granularity too small for provided interval` (2026-10-09).

No today bar in `historicals` `day`; `get_equity_fundamentals` `bounds: extended` is the forming day, SPY 2026-10-30 RTH: `market_date` today, volume differing from Alpaca SIP's, no last price or trade time.

Index `minute`, 2026-10-09 RTH: the forming minute is `interpolated`, a closed one revised ≥14 s after its end; `get_index_quotes` `value` is fresh to 1 s.

`5minute` and `30minute` are not the `minute` fold (SPY 2026-10-30 regular, adjustment none; probed 2026-10-31): the 17:10Z `5minute` and 17:00Z `30minute` bars each equal the lone 17:14Z `minute` bar, where the fold of 17:10–17:14 differs in open, high, low and volume; the 15:00Z `30minute` volume exceeds its six `5minute` bars' sum; other buckets match (13:30Z `30minute` = its `5minute` sum). Served as given.

`hour` and `4hour` (SPY 2026-10-29/30, probed 2026-11-01): `extended` starts 04:00-19:00 and 04:00, 08:00, 12:00, 16:00 ET, `24_5` clock hours and 4h from 20:00, equal the standard hours; 4h (summer-only probe) folds from 1h. `regular` drops the 09:00 bar holding 09:30-10:00: it folds, refused by the adapter. SPY `hour` 11:00 ET 10-29 reads a volume far below its neighbours', served as given.

`get_option_historicals`, SPXW 2026-11-02 6800C, `5minute`, `bounds: 24_5`: serves post-market and overnight bars (measured 2026-10-31).

Wire, 2026-09-28, AAPL `minute`: `extended` 609 bars 04:00–15:59 ET; `24_5` cut to the night 409, 20:00–03:59 ET. `24_5` live overnight: BE 2026-11-05 02:23Z ended 02:21Z.

Basis is split **+ spin-off**, cash dividends excluded (`"split"` in `plugins/robinhood-agentic/src/mcp/calls/mod.rs`, 2026-08-21).

`minute` is measured on an option contract (72 regular-session bars 2026-09-24; 59 in an hour 2026-09-25, volume 0) and on `$SPX` (119 bars, 2026-09-25). An option quote answered bid, ask and greeks (2026-09-25). No forming option minute, 2026-11-02 RTH: `SPY 261106C760` at 16:17:55Z and `SPY 261106C700` at 16:17:46Z answer their last bar at 16:16. Equity depth is the current book alone.

The in-progress minute, `bounds: extended`, 1 s polls with a quote (181 ticks each): NVDA post-market 2026-09-24 and AAPL regular hours 2026-10-02 served it on every tick, present only with `end_time` at the current minute's end (absent on 3 calls without it); before its first trade it is `interpolated: true`, v=0, at the last price. Close against the quote's newest trade: p50 0 / 0.0084, max 0.0323 / 0.08. Finished minutes last changed −17.4 to +4.0 s around their end (six minutes; not a bound). 0 throttles, 0 refresh grants.

### Revocation — no programmatic repair

A spent refresh token has **one repair: the browser** (`link/venue/start` again, a new client).

### MCP rate limit

Stepped-rate probe (2026-11-06, AAPL `get_equity_quotes`, 15 s steps): 4 to 16/s all ok (16/s 240 sent, p50 161 ms); 24/s `RATE_LIMITED` at the 241st call, ~10 s in; no rate headers.

2026-10-02, 1,500 reads (quotes, plus historicals mixed), all HTTP 200: 8 in flight back to back (150 calls in 3.1 s), quotes at 5/s, 6/s and 7/s, quotes 3/s plus historicals 3/s. Window, refill and recovery stay unmeasured.

Polled quotes rotate (`mcp/poll.rs`): a class (equities, crypto pairs) holds at most 60, a tick asks one chunk of 20, so a full class is 2 calls a second and 10 symbols 0.67; bars 2/s and the book 1/s add to 7/s with both classes full, over the 6/s measured clean and under the 8/s that throttled.

Idle close, 2026-10-31 (keyless GET of the MCP URL, `405`): `agent.robinhood.com` keeps a connection 180 s and drops it by 240 s.

Robinhood publishes no limit, concurrency included (2026-10-31); an account-wide ceiling is a reading, not a measurement.

The account budget, 5 calls a second for accounts, portfolio, positions, orders and every write, is **assumed**: no account read or write has been rate-probed. A stepped-rate probe of `get_portfolio` like the quotes one above would measure the reads; the writes stay unprobed, since each is an order.

### Trades

| Class | Offered | Multi-leg | Source URL | As of |
|---|---|---|---|---|
| Equity | yes | — | robinhood.com/us/en/agentic-trading/ | 2026-09-22 |
| Option | yes | yes | `place_option_order`'s description: 1 to 4 legs, opening more than one at option level 3 on a margin or limited-margin account. Walked live once: a two-leg SPY put credit spread placed, read back confirmed and cancelled | 2026-12-17 |
| Future | — | — | the vendor's `tools/list` names no futures tool | 2026-09-23 |
| Crypto | yes | — | robinhood.com/us/en/agentic-trading/ | 2026-09-22 |

`place_option_order` refused a 2-leg spread its review accepted on 2026-11-19: "multi-leg option orders are not available through this tool yet". The review accepts 2- and 4-leg previews (`OPTION_NOT_ENOUGH_SHARES_FOR_COLLATERAL` on a defined-risk spread) at any price. The tool's description of 2026-12-17 offers 2 to 4 legs at option level 3 on a margin or limited-margin account, and none on a cash or retirement one. Taji sends a spread as one order of its legs, the net as `price` with its `direction`.

An equity bracket is no one Robinhood order: its entry goes as a plain `place_equity_order`, and once the entry is done Taji places its pair as one `place_advanced_order` OCO over the whole shares filled. Not yet walked live.

## Open

- Futures fees and data subscriptions: unmeasured.
- Two simultaneous refresh rotations against the real endpoint: exactly-one-grant-under-contention rests on offline lock tests.
- Whether a listed option order's legs carry `position_effect`, which would fill `Asked.effect`: unseen; the tools list gives it as an input only.
- Declared fills: the repo keeps no tool's `outputSchema` (`tests/fixtures/tools-list.json` holds each `inputSchema` alone), so a fill rests on its decoder's reading of the schema, and earnings (2026-09-21), income (2026-11-19) and the dated quote, bar and chain lines above are the captured ones. Whether `get_equity_tradability` rows carry `name` and `country` is unseen, so equity `details` leaves them null.
- Live option bars arrive closed only (no forming minute); how late a closed row lands, and first-page latency, are unmeasured.

## References

- Tools: the vendor's `tools/list`
- How it works and why: [ARCHITECTURE.md](ARCHITECTURE.md)
