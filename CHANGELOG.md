# Changelog

Every release of Taji, newest first, in the [Common Changelog](https://common-changelog.org) format with a Security group, and a Known limits group where a release ships with any. From 0.5.1, each release is a signed tag, and its GitHub release carries the same text; the versions before it predate this repository and have no public tag. While the version is 0.x any release may break a client: each entry names the wire and plugin-contract versions it ships, and `docs/reference/compatibility.md` says what a change in those breaks.

## Unreleased

### Added

- Your agent can put a new pane in front of you before anything is stored: a draft floats over the desk from one call, takes each revision in place with the state you left in it, and is checked and stored only once you keep it, by its Keep or by telling your agent to. Wire 0.13.0, additive: `POST /verb/plugins/<id>/provisional` (`TsxPane`, `ProvisionalPane`) and `POST /verb/plugins/<id>/dismiss`.
- A view: your agent lays out sentences with live figures in them, figures, tables, sliders, a symbol you pick, candles and Taji's own charts from data alone, with no code, as a pane, an answer or a card in the chat (`taji.view`). A slider you move reads again at the new value, and **Eject to TSX** opens the same view as code of yours. A view that asks for data that cannot exist (no such product or column, a symbol with no kind, bars with no span) is refused to your agent with the part and the reason, instead of opening empty.
- A figure nobody serves (a position size, how far a stock stands off its high, one name against another) is worked out by Taji wherever your agent asks for it: in a view, a pane of its own or an answer, and it follows a slider. Units are checked: a percent added to a price is refused, with how to write it. The figure shows its formula on hover, and its source line reads `Worked out by Taji` with the providers behind it. Wire 0.13.0, additive: the word `calc` on every `GET /get/<product>`, `GET /get/calc`, `calc` in a field's metadata and `follows` in an answer's, and `pane` on a `/ws/market` `get`, the plugin whose pane asks. Each read a sum makes counts toward your agent's 600 a minute. Plugin API 0.4.0, additive: a `[grants] reads` takes `calc`. Plugin SDK, unversioned while 0.x: `RowsBody` gains `follows` and a field's `calc`, and `details` with a sum or of several symbols answers a `RowsBody`, where it answered the first row alone.
- A column that counts one thing in every row states what, so a figure with no format set prints in its unit: a spread as `1.25%`, open interest as `12,345`, an implied volatility as `0.3214`.
- A view draws while Claude writes it: each part lands as it is written and reads its data at once, in the same frame the finished answer takes over; its sliders, switches and pickers work meanwhile, and what you set stays as the rest is written, or a note says the finished view does not take it. Another agent's view appears once written. Drawn, a view keeps up with the market: its prices stream, and its option charts, tables, bars and other figures that move with a price are read again as it moves, at most every 15 seconds, or every minute off a delayed feed. One that could not be read again keeps its last figures and is marked with why, and an option chain says how late its feed runs. A chat inside Taji opens knowing how to draw one, where its agent takes a system prompt, so the first figure no longer waits on the agent reading the skill.
- **Undo** under your agent's answer takes back what that one question changed on your desks, with how many things on the button: what you changed since stays, listed with what it is now, as does what Undo never takes back (an alert, a watchlist row, a layout move, a closed pane, a setting, an order), and **Redo** puts it back, a pane in the layout it was in. A drawing your agent deleted comes back with its alert. Wire 0.13.0, additive: `GET /read/agent/requests` and `POST /verb/agent/undo`.
- Ask your agent for a small change to a view and only that part changes: a slider you moved stays where you put it, and an agent about to write over what you moved is told your value first. Wire 0.13.0, additive: `POST /verb/desk/<id>/layout/set_props` takes `edits`, a JSON Patch (RFC 6902), in place of `props`, and answers the agent's token 409 `changed`, once, where a value it writes over is not the one it last knew, or the place it names in a list holds another part since an Undo or another chat's edit.
- Every pane names who its figures are from, and how late: the option panes, Details, Financials, news, filings, the screener, the calendar, the watchlist, the ladder, the order ticket. Press the name to pick another provider for that pane, or for that kind of data everywhere; a pane whose provider cannot answer says so and offers the way back, never another's figures unsaid. Your agent does the same, and pins a view, a table, a card, a profile or a levels pane it drew too: every part that names no provider asks the one you picked. Wire 0.13.0, additive: `set_provider` pins a pane or an answer whose reads take a pin and refuses any other (400 `kind`), `GET /read/desk/<id>/layout` serves `provider`, `GET /read/options/payoff` takes it, and `economic.serves` on `GET /read/data/coverage` is each provider of the calendar or its values.
- Order your data sources by kind of data (news, earnings, option chains) as well as by asset class. Wire 0.13.0, additive: `POST /verb/link/prefer` takes `product`.
- **Pop out** in a pane's head opens that pane alone in a small window that stays on top.
- An act your agent is waiting on sends you a notification while Taji's window is not in front.
- Your agent is told which parts of a view it made have no data, and what would serve each: such a view read as ready. Wire 0.13.0: `POST /verb/desk/<id>/layout/{add_pane,set_props,set_kind,popup}` answer `short`, and a view's `state` and `sentence` say it, docked or an answer. Its members only add, but `set_props` answers a type of its own (`PropsSet`, where it was `Changed`), which is breaking for a generated client.
- Plugin SDK, unversioned while 0.x: `@taji/plugin/kit` carries the layout and trading parts a view is drawn with (`Stack`, `Grid`, `Card`, `Section`, `Stat`, `Slider`, `Listing`, `Payoff`, `Smile` and the rest of `agent/skills/taji/references/view-kit.md`), and `@taji/plugin/chart`'s `Chart` draws lines, areas, bands and scatter, takes Home and End, and on a phone is read by drawing a finger across it.
- Plugin SDK, unversioned while 0.x: `@taji/plugin` gains `SourceMark` and `TAJI`, a pane's own mark of who served it, and `PaneSource`, `SourceRefused` and `Pane.source`, a compiled-in pane's pin; `sayRefused`, a refusal on the window's note; a process plugin's `earnings` row may state its own surprise.
- A plugin's pane that throws says so in its place, in Taji's words, with Reload, Fix, Show as table and Revert where each applies. The mark on a pane your agent wrote now says that Taji does not check the figures it draws.
- The Plugins sheet is two tabs under one search: Discover, by category, each tool with a page of its own, and Yours, what you have; **Add** puts a tool's layer on the focused chart.
- Taji compares two sets of values over the same bars and lists the bars that differ: two indicators, two versions of one, or an indicator and readings of yours. It counts every bar that differs and lists the newest 50; an indicator that reads more than its own bars is refused. Wire 0.13.0, additive: `POST /verb/desk/<id>/indicators/compare` (`IndicatorCompare`, `IndicatorCompared`).
- An indicator, a data source or a backend your agent writes can be held to an answer you know (the figure on a day, the value on a bar): every new version is run against it first, one that answers otherwise is refused with both figures, and where your agent changes the answer itself Taji tells you, in a notice that stays until you close it and under that version in the version menu, your own answers first; it tells you the same where your agent seats an older indicator whose answers differ. Answers a write cannot read stop it, so none is lost unsaid. Wire 0.13.0, additive: `expected` on `POST /verb/desk/<id>/indicators/write` and `check`, with `name` on `check`, and on one indicator version's catalog read; `expected_changed` in a write's answer, in each row of `versions` and in an indicator's `DeskVersions`; an `acted` event's `words`, and an `acted` event of a plugin write that changed an answer. Plugin contract 0.4.0, additive: `bodies` in a `ReadAsk`, sent by the check alone, and the `$defs` `PluginAnswer` and `IndicatorAnswer`, the files an answer is kept in.
- **Financial Modeling Prep** links with a key of any plan, the free one included: quotes, bars, search, symbol details, statements and ratios, earnings, dividends and splits, IPOs, news, the screener, analysts' price targets, insiders' and Congress's trades, an index's and a fund's members, analysts' estimates and rating changes, earnings calls, the economic calendar, and live quotes and trades of stocks, crypto and forex. What a plan lacks passes to your next provider, with FMP's own words for why.
- Financials' **Forecast** tab: a stock's price target from low to high, how many analysts say buy, hold or sell, what they expect of each year and quarter ahead, and each firm's rating changes. Yahoo Finance serves it with no key, its lowest and highest target and its count of views among them.
- Financials' **Earnings** and **Dividends** tabs: five years of each, with the next report and any dividend declared ahead first, each surprise signed, and an earnings call opens as a transcript, each speaker over their words. Details draws the last of both.
- A fund's Financials are its **Holdings** by weight and its **Dividends**, and its Details show the ten largest. Plugin SDK, unversioned while 0.x: `reference.showFinancials@1` takes the tabs `Forecast` and `Holdings`.
- Three products your agent and plugins read. Wire 0.13.0, additive: `GET /get/estimates`, `/get/ratings` and `/get/transcripts`, and `constituents` answers a fund's holdings by its symbol. `data/coverage/<class>` lists a product no provider holds a past of, as `today`.
- Plugin SDK, unversioned while 0.x: `taji-plugin`'s `releases::Event` carries `measure` (a figure's unit, `Measure`), with `Event::counted` and `events_asked`; `filings` gains `insider_kind`, `untitled_role`, `holdings_change`, `disclosed_kind`, `person`, `surname` and `sifted`, the words an insider's or a member of Congress's trade is asked for and served in.
- What you or your agent make in Taji from this release on (a view, a pane, a backend, an indicator, a playbook, a desk) opens in every later one: every build is tested on the ones each release left. A plugin your agent wrote is asked for its `taji` range at its write alone, so a new plugin contract stops none already stored; a view of a later Taji is kept as it is, and its pane says so. Wire 0.13.0, additive: a view's props take `v`.
- Plugin API 0.4.0. Two changes are breaking by `docs/reference/compatibility.md`'s table: `taji.json` refuses a product word named `calc`, which every read now takes, so a stored plugin with one no longer loads until it is written again; and a framed pane's refusal reads `scope` where it could read `grant`. The version stays: an installed plugin is asked its `taji` range at every launch, so raising it would stop each one that says `<0.5`.
- **Edit in ticket** (⌘E) on an order waiting for your approval puts it in your ticket, yours to change and send. An order you decline, or one that expires or is refused, says so in a notice with **Open in ticket**, and the ticket says whether each leg of a spread opens or closes. Wire 0.13.0, additive: `POST /verb/approvals/<id>/edit`, and an approval's `editable`.

### Changed

- The order ticket is yours: your agent places an order by its own terms and never replaces yours, so several agents and you can trade one account. Its card says every term and what it does to your position; that order is sent, or nothing is. An approval ends with its order's session, and an order whose stop or target the market has already passed is refused, saying why. Wire 0.13.0, additive: `draft/place` takes `draft`, and an approval serves `missed`, why nothing is sent once its time is up.
- A desk, layout, pane or chart seen before draws at the press, whole; a new one keeps what stood until it is ready, and says it is loading. Dividers and dropped panes follow the pointer.
- Your message is in the chat as you send it, Stop says it is stopping, and a tool's row says its work ("Building Gap scanner"); a streamed word redraws its own message alone.
- Taji shows what your provider states before what it can work out: the previous close and the day's change, a stock's ratios, trailing twelve months and earnings surprise. What Taji works out is marked Taji. Wire 0.13.0, additive: a `get/quotes` row's `computed` (`taji-sdk`'s `Quote::computed`) names the day figures that are Taji's, and a `fundamentals` row Taji worked out names `taji` as its provider.
- A playbook's table opens on your desk as it starts and fills row by row, saying how many it has read; the study's record then lands under it in the same pane, where a card left its table out. Nothing opened until every step had ended. Wire 0.13.0, additive: a `Table` carries `reading` (`{done, of}`, `null` once stored). Wire 0.13.0, breaking: `GET /read/desk/<id>/tables/<table>` answers 200 while the table runs, where 0.5.1 answered 404: until `reading` is `null` its rows are partial.
- Your list of data sources leads live streams, Details and joined figures too: Databento streamed first whatever your list said.
- A chart pinned to a provider that is unlinked, locked or cannot serve keeps its pin and offers Use Auto and Link: it moved to another provider unasked, or drew the bars another had left on this device.
- The ladder streams its book from the provider you pick for it, and says why where that one cannot stream depth; where nothing you linked can, it says so beside **Link a source**.
- A chart's source card says which bars its own are built from (15-minute bars from 5-minute ones). Wire 0.13.0, additive: a bars `status` carries `built_from`.
- A plain field, menu or button in a plugin's pane takes Taji's look, where it was a bare web page's; any style of the pane's own wins.
- In a plugin's pane `useProduct` answers `rows` for `details`, `search`, `instrument` and `fundamentals` as it does for every other product, whatever is asked: breaking, one symbol's `details` answered its row alone. Read `data?.rows[0]`.
- `GET /get/details` states what a figure counts (`unit` on its field), so a market cap reads `$3.32T` with no format given. Wire 0.13.0, additive.
- Popovers open on the press, `@taji/plugin/kit`'s `Popover` too; the search keeps its rows while you type on.
- A symbol change no longer flies the old legend's figures to the new one's.
- The window draws its outline at once, before its page; a kernel that stops answering offers Restart.
- The kernel answers your clicks between its own jobs: the recorder's upkeep and the settings' and desks' files are written off its loop, and what holds it over 100 ms leaves a line in the log.
- Plugin SDK, unversioned while 0.x: `refusalLine` and a `Refused`'s `message` are the refusal's sentence alone, its status and code still on `status` and `body`; `useTicks` states what `refused` a stream on Auto too.
- A plugin your agent wrote stops its process after 15 minutes unused and starts it at the next call; after 7 days its `run/` folder goes, its logs with it. One that a desk or another plugin names, or that has a key, a node or a live read, keeps running.
- Wire 0.13.0, additive: a chat's `/ws/agent` replay ends with a `replayed` frame, and `GET /read/options/payoff` answers `underlying`, the item the legs are on (`index:$SPX`).
- A study over several symbols compares each case with its own names: where NVDA and AMD fired together, the usual rate is how often the two, averaged, did it on any bar they both have, the card draws no outline of one symbol's moves behind them, and it says "the same names on any five days". Each symbol's bars were counted one at a time, so a basket's "moves over 2%" often read as different from usual when it was not. One symbol's figures and words stay as they were, and a stored card keeps its old rate until it runs again.
- The Agent panel's Claude Code is 2.1.355: what you send into a running turn is read once the command it runs has ended, where it sent that command to the background and cut the answer short.
- Plugin SDK, unversioned while 0.x: `taji-sdk` and a feature plugin built on it need Rust 1.101, where 1.100 was enough.
- Plugins run on CPython 3.15.3 and Bun 1.5.0, whose program is 132 MB, from 85. The packaged Python's `pyarrow` reads local files and data in memory: its S3 and Flight parts, which nothing in Taji used, are left out.
- The Agent panel's Codex is 0.180.0, whose **Speed** is a menu (off, fast, ultrafast, as its model offers) where fast mode was a switch; the speed you last picked carries over.

### Fixed

- A view, pane or answer this Taji cannot read, one a newer version saved, say, is kept as it was and says so in its place: the next save of its desk erased it. Wire 0.13.0, additive: `unread`, why, on a layout's panes and answers, and `unread` among a pane's states.
- An approval takes no press in its first half second, so a double click no longer approves the order that opens under the first. One that Taji could not send says so, and why, on a notice in the window or on your phone's page: its card went without a word. `read/events` has it as `refused`, naming the approval.
- A row of a table of bars, or of any data served by ticker alone, moves the chart when pressed: it did nothing.
- Closing the window lets your agent finish what it is doing: it was stopped mid-answer.
- Your agent sees its work while Taji's window is hidden: each look failed after five seconds.
- "Always allow" is offered only for an agent whose tool calls Taji can read: from Muse it could have covered an order.
- Your agent's card keeps off the pane it is about, folding where there is no room beside it, and says when it was written.
- Details' **Analyst rating** shows the 1 year price target and how many analysts say buy, hold or sell, where a provider serves either: it said none did.
- The premium playbook starts on the S&P 500 index, whose implied volatility a new install reads with no key, where SPY's needs a linked source; and an agent asked to show or compare puts the answer on the desk, not in a text table.
- A table's company figures and the value screen fill in: the read behind each (`{"line": "return_on_equity"}`) named no kind of statement, so every provider refused it and each cell was blank. A fold over `fundamentals` names its `line`. A table with a filter says how many names it read and left out (`filtered`), beside its gaps.
- Losing the network or waking from sleep no longer drops the window's link to the kernel, blocks an order or empties a chart.
- The ladder scrolls by wheel and by hand, and the option chain's spot moves with its provider's own trades.
- A chart scrolled back or zoomed far out keeps its place when it reconnects: it slid sideways and stayed there.
- A strategy started from scratch takes its first leg: Add position crashed the options pane.
- GEX added to a chart on a new install reads the symbol's option chain itself, says so beside its name while it does, and draws: it drew nothing until something else had read the chain. A chain most of whose options have no quote yet is said in a sentence. Any plugin's layer now draws its first live row without waiting for its whole history.
- GEX counts every strike of each expiry in the next 60 days, on a chart, over the wire and on a desk. It counted the 20 nearest the price, so an index's net exposure could have the wrong sign and its flip sit far from where it belongs.
- Option spreads on an index (SPX, NDX, RUT, VIX) can be staged, edited, filled and closed, weeklies and monthlies in one spread too: every one was refused as off its symbol. NDX's chain lists its weeklies (NDXP) as well: it held the monthlies alone. The simulated broker fills calendars and diagonals, on any underlying, once a brokerage that quotes options is linked. A spread whose legs settle apart (SPX at the open, SPXW at the close) says its max loss is not known: a bounded one stood there. Breaking: such a spread on `equity:SPX`, which 0.5.5 took, is refused; its options stand on `index:$SPX`.
- An index's option chain read with no key opens on every date, each named for the contracts it lists (SPXW, NDXP, RUTW, VIXW): the weeklies said "No strikes listed". Its IV, IV rank and IV percentile show, where an error stood. A day's option statistics say the day they are for, not the evening before.
- An index's previous close from Yahoo is the one its change is from: SPX, VIX and RUT showed one a session older. A stock's day change from Robinhood stays the day's after the close, where it read 0, and on the day of a split its close from before the split is left out: a 4-for-1 read as a fall of 75%. Yahoo's closing print no longer reads as an overnight trade. A coin's day is counted from midnight UTC everywhere: Yahoo's own change, over the last 24 hours, stood beside it for a moment or in a table, sometimes with the other sign.
- The value screen has a P/E with no key: a company's own from its profile, by who states it, where no source files one. It keeps every name you ask to compare. A company whose equity is below zero shows no debt to equity, return on equity or price to book.
- A refused act is said on a note where it was silent, such as a drawing or indicator you remove, or a chart's interval.
- What a pane says (an order is in your ticket, a symbol cannot be charted) shows as a notice whichever pane you are in, red only when something was refused: it was lost unless a chart was in front, and good news read as an error.
- A refusal reads as a sentence, without its status code or its name on the wire.
- An order drafted from a floating view opens its ticket over the view, not behind it.
- A figure of a symbol nobody lists says so, where it read "…" for good.
- Sign out on a phone's sign-in notice says so when the phone was not signed out; the notice closed either way.
- An approval shows on a phone whose own clock is off, with the minutes it has left: its life was told on the phone's clock.
- A chat you move to another desk is told so with your next question, so what it opens lands there: it went on opening panes on the desk it came from.
- A signal keeps one count of its tries whether a study or a playbook asks it: one tuned over many tries read as a first try through a playbook. A question asked through a playbook starts its count over once with this version.
- `taji link` and your agent's picker offer every data key Taji takes: FRED's and Unusual Whales' could be linked in the window alone.
- A read from before what a provider keeps, such as earnings past Robinhood's eight quarters, goes on to your next provider: it answered as if there were none. A read a provider cut short says so beside the rows it has: only bars did.
- `political_trades` keeps to the `kinds` and `politician` you ask for: it took both words and ignored them. Its `limit`, as `insider_trades`', counts the trades kept.
- The economic calendar's figures from Yahoo are on one scale: housing starts read 1.19 beside FRED's 1,190 thousand. When no calendar answers, each is named with its reason.
- A trading day with no bar, between two that have one, is said to be missing: a daily read of a share or an index names it in `gaps`, as an hourly one names an hour, and a view over it reads `Some bars missing`. Yahoo sent 22 December empty, so a change worked out from the bars either side spanned two days with nothing to say so.
- A parquet file registered as an indicator lands its bars at their instants whatever unit its times are in: nanoseconds, milliseconds and dates landed in another year. A time or value in it that is missing or text is refused, its row or column named, as in a CSV: a missing one read as 0. A series registered from such a file before is still in the wrong year: register the same file again, before you add rows to it.

### Security

- An Unusual Whales refusal is masked before it is cut to length: the start of a key could show at its end.
- An account number that ends in another of yours is masked to its last four: its first characters could show in a log or a refusal.
- A plugin reaches public IPv6 addresses alone: ranges that carry another address inside (6to4, Teredo) or are kept for special use could pass as public.

### Known limits

- [0.5.5's known limits](https://github.com/TajiAI/Taji/releases/tag/v0.5.5) still hold, among them those on orders whose answer is lost and on a fill Interactive Brokers corrects.
- With no brokerage linked, the simulator still refuses option orders: Yahoo dates no option quote.
- The value screen reads a company's filings from the SEC the first time it meets one, 15 to 30 s each, so eight new names take a few minutes; its rows fill in as they land. Its yearly record needs a source with past ratios: with no key it says it has none.
- **Undo** under an answer reaches your last 20 requests and forgets them when Taji restarts.
- With TradeStation as the source of option chains, GEX draws nothing on an index or a busy ETF and says to pick another source: TradeStation gives no open interest on a read of over 500 contracts. A chain opened before its options are quoted (a stock's, overnight) draws once most of it is.

## [0.5.5] - 2026-12-24

One fix since 0.5.4. Orders, brackets and exits work as in 0.5.4; Known limits names the order faults both versions have. The wire stays at 0.12.0 and the plugin contract at 0.4.0.

### Changed

- The Tailscale sidecar runs tailscale.com 1.106.7, from 1.106.5.

### Fixed

- A Databento future quoted in cents or in percent of par states what one point of its price is worth: corn's reads $50 a contract, where it read $5,000, and the 10-year note's $1,000, where it read $100,000. A contract whose definition gives no price scale states none.

### Known limits

- [0.5.1's known limits](https://github.com/TajiAI/Taji/releases/tag/v0.5.1) still hold.
- When a venue's answer to an order is lost (a timeout, a dropped connection), Taji calls the order rejected though it may be working. A bracket then drops its stop and target and leaves its ticket ready to send again. Check the venue's orders before sending again; at Schwab, Robinhood and TradeStation Taji cannot find the order by reference later either.
- Where Taji holds an armed plan's exits itself, dragging one target past another, or any leg of a pair the venue refused, can take another pair's stop and target off the plan, which still reads armed. Check the plan's lines after such a drag.
- Where a venue never answers for an exit, check that account's orders there. Until you do, arming the plan again can send a second exit over the same shares, closing the position from Taji can be refused, and a moved stop can read Working with nothing resting.
- Quitting or crashing while a bracket's entry is on its way can bring its ticket back at the next start, ready to send: check the venue first. One while an order is being moved can leave the moved order working with no plan over it.
- A bracket that replaces a resting entry cancels that entry first; where the bracket is then refused, neither is left working.
- A fill Interactive Brokers corrects while Taji runs can read as zero for up to a minute, and where it was the whole position Taji lets go of a stop it holds for you. Check the position's stop after a correction.
- A Databento futures contract that an earlier version stored keeps its old point value until it is read again: up to seven days for a root's list, sooner where the read says `refresh`.
- An IBKR option chain on a future that an earlier version stored shows no multiplier until it is read again.
- A 4h bar built from 1h bars with an hour missing does not say so.

## [0.5.4] - 2026-12-24

Fixes since 0.5.3. Orders, brackets and exits work as in 0.5.3, but for Interactive Brokers contracts quoted in cents; Known limits names order faults both versions have. The wire stays at 0.12.0 and the plugin contract at 0.4.0.

### Changed

- Plugin contract 0.4.0, additive: `HelloAnswer.replay` is `true` where `taji plugin check` plays a plugin's feeds from fixtures, and the kits read it as `replay`: such a run waits for a batch, never for a clock.

### Fixed

- `taji plugin check` on the order-flow plugin gives the same rows on a slow machine; it could fail there on rows the plugin had stopped waiting for.
- An IBKR contract quoted in cents (corn) reads its multiplier, ticks and strikes in cents too; a point was worth 100 times too much, and an option at the listed strike was refused.
- The window waits for a first start that takes over a minute, up to five; it said "Taji did not open".
- A sign-in has 15 minutes and an agent's install 30.
- A pane that never answers offers Restart.

### Known limits

- [0.5.1's known limits](https://github.com/TajiAI/Taji/releases/tag/v0.5.1) still hold.
- When a venue's answer to an order is lost (a timeout, a dropped connection), Taji calls the order rejected though it may be working. A bracket then drops its stop and target and leaves its ticket ready to send again. Check the venue's orders before sending again; at Schwab, Robinhood and TradeStation Taji cannot find the order by reference later either.
- Where Taji holds an armed plan's exits itself, dragging one target past another, or any leg of a pair the venue refused, can take another pair's stop and target off the plan, which still reads armed. Check the plan's lines after such a drag.
- Where a venue never answers for an exit, check that account's orders there. Until you do, arming the plan again can send a second exit over the same shares, closing the position from Taji can be refused, and a moved stop can read Working with nothing resting.
- Quitting or crashing while a bracket's entry is on its way can bring its ticket back at the next start, ready to send: check the venue first. One while an order is being moved can leave the moved order working with no plan over it.
- A bracket that replaces a resting entry cancels that entry first; where the bracket is then refused, neither is left working.
- Databento's futures priced in cents or in points of a face value (corn, wheat, soybeans, cattle, the 10-year note) read a point value 100 times too large, and so does any profit, loss or risk Taji works out from it.
- An IBKR option chain on a future that an earlier version stored shows no multiplier until it is read again.
- A 4h bar built from 1h bars with an hour missing does not say so.

## [0.5.3] - 2026-12-23

Fixes since 0.5.1; there was no 0.5.2. Update before you trade real money: 0.5.1 sends a plain buy to close a stock short at Schwab or TradeStation, and lets an agent cancel every order unasked while an exit is being repriced. The Linux app starts on Debian 13, and the downloads are smaller. The wire stays at 0.12.0 and the plugin contract at 0.4.0.

### Changed

- A reprice to a price off the instrument's tick is refused; it was rounded without saying so, so a client that relied on that now sends a price on the tick. Wire 0.12.0, additive: `orders/<id>/reprice` answers it 409 `declined`.
- A dollar-sized market order and a trailing stop-limit take a fresh price for their size and first stop, and are refused with `no price for <symbol>` where nothing quotes the symbol.
- Wire 0.12.0, additive: an order row carries `moving`, true while a reprice or a cancel of it is out.
- The Mac's disk image is compressed with LZMA, about 160 MB smaller to download.
- The Python that Taji carries, and its Tailscale sidecar, ship without debug data: the Linux app takes about 200 MB less on disk.

### Fixed

- On Debian 13 the kernel starts: 0.5.1 was built against Ubuntu 26.04's C library and stopped there with `GLIBC_2.43 not found`. Every Linux package is now started on a clean Debian 13 before a release.
- Closing a stock short at Schwab or TradeStation is sent as buy to cover, and reversing a long as a short sale; they went out as a plain buy and a plain sell.
- An agent's cancel that lands while a protective exit is being repriced waits for approval; `cancel_all` went out unasked.
- A position opened outside Taji that nothing prices closes at the venue's own listed price; the close was refused.
- A reprice or cancel by the id of an order a reprice replaced acts on the order it became.
- An option exercise whose answer was lost is no longer recorded as refused.
- The simulator fills and sizes at the kernel's own price, never at a `ref_price` the caller states.
- An order Taji holds for a price rule has a Cancel in the order tables.
- A Modify ticket whose order filled or was cancelled elsewhere says so and holds Confirm.
- A click in Robinhood's Legend window checks its target again right before the press.
- While an index is shut and its options trade, an option ticket, a payoff and a live chain line no longer carry figures solved at the index's last close: a ticket and a payoff are priced at put-call parity, as a chain already was, and are empty where the other side has no quote.
- A bar folded from finer bars that lack one (2h, 3h, weekly, 15m, a future's regular hours) names the hole in its series' `gaps`, asks for it again and is sent whole.
- The first run fits a phone's width: the plugin cards stand two by two and Quit Taji is whole. The Trade page's symbol view shows a working order's type uncut.
- Linking an account again keeps its file that does not read as `<id>.json.bad`.
- `taji.log` names a store file set aside at start.
- On Windows a damaged store file and a full disk are recognised in the system's own language.
- `/ws/live` says so when an alert's first price arrives; a client waiting for it heard nothing until the alert next changed.

### Known limits

- [0.5.1's known limits](https://github.com/TajiAI/Taji/releases/tag/v0.5.1) still hold.
- A 4h bar built from 1h bars with an hour missing does not say so.

## [0.5.1] - 2026-12-22

The first public release of Taji: a trading terminal that runs on your machine, with two equal clients, you in its window and your AI agent over MCP. It installs on macOS 27 or later (Apple Silicon), Windows 11 24H2 or later (x64), and Debian 13 or Ubuntu 26.04 or later (x64).

- **With no account and no key**: charts with 110 indicators, watchlists, option chains, SEC filings and live crypto books, and orders on a simulated broker.
- **With your brokerage**: Alpaca, Interactive Brokers, Robinhood, Schwab, TradeStation and Tradovate, each trading real money where you link a live account. Not every order type has been placed live yet: [Coverage](https://docs.taji.is/reference/coverage/) marks each one that has not. Read Known limits below, and place your first live orders small.
- **With your agent**: Claude Code, Codex, Cursor, Antigravity, Grok or Muse reads your charts, backtests an idea, writes indicators and plugins, and stages orders. A live order it sends waits for your approval unless you turn approvals off.

Versions 0.1 to 0.4 were private. What follows is every change since 0.4.0; in each group, changes to the wire and the plugin SDKs come last.

### Added

- TradeStation live: a funded TradeStation account links from its own form in Connections or `taji link tradestation-live`, and your agent's link picker offers it, opening the form only after your yes. It is TradeStation sim's sign-in, so one sign-in links both.
- Link a brokerage, the empty desk's starter, opens a picker of the brokerages Connections lists, each opening its link form.
- Robinhood's Legend window is the "Robinhood Legend" switch on the Robinhood card in Connections (or `ui/settings/set data.robinhood-agentic.window`): off on a new install; on, Taji opens its own Chrome for your Robinhood sign-in, parks it in a screen corner and keeps it running, and the switch off closes Chrome. What it does not serve comes through Robinhood's official MCP, and an ask it cannot serve goes to your other providers, naming why. Not officially supported by Robinhood; it can stop without notice.
- With the Legend window on, Robinhood serves futures (quotes, trades, book, bars live and as history at every interval, day range and open interest, search, exchange, the last day a contract trades as the front, and sessions), a crypto pair's book and bars, an equity's book (one venue) while it is the first chart's main, and equity, index and crypto prints and equity quotes off Taji's two "Taji" watchlists. Taji keeps three Legend charts, each a main symbol and up to 9 comparisons (up to 15 futures' and 12 pairs' bars, 8,000 rows a symbol and interval), with Level 2 on the first, and a "Taji futures" watchlist for up to 25 more futures' quotes and trades.
- With the Legend window on, Robinhood streams a live option chain: the contracts Legend's chain draws (one equity's expiry, about 70 contracts) push their quotes, prints, greeks and open interest, and the rest poll the MCP, as every chain does with the window off. Option prints and a contract's day range and open interest come from the drawn contracts; an equity's live implied volatility, call and put volume, expiry IV and day range from the chain; its daily implied volatility history from a chart at D.
- With the Legend window on, Robinhood serves an equity's news (Legend's 10 latest stories) and fills a pair's market cap, 52-week range and description, an equity's earnings call time, link and report time, and, from what Legend loaded for a symbol, an equity's short-sale restriction, borrow fee rate, marginability and list date.
- The Legend window switches its charts, option chain and asset insights widget at most 20 times a minute and 1000 a day together, stops steering after ten steer-backs in 30 minutes until Reopen, reloads a page silent for 120 s once, retries a full layout list, shows the sign-in again after a sign-out, stops as needing you at a dialog that survives Escape, parks again after a move, hands a page Legend opens in a new tab to your own Chrome, and logs each launch's Chrome version and Legend build; hidden, it keeps streaming what it holds and refuses only a new symbol, naming why.
- Robinhood serves a stock's political trades (its first 25 disclosures), its SEC filings and their sections after EDGAR, Robinhood's curated stock lists as screener lists (`list=robinhood-agentic:<slug>`), analysts' buy, hold and sell counts and high and low targets, and a saved scan's name, last, change, percent change and volume.
- A `24h` stock chart no provider has overnight history for shows its extended hours, the overnight as a gap, and streams.
- GEX's `levels`, `strikes`, `curve` and `expiries` carry nullable `delayed` and `delay_s`, set on a live row priced off a delayed chain feed and null on one off held chain days.
- At Robinhood an equity bracket's entry goes plain, its OCO seats when the entry is done, and until then Taji holds the exits over the filled shares.
- A pane your agent writes can sit beside its Python backend (`[[ui.panes]]` with `[process.python]`), with npm packages in `package.json`, and a write checks both languages.
- The macOS and Windows packages ship Taji's Rust compiler (`bin/taji-rustc/`), so an indicator your agent writes, or a plugin brings, compiles there as on Linux, with no Command Line Tools or MSVC to install.
- The chain fork carries every mode (Chain, Builder, Finder, Volatility, Volume), and its Bid and Ask stage a one-leg draft in your ticket, which you send there.
- Each account on Connections lists its strategies: state, capital, caps, who holds it and why, its conditions and a red LIVE mark on a live row; Halt and Disarm post from the page, Arm and Resume open the sheet (`form=resume&target=<desk>/<id>/<name>` resumes a held row), and the phone draws neither
- An `order-flow` playbook: the agent draws order flow's layers, keeps a symbol's book and prints with no pane open, reads their history off the store, and studies the trades tape, quoting where recorded history starts
- The sheet's arm form (`form=arm&target=<desk>/<id>/<name>`): a strategy's arm lines as the kernel wrote them, any refusal above a disabled Arm, Arm posting the digest of what it drew, then the plugin's own words in a bordered block below it; a 409 `consent` redraws the new lines
- Order flow: five studies from the book, `book_imbalance`, `book_outside`, `book_walls`, `book_lots` and `book_strength`, each a product and a chart layer, each column an alert operand; the README states each rule and what it misses.
- The recorder tapes the whole book and the prints of each pane's order-flow symbol, active or shelved, as well as `recorder_tape`'s, in 100 ms columns that survive a restart and lose at most the open minute to a kill; `recorder_tape_gb` (default 20) caps the recorded days across symbols.
- Order flow's heatmap reads its history off the kernel's book tape at the zoom's width, `span_ms` up to an hour, and hatches the spans not recorded.
- Order flow: `prints`, `delta` and `footprint` answer history a day back (`reach_s`), in 5-minute pieces (`piece_s`) fed through the same folds as the live rows, so a fresh BTC-USD chart fills its view progressively with delta counted from the session start. `delta` and `footprint` gain nullable `tape` (the provider whose prints a row counts) and `sampled` columns; the legend shows "via <provider>" and a Sampled pill.
- A Robinhood equity tape is sized and ranks after every whole tape as a sample (`Facts.sampled`); the recorder leaves a sampled second's volume null.
- Wire 0.12.0, breaking: the last instant a draft's place (`DraftPlacing`) or a position's act (`PositionAct`) may arrive, Unix milliseconds, is `expires_ms`, not `expires_at`, which is refused 400 `bad_ask`.
- Wire 0.12.0, breaking: `LinkInFlight.since_utc`, `LastLink.at_utc`, `ReportEntry.at_utc` and `FillPreview.bar_utc` are Unix seconds, integers, not RFC 3339 strings.
- Wire 0.12.0, breaking: a spread's net (`NetQuote.ts`, `net_ts` on `get/quotes`) carries a null time where a leg's quote has none (Yahoo's), where the read was refused 409 `no_source`.
- Wire 0.12.0, additive: every answer and socket upgrade carries `x-taji-api`, the wire's version, beside `x-taji-version`, the release.
- Wire 0.12.0, additive: a socket's `Auth` may carry `api`, the wire's version its client was written for; a good token beside another version than the kernel's, or beside a member `Auth` lacks, closes 4400 naming it, not 4401.
- Plugin API 0.4.0, additive: `taji.json` holds the strategy lane as `Strategy*` `$defs`: what a lane asks (`StrategyMessage`), what the kernel sends it (`StrategyKernelMessage`), and the `taji-automation/1` hello and its answer (`StrategyHello`, `StrategyHelloAnswer`).
- Plugin API 0.4.0, additive: `taji.json` names every query word and column the kernel keeps for itself, each refused already, and an unknown field in a manifest is refused naming the contract version this kernel speaks.
- Plugin API 0.4.0, additive: a process source's `bars` table may carry `clip_s`, how many seconds behind now its history bars publish; the hub stops each history read that far short of now, as it does for Yahoo.
- Wire 0.11.0, additive: a `link.venues` entry (`LinkedVenue`) carries `plans`, whether the venue has a plan the kernel probes (`LinkFacts.plans`, Alpaca's), so a `null` `tier` is not detected rather than none; Connections draws Alpaca's Plan row as Not detected with Check again.
- Plugin API 0.4.0 and wire 0.11.0, additive: a manifest's `[details]` (`Details`, `Shot` in taji.json) carries a plugin's longer description, 1 to 2,000 characters of plain text, and at most 6 screenshots, each `ui/<name>.png` of at most 1 MiB with a caption. A `GET /read/plugins` row carries it as `details` (`PluginDetails`: `text`, `shots` of `PluginShot`: `src`, `caption`), an offer carries `details_text`, and `GET /plugin/<id>/shot/<n>` serves a seated plugin's `<n>`th screenshot, enabled or not. GEX declares one.
- Wire 0.10.0, additive: `data/freshness` carries `delays` (`ClassDelay`: `class`, `lag_s`), each linked source's classes a minute or more late; Connections' Delayed chip reads it and names the late classes of a provider late on only some (Yahoo `D · Futures 10m`, Alpaca `D · Equities 15m`, its crypto being real-time).
- Plugin SDK, unversioned while 0.x: `Facts::now_only` names `(class, product)` pairs rather than products, and `Facts::named_lists` names the slugs of a provider's own lists, asked as `screener?list=<id>:<slug>`.
- Plugin SDK, unversioned while 0.x: `@taji/plugin`'s `Unserved` takes `cls`, the class whose coverage it names, and `View` may be `settings`.
- Wire 0.10.0, additive: `POST /verb/link/data/reopen` (`DataReopened`, `Reopening`, refusal `not_reopenable`) starts a provider's feed again; a bars `status` frame's `down` (`DownProvider`: provider, reason, `reopen`) names a provider whose feed is down, and the chart's status card offers Reopen.
- Plugin SDK, unversioned while 0.x: `@taji/plugin` exports `DownProvider`, and a chart's bars state carries `down`.
- Wire 0.11.0, additive: the `political_trades` product (`GET /get/political_trades`), a row per trade a member of Congress disclosed, its amount the disclosed range; a `screener` `list=<provider>:<slug>` asks a list that provider names, refused naming its slugs when it names none; a `chains` row carries `bid_size`, `ask_size`, `last_size` and `breakeven`, and its `probability` `be_short_iv` (`p_be_short_iv` on the Arrow row); `earnings` rows carry `call_utc`, `call_url` and `report_time`, and `news` rows `category`, `kind`, `popularity` and `reactions`.
- Wire 0.11.0, additive: `get/quotes` and `/ws/market` `quotes` rows carry `volume`, the day's volume so far as the vendor states it, null where it states none.
- Wire 0.11.0, additive: `data/liveness` carries `down` (`DownProvider`: provider, reason, `reopen` and `state`, one of `starting`, `sign_in`, `retrying` or `stopped`, who acts) for each linked provider whose feed is down, and a bars `status` frame's `down` carries `state`; Connections shows a provider's reason under its row with Reopen, and the chart's card is titled by `state`.
- Wire 0.11.0, breaking: `robinhood-web` leaves the provider word (`x-taji` words `provider`, and the `x-taji.only` provider lists; it was in no request `enum`) and its link form leaves `GET /read/link/forms`; `link/venue/start` no longer starts a captured provider's sign-in and answers `VenueLinked` (`WebStarted` and its 500 `spawn` are gone), `link/data/link` takes no `secret`, and a link form carries no `handoff`; additive: `link/data/reopen`'s 409 `not_reopenable` also names a provider that is off or not seated, `link.data` rows carry `options` (`LinkedOption`: key, label, caption, on, `state` as `LinkedOptionState`), a provider with options is always a row, a tick stream's `status` names `down` for an option's products, and a coverage row carries `with_option`.
- Wire 0.11.0, additive: `POST /verb/link/data/sign_out` (`SigningOut` `{provider, option}`, `DataSignedOut`, refusal `not_signed_in`) switches a provider's option off, then its source forgets the sign-in the option keeps; `LinkedOption` carries `signed_in`, and its `state` is `null` while the option is off.
- Plugin SDK, unversioned while 0.x: `Source::switch` (the hub tells a source whether it is read now), `Cx::moved` (a source tells the hub its `down` changed), and `Source::option_signed_in` and `Source::option_sign_out` (whether an option keeps a sign-in, and forgetting it).
- Wire 0.10.0, additive: each class of a `readiness` carries `short`, the sentence in a list's few words (`Ready · Yahoo Finance`, `Needs a source · Alpaca, Databento +2`, `Not available`); the Catalog shows it, the sentence in its tip.
- Plugin API 0.4.0, additive: a `[[ui.panes]]` row may carry `description`, one sentence of at most 200 characters, the catalog's line under its label (`UiPane.description` in taji.json).
- Wire 0.10.0, additive: an approval carries `stakes` (`Stakes`: the act's verb, one sentence, side, cost, share of buying power, stops, risk, fee and rows), a strategy's arm and resume too; an agent permission's `acts` carries `stakes` and `waits`, and where `waits` names a later approval the kernel answers the permission `allow_once` unframed; `GET /read/trading/<acct>/awaiting` lists the orders waiting for approval on an account (`AwaitingOrders`), framed `changed trading/<acct>/awaiting`.
- Plugin SDK, unversioned while 0.x: `@taji/plugin` exports `AwaitingOrder` and `AwaitingOrders`, and a pane with `[ui] trades` may read `trading/<acct>/awaiting`; the chart draws an order waiting for approval faded at its prices, each pill `Awaiting approval`.
- Wire 0.10.0, additive: an alert's fire, a fault of a tool your agent wrote and a strategy Taji held can each start a turn of your agent on a chat of its own, only where you opted in (`notify.agent` on a watch; the setting `taji.agent.wakes`), which on the agent's token waits for your approval. `GET /read/agent/wakes` lists those turns (`WakeLog`) and `POST /verb/agent/wakes/read` marks them read; the refusal code `wake` is new.
- Wire 0.10.0, additive: the store keeps each held chain snapshot's `feed`, so a `get/chains` page read off the store carries Yahoo's `delayed` feed and its `delay_s` as a live read does; a plugin's `chains` stream frame carries `delay_s` the same way.
- Plugin SDK, unversioned while 0.x: a `chains` batch off a delayed feed carries `delay_s`, its seconds late, on a `get` and a `stream`: `taji-sdk`'s `Batch.delay_s`, `@taji/process`'s `Batch.delay_s`, the Python answer's `delay_s`.
- Wire 0.10.0, additive: a `get/quotes` and `get/trades` row carries `delay_s` beside `delayed`, how many seconds late a delayed row runs (keyless Yahoo's futures 600), null where its provider states none.
- Wire 0.10.0, additive: figures the kernel derives off a delayed read say so as a quote row does: `read/options/payoff` carries `delayed` and `delay_s`; a `get/statistics` row carries nullable `delayed` and `delay_s`, set on an `implied_move` off a delayed chain; a `get/chains` page's metadata carries `delay_s` by underlying beside a delayed `feed` (keyless Yahoo's options declare 900).
- Plugin SDK, unversioned while 0.x: `ChainBody.delay_s`, the kernel's seconds late of a delayed chain.
- Plugin SDK, unversioned while 0.x: a delayed `DayQuote` carries `delay`, `{provider, delay_s}`, the kernel's who and how late, beside `delayed`; `Ticks` carries `delay` the same way; `ChainBody.feed` may be `delayed` and `ChainBody.provider` names who served it; `DelayedChip` is the D a pane draws for them.
- Wire 0.10.0, additive: `wire.json` gives every operation an `operationId`, its route's segments joined by `.` with a binding `<x>` as `by_x` (`verb.trading.orders.by_class.place`); each route's refusals as `responses` by status over the shared `Refusal` schema; `enum` on the order doors' `{class}`, the words they already took (any other was and is 404); and examples: a request for the order doors' place and preview, the draft's stage, edit and place, cancel, `get/bars`, `get/quotes`, `get/chains`, `desks/new`, `studies/run` and `watches/add`, and a response for each core JSON route whose answer a wire fixture or docs example captures.
- Wire 0.10.0, additive: a chain's row and a spread's leg carry `last_ts`, the last print's vendor time where the vendor dates only that (Yahoo's), beside `ts`, the quote's.
- Wire 0.10.0, additive: the `ui` node carries `floor` (`FloorGap` or `null`), the Windows update this machine lacks to run a process plugin or Python source, and the welcome board names it on first run.
- Plugin SDK, unversioned while 0.x: the Python (`taji`) and TypeScript (`@taji/process`) SDKs offer every plugin verb the Rust SDK does.
- Plugin API 0.4.0, additive: a child's socket answers on macOS. A `child` ask's answer carries `sockets` (`taji.json`), where its process connects: on macOS the kernel's mirror in its `tmp`, relaying each connection to a process in the child's group, so there a socket is reached while the process that last bound or listened on it is alive; elsewhere the child's directory. `taji-sdk`'s `ChildId::connect` follows it.
- Plugin API 0.4.0 and wire 0.10.0, additive: a `[[ui.panes]]` row with `page = true` (at most 4 a plugin) opens from the left bar on the active desk under its own icon and label, and installing asks consent to it (`UiPane.page` in taji.json; `PluginPane.page` and `PluginPaneSummary.page` in wire.json).
- Plugin SDK, unversioned while 0.x: a pane reads every hub product but the private roots (orders and accounts, keys and links, the agent, plugin admin, desks, devices, run logs and `recorder`), streams included.
- Plugin SDK, unversioned while 0.x: `@taji/plugin/kit` gives a pane Taji's own parts (`Dropdown`, `Float`, `Table`, `Said`, `Switch`, `Segmented`, `TabBar`, Base UI's `Dialog`, `Tabs`, `Menu` and `Popover`, and the lucide icons it uses), each held by the type check to the real component.
- Plugin SDK, unversioned while 0.x: a written pane takes npm packages, declared in `package.json` and bundled at the write, and its own CSS sheets.
- Plugin API 0.4.0 and wire 0.10.0, additive: `[ui] trades = true` lets a pane read every account's trading and stage drafts in Taji's ticket, and ask to place one: each place waits for the person's approval, one pending place per plugin; a pane never approves or arms. An approval and a proposal name the pane that asked (`pane`, a `PaneRef`).
- Plugin API 0.4.0, breaking by `docs/reference/compatibility.md`'s table (a raised bound), unbumped as the window answers the frame's calls from the same build: `usePickedAccount(cls)` in `@taji/plugin` follows the account picked for one class, and the frame's `picked` call beneath it takes the class as a second argument.
- Wire 0.10.0, additive: a plugin's row carries `orders`, whether it declares `[orders]` and so may opt in to trade live.
- Wire 0.9.0, additive: `/get/depth` takes `composite=1` on a live crypto book held with `hold`: one book summed across every linked venue's, its rows stating `venues` and `missing` (nullable columns); a part silent 15 s leaves the frame and is named in `missing`. Order flow's `depth` takes `composite`, and the Liquidity legend names the venues and `without <venue>`. The Ladder never reads a composite.
- Plugin API 0.4.0, additive: a plugin holds up to 32 rows in each `[ui]` table and 32 open feeds (was 16).
- Plugin API 0.4.0, additive: `[orders]` (`classes`, `kinds`, `reprice`, `runs`) declares what the strategies a process plugin proposes may place. Its consent line names them, a plugin shipped with Taji declaring it waits for your consent by hand, and a compiled-in or written plugin is refused it. Nothing acts on it yet beyond consent.
- Wire 0.9.0, additive: a study tally carries `interval`, the Wilson 95% interval on `hits / n` as `[lo, hi]`, absent where `n` is 0; the study card shows it beside each count.
- Wire 0.9.0, additive: the recorder keeps a tape of the items `recorder_tape` names (`recorder_tape_days`, default 30): each one's quote and prints, a row a second with no window. `tape=1s` on `get/quotes`, `get/depth` and `get/trades` reads it off the store, and a quote tail at a recorded second is answered off it unbilled. `Recordings` carries `tape_bytes` and `tape_days`.
- Wire 0.9.0, additive: `get/depth?tape=<width>`, a multiple of 100 ms from `100ms` to `1d`, reads the recorded whole book off the kernel's flow store, `flow.db`, in frames with `levels` (1 to 1000), `ticks` and a `peak` per level, and `spans` naming each recorded run; `get/trades?tape=ticks` reads each recorded print. `Recordings` carries `flow_bytes` and `tape_gb`.
- Wire 0.9.0, additive: `layout/keep` takes `due`, `close` (absent, as before) or `pre_open`: a kept study or table runs again at 09:00 New York on each US equities session day, ready at the open. `StudyRun` and `Table` carry it as `due`.
- The trading root's strategy door (`TradingRoot::door`): a strategy's decision, place, cancel, reprice and discrepancy table. A place names a decision journaled first and stays inside the row's declared orders and its side; a held row cancels and reprices nothing, and no strategy cancels a protected entry that filled. No route or lane reaches it yet.
- The strategy door's reads: a row's `facts` and its `feed` from a mark, a `sight` of the venue's positions on the underlyings it lists (from a pass begun within 10 s, else one pass shared by every waiting sight), and `bars` only where the row declares them, off the store and the live stream, buying nothing.
- Plugin API 0.4.0 and wire 0.9.0, additive: `taji.marks`, a stock renderer of a `values` or `marks` product, draws a `[[ui.layers]]` row's `marks` (`LayerMark`: rects, bands, segments, circles and labels), every position a column the product declares, checked at parse; a written plugin may draw with it.
- Plugin API 0.4.0, breaking by `docs/reference/compatibility.md`'s table (a new `oneOf` branch), unbumped as the window answers the frame's calls from the same build: `usePaneState` in `@taji/plugin`, and the frame's `state` call beneath it, keep a pane's declared state and a labelled `useScrollRegion`'s offset across its next version. The window replaces a pane's frame once the next has drawn, so a new version shows no blank pane.
- Plugin API 0.4.0, additive: a `[[products]]` row takes `piece_s` and `reach_s`: the host walks a history read in pieces, newest first, never past `reach_s`, and live keeps its own seconds.
- Wire 0.9.0, additive: a trades feed frame and a `get` with `rows: true` carry `provider` and `sampled`. Coinbase and Kraken read trade history over REST; crypto trades history follows the live venue.

### Changed

- An account's approval settings belong to that exact brokerage account. After this update every account's approvals are on and each live account needs approving once more.
- An option chain's `breakeven` is the vendor's where it states one, else strike ± the mid (was ± the model's theo), and its `time_value` and `to_breakeven_pct` follow the mid.
- Connections is a directory: Your agent at its head, cards for Brokerages, Market data and Channels, a page for every provider, linked or not, with its coverage, and Compare coverage. Each card is one tab stop, and ↑/↓, Home and End move between rows. Settings (⌘,) is a page of its own: Vault, Recorder, Startup and Voice.
- On the phone every touch target is at least 44 px.
- The Plugins sheet is a directory of equal cards: each plugin's mark (GEX, Order flow, Dark pool and Sector heatmap have their own), its description, one line of what it adds, its state once (`● On` or `Off`) and why it is off; Taji is one card, and a registry not set up is a line at the foot, not an error.
- Corners are at most 12 px: floats, menus, dialogs, the ticket, the link sheet, alerts, the composer and page cards; pills, switches and the dock stay round.
- Faint text (`--ink-3`) reads at least 4.5:1 on grounds, cards and glass; it read 4.47:1 on cards and the composer.
- Opening the ticket takes 40 ms at p95, was about 50: a switch between mouse and keyboard restyled the whole window, and now restyles only the focused element.
- An option chain no linked source serves says what would serve it and why, on desktop and phone, in place of a bare `501` line.
- Connections' cards: Schwab's feed reads Real-time if entitled, and Robinhood Agentic says it needs a Robinhood Agentic account.
- What Taji computes off delayed data carries the D too: the strategy builder's payoff and what-ifs, and a card's product row (an implied move) the kernel marks delayed, each with how late; the option chain's D says how many minutes; `data/freshness` lists keyless Yahoo, its futures 10 min late.
- A chart plugin layer whose newest row is delayed, or whose stream is, draws the D with its minutes in its legend row (`Delayed 15 min`), in place of the `15 min delayed` pill.
- Delayed data is marked wherever it shows, as TradingView marks it: an orange D in the chart legend's status pill and beside the last price, on each watchlist row, in the DOM's head and on a delayed last print's rung, after the ticket's symbol, beside the phone's header price, and once in the option chain's head (and its surface, finder and builder) when its feed is delayed; its tip names the provider and how late (`Delayed data: Yahoo Finance is 10 min delayed`), and a tap or the keyboard reaches it. The DOM no longer arms its market buttons off a delayed print.
- The first run leads with Connect your agent: the board lists the agent apps Taji finds, each with Connect, and Get started is a plain primary button. An empty agent chat always offers the playbooks; the generic starter questions are gone.
- The API reference's descriptions say what each field and route means in plain words; Rust links and design notes no longer leak into `wire.json`.
- Robinhood Agentic places orders: its link is no longer refused until a live walk.
- Robinhood Agentic places option spreads of up to 4 legs (options level 3 on a margin account), and its bars read 75 symbols a call, was 10.
- The packages carry ruff, ty, tsc and Biome, so a written plugin declaring no packages is checked at its first write without reaching PyPI or npm; the installed size grows 163 MB on macOS and 206 MB on Windows.
- The Agent panel runs Claude Code and Codex on the Bun Taji ships, so neither needs Node, npm, `claude` or `codex` installed.
- O4 (decision 0013 replaces 0012): a pane may stage an order draft into Taji's ticket and ask to place it; a pane's place always waits for the person's approval, whatever the account's approvals setting, and the approval names the pane. A pane never approves its own order.
- Order flow's hour heatmap answers in about 1.5 s, was 3.7 s: a book tape page reads only its own frames and builds its rows straight into Arrow, the host writes a plugin's `rows: true` answer once off the Arrow, and the Rust SDK reads an answer's rows typed.
- Order flow's `taji-orderflow.depth` is no longer `store = true`: its history is the kernel's book tape, and rows it stored before stay where they are.
- A study's costs read one quote per event, a tail at the entry bar's end, honoured by Massive, Alpaca and IBKR; Databento reads its last 10 s.
- **Breaking** Written indicators: `text::format` and `d.time` take UTC seconds, as `bar.time` is, and `bar.phase` is -1 where it is unknown. A script that multiplies `bar.time` by 1000 for `text::format` must stop. A stored version that no longer compiles is named in the log at start and on its chart.
- A patch release can be rolled back: an older patch starts on a newer patch's folder.
- `taji quit` exits 3 when it refuses because Taji holds exits.
- The agent's bridge finds Taji by the port it wrote when `TAJI_WIRE` is unset.
- An agent that is not installed says why under its own name, with a link to get it, and Try again retries only what failed.
- TradeStation's and Interactive Brokers' two buttons name the account they open, paper or live.
- A new desk gives the column beside its chart more width, so the watchlist's columns fit.
- Wire 0.10.0, breaking: automations are strategies: `/read/strategies` and `/verb/strategies/…` replace `/read/automations` and `/verb/automations/…`, the `Automation*` types are `Strategy*`, the event kind `automation_held` is `strategy_held`, a link account's `automations` is `strategies`, and the frame's change path is `strategies`. Armed rows stay armed; the plugin lane, the child's hello and the Rust SDK's `automation` module keep their names.
- Wire 0.10.0, breaking: a draft's `actor` may be a pane's (`Actor` gains `Pane`); its proposal names the pane in `pane`, its `chip` reads `STAGED · <who>'s pane` and its `verbatim` `<who>'s pane staged this; sending is yours.`, and a chart's staged line wears `pane`.
- Plugin SDK, unversioned while 0.x: a written plugin's write takes 96 files and 1 MiB of text (was 256 KiB), and a pane's bundle is at most 8 MiB.
- Wire 0.10.0, breaking: a strategy's `arm` and `resume` are the agent's too, effect `asks` (the MCP `commit` tool) where it was `write`. The agent arms and resumes a paper or sim row on an account whose approvals are off, within its proposal's caps, and that row trades on after the agent's session ends until it is halted, disarmed or expired, or approvals are turned on; a live row or one whose approvals are on stays yours by hand: the agent's arm or resume of one parks for your approval (202), one per strategy (409 `busy` for a second), and only where your approval could make it succeed, its `preview` the whole arm form or the row. The agent's resume lifts its own hold alone, and where you hold the row it parks for your approval; its disarm of a row you held keeps your reason, and its arm of that key parks until you arm it. Your approval arms or resumes by hand after measuring it all again: a form changed, a row armed again, or a hold or condition moved since the agent asked is 409 `consent`. A phone inside its by-hand window arms and resumes as the by-hand sheet token does, and past it is 401 `passkey`.
- Wire 0.9.0, breaking: a study's net `points` are on the bars' split basis, and `points` (with `usd`) is omitted where a symbol's corporate actions are refused.
- Wire 0.9.0: a `get/quotes` with `limit` and no `from` reads a history tail.
- `TradingRoot::cancel_as` and `replace_as` refuse a strategy (`OrderSource::Seat`), which acts through the strategy door; `place_seat`, `declare_policy` and `journal_decision` are no longer public.
- Rust SDK, breaking for a hand-built `Batch`: `Batch.clamped` gives way to `Batch.cursor`, beside new `Batch.provider` and `Batch.sampled`.
- Wire: `POST /verb/ui/settings/set` refuses a name neither Taji nor the window has, and a value of the wrong type. A venue's coverage row says `unplaced` where Taji sends the class's orders and nobody has placed one live yet.
- Wire: a provider's `cost` may be `plan`, a paid subscription and then nothing a read, and a `fields` refusal of `channels/link` and `voice/link` carries `field`, the first field missing.
- Wire: a refusal `held_exits` carries `remedy`, how to accept the exits, apart from `reason`; `positions/<symbol>/close` and `/reverse` take an item (`equity:SPY`) too, and a word that names no instrument is `404 unknown`.

### Removed

- Robinhood Web's link, its stored sign-in, its direct client and its environment switch; `taji link robinhood-web` and the agent's Chrome capture; the Plugin SDK's `Seat::Captured`, which only it used; a Robinhood Web sign-in already in your vault is deleted once, at the next unlock, logging `link: removed robinhood-web's stored sign-in; Robinhood now reads through its MCP`.
- Plugin SDK, unversioned while 0.x: compiled-in plugin pages and forms (`Plugin.forms`, `formOf`, a compiled-in plugin's `pages`, the `window@1` slot), `TAJI_UI_PLUGINS`, `TAJI_UI_SOURCES` and `TAJI_UI_OUT`; a page is an installed plugin's `[[ui.panes]]` row with `page = true`.

### Fixed

- A draft left on the ticket is judged and priced again after a restart: it stood at "ASKING", a spread at "Pricing the spread", until it was edited.
- With no brokerage linked, the Strategy builder draws an option's or a spread's payoff, prices its 33 setups and a ticket shows a spread's mid off Yahoo's delayed chain, marked D: all were refused, as Yahoo dates no quote. The simulator refuses a spread off a quote with no time, which it left working with nothing to fill it, and the ticket says so first. A live spread draft never rests at a delayed mid: state its net.
- On Windows a first start could open a window that never loaded until Taji was restarted: the check of the plugin sandbox waited on a pipe the window held open.
- On macOS a plugin process started at low priority always runs there: one start in about twelve ran at normal priority, where the renice landed while its shell was starting.
- A pane closed as the picked account changes raises no error in the window.
- Robinhood's curated lists read as rows (`GET /get/screener?list=robinhood-agentic:<slug>`): each was refused, "does not take list". The wire's screener `list` names `robinhood-agentic` among its providers, additive.
- A Robinhood Legend order book asked before its chart settled on another market is refused, or served by the next provider, instead of staying live and empty.
- A live Robinhood Legend option chain opens any expiry you pick, near or far, and keeps the one already open; before, asking again closed it and another could restart the Legend window.
- Changing a Robinhood Legend chart's interval no longer restarts the Legend window when the page is still drawing its charts.
- The Robinhood Legend window no longer has Chrome pile up memory: the page's accessibility tree with every later change queued to it, copies of up to 200 MB of its responses, and the page before each reload.
- Asking Robinhood Legend for a symbol whose name holds a word Taji never clicks, such as Best Buy (BBY), The Trade Desk (TTD) or the Russell 2000's futures (/RTY, /M2K), no longer restarts the Legend window, on a chart of its own or beside others.
- A symbol Robinhood Legend does not list, /ZN for one, is refused alone, saying so. It restarted the Legend window, which paused every other pane on it.
- A Robinhood Legend chart changed just after another chart's interval no longer restarts the Legend window: Taji took the other chart's bars for the changed chart's.
- Reading history from Robinhood Legend takes fewer chart steps, so fewer reads run past their 30 s: a read already answered moves no chart, a symbol a chart streams stays there, and a chart that only still shows a symbol streaming from another is free for the next read.
- On a slow connection the Robinhood Legend window is no longer taken for hidden, which kept it from switching symbols.
- A crypto pair's 1-second bars from Robinhood load; each read was refused.
- A live quote whose feed ended comes back by itself, its last figure staying up marked until then: it was never asked again, so a future's quote stayed Disconnected after the Robinhood Legend window restarted.
- A Robinhood order that ends `failed` shows as finished, and one whose row states no fill count no longer reads as 0 filled, which could reverse fills already booked.
- A Robinhood sell whose holdings could not be read says it was not sent, not that it may have landed, and an equity order refused in words Taji does not know is checked against Robinhood's order list before it counts as refused.
- On the phone the chart's source chip no longer overlaps a layer's error marks.
- A failed account whose retry finds its sign-in expired says "Sign in again" and is not retried again: it was retried on a timer, its reason saying when.
- On an x64 Windows PC a plugin's process is told its processor (`PROCESSOR_ARCHITECTURE`), so `polars` imports: it ended on `unknown feature flag: 'sse3'`.
- The kernel no longer hangs at boot on Windows where reused process ids form a parent cycle: the compiler watch walked each process's parents upward, forever, at the first compile.
- Cancel on a live link waiting on Touch ID ends the link and closes the macOS prompt: it answered that nothing was in flight, and the prompt stayed up until answered or 60 s passed. Windows Hello's prompt still runs to its own end.
- A strategy that places an order and at once reprices or cancels it is no longer refused as not its own, nor your replace of an order just placed as not an order on the account.
- ↑ in the agent's empty composer reaches the starter prompts, ↑/↓ step through them, and ↓ past the last or Escape returns to the box: no key reached them.
- On Windows a pane your agent writes is bundled: the write's `pane` step failed with `EPERM` on every pane.
- A quit in Taji's first seconds ends at once: the sandbox check a source's first worker runs at boot held it for 10 s.
- A plugin product's read over a span answers the rows live pushed there where its `history` is refused `not_served`: Order flow's `prints`, `delta` and `footprint` read history from trades, so on a source with no trades history, `taji plugin dev`'s replay included, every such read answered `501 not_served`.
- Order flow's Liquidity layer is ready on any live book: its history is the kernel's book tape, so it no longer asks a provider's depth history and told every futures link but Databento's to link Databento.
- A book tape read with `limit` whose span begins before the recorder's first frame, or crosses a gap, pages on to the span's end: its page ended without a cursor, so Liquidity hatched the rest of a 5-minute piece as not recorded.
- Keyless Yahoo's futures quotes and prints stream `delayed`, 10 min late (the status's and each row's `delay_s` 600), not `live`; and each symbol of one tick stream states its own provider's delay, not the first symbol's.
- A symbol Yahoo cannot spell (an index such as `$GEX`) is refused `501 not_served`, not `502 vendor`, so a read falls past it to the next source; a GEX levels read over a plugin's index no longer fails on its prior close.
- Connections lists your agent apps (Claude Code, Claude Desktop, Codex, Cursor and others Taji finds) with Connect, which registers Taji and installs its skill there: connecting one took terminal commands.
- A study run that measured no symbol no longer counts as a variant, so its rerun reads "Variant 1 of 1".
- An exit Taji holds keeps a Linux computer from idle sleep, serving your phone does on Linux and Windows too, and the agent's sign-in opens a terminal on Linux or says which command to run.
- The Windows package starts on a machine without the Visual C++ redistributable.
- The macOS package ships the Touch ID helper (`taji-unlock`), so an installed Taji can unlock the vault with Touch ID.
- An armed strategy reads the bars the store holds from its `from` even where the store stops short of now, then one `missing` line; it was sent none of them unless the store was held a second past now, which a fetch never leaves.
- Order flow: a live `delta` or `footprint` second closes 250 ms past its end, as its README says: it closed on the batch's receipt, so a print arriving within the grace reopened its second, whose second row was dropped with the print in it.
- A compiled-in source's `permits` is held to at least 2, as a process source's is, and SSGA's is 2 (was 1, which left its bulk lane none: a bulk or run read waited out its 30 s)
- A plugin's `get` with `rows: true` of a clamped page carries its `cursor`, and `taji-sdk`'s `Query::cursor` sends `cursor` alone, as the kernel asks: a read past its `limit` was taken for the whole span, and its next page was refused.
- A position counts the stop of an OCO the venue works over its shares (`stops`, `stopped`); it read none.
- An account's `open_risk` counts every stop its positions list: an OCO's, a filled bracket's and a level Taji holds, as well as a plain resting stop; it counted the plain ones alone.
- Keyless daily bars carry the last session from its close: Yahoo leaves that day's close empty until it settles it, and Taji dropped the day, so gaps and daily studies before the open were a session short; Yahoo's own close for it now fills the bar, and a session a free source returned no bar for is asked again until the next session opens, not counted as held.
- The agent panel keeps each thread's unsent draft when you switch threads with `@assistant-ui/react` 0.15.40.
- GEX with no chain day held says so: a `taji-gex` read of a symbol holding none is refused `409 not_held` (a span before its first held day answers no rows) and a desk's watched symbol carries that `missing`, each saying a `get/chains` read of the symbol holds today's chain; both answered empty with no reason.
- The recorder holds the chain of every symbol a desk watches for GEX at each US session close, as a watchlist's, across restarts (`Cx::record`, the `record` message, kept in the plugin's state dir): a watched symbol off every watchlist never had a chain day recorded.
- A keyless (Yahoo) option chain says `feed: delayed` (Yahoo's options are 15 minutes late), an option's quote off it says `delayed`, and a bid or ask of 0 is empty; nothing said they were delayed, and an empty side read as a price of 0.
- An armed bracket whose entry fills at a venue that rests no pair on it (options and crypto at Alpaca and Robinhood, futures at Alpaca) now has Taji hold its exits over the filled shares, and at a venue that brackets the entry Taji holds the legs the venue does not rest; before, nothing held them.
- A daily, weekly, monthly or yearly chart holds every day once: after a switch of symbol or timeframe it could hold about a thousand days twice, and it missed the day its first year starts in, which cut that week's, month's and year's bar short.
- The watchlist's Last and Chg% are one session's: outside regular hours an overnight price stood beside the regular session's change. The extended price keeps its own column.
- A watchlist Taji cannot read says so under its column heads, not at the foot of the pane.
- The Alerts pane's Log tab keeps its word beside its unread count; its menus' rows fill the menu and their ticks fit their boxes.
- An exit suspended, watched again and suspended again is told again, and one level suspended on two accounts is told for each.
- The backup password is shown before the vault is sealed, and only "I saved it" seals it: a window reloaded while it was on screen lost it for good.
- On Schwab and TradeStation a bracket, OTO or OCO that asks for a condition, all-or-none or a hidden size is refused before anything is sent: it went out without it, at once.
- On Alpaca and TradeStation, undoing a bracket the venue refused in part leaves the exits of an entry that already filled: it cancelled them.
- On TradeStation, canceling an OCO whose first leg has ended cancels the other: it answered done and left it working. A rule's And or Or joins the rule it was written for, and an order set to start on another day is refused, since TradeStation reads the time alone.
- On Interactive Brokers, a stop or price the venue refuses to move reads at its old price, and an order edited in TWS keeps those terms at the next reprice. A stock or option held in another currency reads `SHOP.CAD`, never the US listing. A refused exercise reads as refused, and one whose answer was lost as unconfirmed.
- On Alpaca a spread of SPX and SPXW legs sends each leg's own contract, and a reprice or an exercise that timed out at the venue reads as unconfirmed, not refused.
- On Tradovate an order with exits asked as IOC or FOK is refused before it is sent, and an order, a fill or a side the answer does not state is an error, never a guess.
- On Schwab an answer that lists no positions reads as flat only where the balances say so, and an order replaced at Schwab reads canceled.
- An order that fails before it leaves Taji says "not sent" on every brokerage, where it could read as possibly live, and each order waiting its turn on a shared login gets the venue's whole answer time.
- Cancelling a bracket or a multi-target order on Alpaca, Schwab, TradeStation or Tradovate tries every order in it, even when one fails.
- On Interactive Brokers a bracket, OTO or OCO with a condition Taji cannot send is refused, an OCO's take-profit keeps the session you chose, and a future quoted in cents shows no cost basis, since IB does not say which unit it is in. A Gateway signed in as another user is an error, not an empty account, and trading resumes once a restarted Gateway reaches IB.
- On Schwab a spread or a group's entry is no longer repriced in place, which could change its other orders, and a bracket, OTO or OCO outside regular hours is refused before anything is sent.
- On TradeStation a multi-target bracket is still one working order after a restart, and a change or cancel TradeStation refuses no longer reads as done.
- On TradeStation and Robinhood an order whose answer was lost is no longer taken to be another order like it.
- On Tradovate a fill the exchange took back no longer counts, a market-if-touched order sends its trigger where Tradovate reads it, and a multi-target order whose start times out reads as unconfirmed, not rejected.
- On Debian and Ubuntu the package brings `slirp4netns`, `iptables` and `iproute2`: without them every plugin that reads the network was refused, Yahoo's quotes included.
- An approval card cut short on a phone offers only No.
- Your agent's reprice answers with the price the venue took: it could answer with the old one.
- A chart no provider streams (every chart with no key) gets each minute's bar as it closes. It stopped at the bar it opened on.
- On Schwab exits asked for the extended or overnight session are refused before anything is sent: they went out as regular-session orders.
- A desk whose layout cannot be read opens with the rest of it: the panes start empty, the file is kept beside it and a note on the desk names it. The desk used to disappear from the list.
- A damaged `remote.json` no longer stops Taji from starting: remote control stays off and says why.
- Your own indicator keeps its name on its desk when a built-in or a plugin's script comes to have the same one, and a version nobody has (`rsi@2`) is refused with the versions there are.
- `taji --help` and `taji --version` answer on stdout and exit 0, and a refused plugin's row says what its manifest got wrong. A plugin folder whose manifest does not read no longer keeps the shipped or installed plugin of that name from loading.
- On Tradovate an order your agent or a strategy places, moves or exits is sent as automated.
- A chart read that starts inside a week, month or other folded bar leaves that bar out; it was served cut short as if whole, and paging monthly bars could repeat one without end. A weekly chart across two sources shows the running week once.
- Yahoo's hourly bars fill the hours Yahoo lists with no price from its 30-minute bars, 4h bars fold from them, and an hour still missing is named in the read's `gaps`.
- An index option chain read while the index is shut is priced off its own quotes (put-call parity), with the price used as its `spot`. IV, greeks and probabilities were figured against the last cash close.
- GEX keeps the newest row of each contract of the day: reading one expiry no longer changes the day's totals or flips their sign.
- The Fed decision's `prior` on Yahoo is the decision before it, never the effective rate.
- The chart's range buttons draw the range they name, also after a zoom or an interval change, and All starts at the first bar there is. A compared symbol shows its newest price.
- Chart data downloads as a CSV of plain numbers with ISO 8601 times, each column once, and "as of" is what the last bar covers, not when it was read.
- A trailing stop shows its trail on the chart, in the order lists and in the Close and Reverse dialogs.
- The ticket names a cost and frees Buy only for a size and price it holds: an edit not yet taken, or refused, holds the button and says why beside the field. A price off the tick is shown rounded before Buy frees, and a stop limit's button names both prices.
- An account whose trading Taji has halted says so, and why, on its card, its menu and its ticket, with a notice that stays until you close it or trading resumes; after a restart too.
- You resume halted trading in Taji's window with **Resume trading…**, once Taji can record orders again. A halt could only be lifted by editing a file while Taji was closed.
- Every Close, Reverse and Flatten dialog names the orders it cancels, those Taji holds for a price rule among them.
- Closing, reversing or flattening a position also withdraws the orders Taji was holding for a price rule on that symbol, and until it is done no reprice, plan, bracket, rule or strategy sends an order it would leave behind.
- A close or reverse whose time runs out while it waits is refused with nothing sent. Once it has cancelled an order it goes through.
- The ladder says how long the book has had no update, though its feed reads live.
- An order's rejection is one notice with its reason, and no notice covers a Buy or Sell button.
- The option chain follows the chart's symbol until you pick one.
- The screener opens on Price, Chg % and Volume; panes that read nothing say so in a sentence; narrow panes no longer clip their buttons and sizes.
- Closing or reversing a position answers once its order is recorded, and says why where nothing was sent. A close could answer sent, cancel a bracket's exits and send nothing.
- A close and a sell of the same position sent together never flip it: whichever comes second waits or is refused.
- An option order that does not say open or close is sent as a close where the account holds the contract on the other side. It went out as an open.
- Closing an option on the simulator is refused before its exits are cancelled, with what to place instead.
- An agent's cancel of a protective exit waits for approval however its id is written.
- The simulator never fills at an old fill's price or an old chart price, refuses a futures market order outside the Globex session, and fills a coin at the coin's own quote.
- A fill reported as a running total books each addition at what it cost, so the average price and realized P&L are right.
- A filled bracket is one row of the order history, and an agent's draft that cannot be placed is refused before it asks you.
- Taji starts without waiting for a chart's data source. A source that never answered held the whole start.
- A damaged price store is kept beside as `.bad` (a second one as `.bad-2`) and rebuilt from the record of what you fetched, and where only its catalog is damaged your prices and recorded quotes and prints stay. A full disk, one that cannot be read or written, or a damaged record stops the start with one sentence that says what to do.
- An upgrade that changes the store's layout keeps the old file, your recorded tape in it, as `taji.duckdb.bad`. It was deleted.
- Unlocking where the vault's file is missing or damaged says so. Any password opened a new empty vault.
- A desk or settings file that does not read is named and kept. The desk went missing without a word, and the first save replaced the settings.
- A computer clock set wrong no longer deletes the recorded tape: `recorder_tape_days` counts days recorded, not days gone by.
- Paging through bars with no `adjustment` named works past the first page where the source serves split-adjusted bars alone.
- A ticket's notional is at the order's own limit or stop price. It was at the last price, so a limit away from the market read wrong.
- A ticket your agent stages says which of a bracket's exits Taji will hold itself, before the order is sent.
- `taji plugin check`, and the check on a plugin your agent writes, refuse a `get` the running kernel would refuse, such as bars with no `from`.
- A study that names an unknown indicator, parameter or plot is refused at the start, with the accepted names. It ran and answered nothing.
- A chart's pane header follows its symbol and interval at once, whoever changed them.
- Connections says Unusual Whales and Tradovate need a paid plan, where it said Free.
- The Tradovate, FRED and iMessage link steps speak to you, and leave the account type and FRED's question to you.
- A link form says each refusal in words, on the field it is about.
- A chart whose older bars land beside a live tick draws all of them: it could show one bar until the next zoom.
- Pivot Points stand on daily, weekly and monthly charts, relative volume leaves out a first session it holds only part of, and implied volatility's description says what it lags.
- A position nothing quotes can be closed on a brokerage account: its last fill, however old, is the price the order is checked against.
- Today's P&L is left blank while an open position has no price. It counted that position as zero.
- A `taji_sim` position is marked at its last trade where that is newer than its last minute bar, and a crypto market order there fills with nothing linked.
- Coinbase's order book sends its best 1,000 levels a side, not the whole book ten times a second.
- The Sector heatmap opens beside a stock's chart, and the Ladder opens on a symbol with quotes and no order book, showing the best bid and ask sizes.
- A symbol's day volume is the vendor's own where it serves one. A feed whose minutes carry a running total doubled it. Where the daily bar cannot be read it is summed from the minutes, and the bar is asked again less and less often.
- Symbol search finds a pair typed without its slash: `btcusd`, `btc-usd`, `ethusdt`, `eurusd`.
- Closing or reversing a position no longer warns that the venue dropped the exits Taji itself withdrew.
- When the disk fills, an order or a close is refused because trading is halted. It was accepted, then vanished until a restart.
- A trading halt's event says why trading stopped.
- A position plan or staged draft that does not read at launch is kept beside where it was and named in a notice, where it was deleted; an account file that does not read is named too.
- The question before Taji holds an order's exits is a sentence a person reads: which exits, and that they work only while Taji runs with a live feed.
- An exit pair reads as an OCO with both its prices in Positions and orders, where it read as a market order with none, and a spread by its legs and net, where it read `?`.
- Raising a source plugin's `version` makes Taji ask it again for the bars it had kept, and never drops an answer you paid for.
- `taji plugin check` says which file and line stopped a pane from packing, and why.
- An indicator name that is already taken is refused by saying whether a built-in or a plugin has it.
- An indicator that runs past its budget says when it did, then what to do instead.
- Two plugin directories with the same id are refused naming both, `taji registry pack` names a missing `taji-plugin.toml`, and `taji plugin dev` says why it failed once.
- `taji-sdk` answers a call whose answer is over 16 MiB as one line `413 too_large`, where it sent the line and the kernel ended the process; `Product::narrow` says how to narrow a read, and `taji-orderflow`'s `depth` asks a coarser `row`.
- Wire 0.10.0, breaking: Taji refuses your agent `orders/<class>/place` and `account/market` (403 `scope`, naming the draft's stage and place): only the MCP bridge refused them, so an agent posting the wire itself placed with no draft.

### Security

- A sign-in on any venue with a live record asks your device (Touch ID or Windows Hello) first: TradeStation's one sign-in lists funded and simulated accounts, so its funded accounts linked with no check.
- A plugin that replaces its data directory with a link can no longer grant a child write access outside it: the child's spawn is refused, `500 spawn`.
- A brokerage's full account number no longer reaches `taji.log`, an account's `reason`, the journal's refusals or a problem report: a TradeStation, Interactive Brokers, Schwab, Tradovate, Alpaca or Robinhood error that named one names its last four digits.
- Electron 45.8.2, its line's latest Chromium security fixes.
- edgartools 6.7.0, which no longer brings in `orjson` and its four open advisories.
- hono, which Claude Code's adapter installs, is 4.13.28, with its [security fixes](https://github.com/honojs/hono/releases). Taji serves nothing through it.

### Known limits

- On Windows a plugin your agent writes has a Python backend and a pane without npm packages: `[process.bun]`, a `runtime = "bun"` sidecar of a process plugin and `package.json` `dependencies` are refused with a sentence saying so, since Windows' sandbox refuses Bun's reads of a read-only directory ([oven-sh/bun#48581](https://github.com/oven-sh/bun/issues/48581)).
- If you linked Robinhood Web before, it is gone: its sign-in leaves the vault at the next unlock, and Robinhood's data comes through the Robinhood card (its MCP), its Legend window the card's Robinhood Legend switch. Taji's removal of the sign-in does not end that session at Robinhood: Robinhood's own device list does.
- With the Legend window on, opening more than about five futures or crypto charts at once that Legend has not charted before can leave some without live bars until reopened: Taji adds one about every 5 s and each waits 30 s. Legend remembers them, so the next open is usually immediate. A pair Legend does not chart (ETC, for one) is refused after the same wait.
- Taji restarts the Robinhood Legend window if it ever reaches 4 GiB of memory; its live figures pause for about a minute and come back by themselves.
- Taji also restarts the Robinhood Legend window when one of its charts misses the same switch three times in a row. A history read that needs several chart steps can run past its 30 s and is refused, saying so; ask again.
- On a wide live option chain at Robinhood, the contracts Legend's own chain does not draw are polled 20 at a time: with about 350 contracts each refreshes about every 17 s.
- With no brokerage linked, the simulator refuses option orders: Yahoo streams no option bars and dates no option quote. Chains, payoffs and setups still price, delayed 15 minutes.
- If Robinhood refuses an option exercise, or an option, crypto or take-profit/stop-loss (OCO) order, with an error Taji does not recognise, Taji takes the refusal as final: it shows Robinhood's error and says to check your orders there before sending it again. A stock order is checked for you.
- Robinhood Legend's Chrome listens for DevTools on a fixed loopback port with no authentication (a pipe would set `navigator.webdriver`, and Chrome offers no token), so another user account on the same Mac could drive the signed-in Robinhood page; Taji's own client is held to its closed method list.
- A fresh chart's order-flow history walks Coinbase's trades five minutes at a time, one piece after another at 4 to 12 s each: the newest minutes draw first, the last hour fills in about 3 minutes and a day in about 15. A span already recorded reads in seconds. A session study over it (Cumulative delta from the session start) shows no value until its whole span has landed.
- A written indicator reading `taji-orderflow.delta` draws on a fresh chart only once that history has filled to its first bar, about 11 minutes for BTC-USD.
- Order types no one has placed at a venue read `sent, not yet placed live` in `docs/reference/coverage/`: try a small one first.
- On Interactive Brokers a futures stop is sent without `outsideRth`: whether it triggers outside regular hours is IB's to say, so do not rely on one overnight.
- On Windows a first start can take 5 to 7 seconds before the window draws.

## 0.4.0 - 2026-12-14

### Added

- Wire 0.8.0, additive: a study's `edge` carries `net` (`Net`), the same edge over the periods a quote was read for, each less its own quoted spread, absent where none was; each period carries `cost` (`QuotedSpread`), the mean spread quoted at its events' entries, absent unless every one was read. The card's text says the net edge, or "Before costs." where no quote was read.
- Wire 0.8.0, additive: `x-taji-untrusted` is also stamped on a refusal (a vendor's, a plugin route's), nested text, a `lapsed` answer and a Desk's saved playbooks and tables.
- Wire 0.8.0, additive: `GET /read/recorder` lists what is held while `recorder_off` is on, and each `RecordedItem` carries `label`, the product's title as the catalog words it.
- The MCP bridge and `taji read` append one provenance block for each kind of source, a refused call's included.
- Plugin API 0.4.0 and wire 0.8.0, additive: a need takes `optional`, `false` when absent: an input its product or indicator computes without, read where served. It names its product for `[grants] reads` and is left out of `readiness`; a catalog row's `needs` carries it. GEX states its daily bars so, its expected move empty without them.

### Changed

- The study card's EV cell shows the edge net of the quoted spread where the kernel serves one.
- An automated source's own reprice is held to the price its order was stamped at, and one that widens what it risks to its row's notional cap; a source whose row is killed, expired or gone widens nothing.
- An automated source whose row is killed has its unfilled entries cancelled, as a held, expired or removed one does; the exits Taji holds for it still stand.
- `TradingRoot::hold` and `release` are named by holder (`hold_as_person`, `hold_as_agent`, `hold_as_kernel` and their releases), `set_rows` answers a typed `RowsError`, and `TradingRoot::handle` is the crate's own.
- A process plugin's `[grants] reads` must each be named by a need where its manifest has a `[[products]]`, `[[kernel.indicators]]`, `[[ui.panes]]` or `[[ui.layers]]` row: a `needs` row's `product`, a pane's `reads` route `/get/<product>` or a layer's `product` (a product its own `[[sources]]` read needs none). Install, load and a write refuse one that is not, naming the entry, and a launch holds a stored written version that is not with the same sentence; a manifest of verbs alone states its reads by its grant. The `toy` scaffold and the `place` and `place-ts` examples state theirs. Not compared: a need's class and span.

### Security

- On Linux Taji's kernel can no longer be read or attached to by other programs running as you (`/proc/<pid>/mem`, `ptrace`, `pidfd_getfd`), which keeps an unlocked vault's keys out of their reach; root still can. It writes no core dump. macOS and Windows are unchanged.
- An automation's bars from the store are never a plugin's process's: the door's stored read skips a series only a process plugin holds, as its stream already did, and a span only one holds is `missing` to it.

## 0.3.0 - 2026-12-14

### Added

- Wire 0.7.0, additive: a 2xx carrying text the kernel did not write says whose in the header `x-taji-untrusted`, a list joined `, `, each source once in first-heard order, stamped where the text enters and never by its author: `vendor; source=<product>` on a `get/` or `POST /fetch` whose answer has a vendor text column, `plugin; source=<id>` on a plugin's product, node, verb or `describe` path and on `read/events`, `GET /`, `read/routes`, `read/plugins` and a Desk summary for each plugin whose words they carry, `desk` on a Desk's own words. The MCP bridge appends one provenance block per source, and `taji read` prints them to stderr.
- Wire 0.7.0, additive: `GET /read/recorder` carries `bytes`, what the store takes on disk; flipping `recorder_off` frames `changed recorder`.
- Wire 0.7.0, additive: each horizon of a study's card carries `days`, the distinct days its counted events entered on.
- Wire 0.7.0, additive: a study's card carries `recorded_from` where its events are a recorded `store = true` product: the sentence naming the New York day its recorded history starts.
- Wire 0.7.0, additive: each `DeskVersion` in a Desk custom's or saved playbook's `versions` carries `runs`, `false` for a custom's version held uncompiled (which a seat refuses 422 `compile`); a playbook's is always `true`.
- Plugin API 0.4.0, additive: a `verb` call tells its process whose token called, `by` (`local`, `agent`, `page` or `sheet`), and `taji_plugin::Call` carries it (a new member of a struct built by name: breaking for code that builds one).
- Wire 0.7.0, additive: a study's card carries `sources`, `{providers, tools}`: the providers whose bars or events it measured, in the hub's order, and each Desk custom, written plugin version or process plugin whose output it read, as a `Sourced` with `badge` `null`; a card stored before reads them empty. Taji's window draws them on the card as one line, `Sources: …`.
- Wire 0.7.0, additive: a playbook's param in `GET /read/playbooks` may carry `fills` (`symbol`, `symbols` or `signal`), what the screen's item fills; a playbook's frontmatter declares it, and the window offers a playbook whose every param without a default is one the screen fills.
- Wire 0.7.0, additive: `GET /get/<id>.<name>?store_only=1` serves a written plugin's product as its last read under the same words served it, the rows within `from` and `to` and, with `at`, knowable by it, without asking its process, so Show as table draws a faulted pane's rows; 409 `fetch_first` where no read was served.
- Wire 0.7.0, additive: an answer in `GET /read/desk/<id>/layout` carries `state` and `sentence` as a pane over a written plugin's product does, so a faulted answer draws the fault view with Fix, Show as table and Revert.
- With no agent linked, the empty ask box offers the playbooks the chart's symbol fills; a pick runs it and its card opens as the desk's answer.
- A process plugin serves a Desk, plugin API 0.4.0. Breaking by `docs/reference/compatibility.md`'s table, though every manifest that validated before still does: `taji.json` no longer refuses a process plugin's `[[kernel.verbs]]` route under `desk/{desk}/`, a `[[kernel.nodes]]` path holding `{`, or `[[kernel.fields]]`. A desk verb or node answers only for a Desk Taji holds; any other is 404 `no_node` before the plugin. A node path holding `{` is read from the process per read by the kernel's new `node` call (`{path, bindings, query}`); Taji keeps the plugin's last 64 such reads until it sends `changed` for the path or exits. See [Serve a desk](docs/plugins/desks.md).
- Plugin API 0.4.0, additive: a manifest's `desk_records` and `notices`, each `false` when absent, and `[grants] desks = ["documents"]`, each shown at consent. The hello answer carries `desks`, the ids of the Desks Taji holds, and `records`, `false` on a snapshot or stateless boot.
- `desk_records = true` gives a plugin a folder for each Desk, `<state>/plugins/<id>/data/desks/<desk id>/`, made at its seat and when a Desk is made or restored, removed under every plugin when you delete the Desk, and with the plugin's home when you uninstall it. A Desk snapshot does not carry it.
- Plugin API 0.4.0, breaking by `docs/reference/compatibility.md`'s table (new `oneOf` branches; a plugin that does not know a call answers 400 `unknown_kind`, which Taji drops): the kernel's `desk` call, `{made | restored | deleted: <desk id>}`, sent to every running process plugin as a Desk moves, a delete settling the plugin's open calls on it; and a process plugin's unasked lines `changed {path}` (its own bound nodes only), `field {node, key, value}` (at most 4 KiB, cleared when its process exits), `event {title, words?, node?, notice?}`, `search {desk, texts, found?}` (at most 16 KiB a Desk) and `busy {items}` (at most 8 of 80 characters). A line off its declarations, past its limit, or holding a control or bidi character in shown text is dropped and logged once.
- Plugin API 0.4.0, breaking by `docs/reference/compatibility.md`'s table (new `oneOf` branches): the `scan` and `held` asks, with the `more` and `stop` messages. `scan` reads `bars`, `chains`, `series` or `news` across symbols as of `at`, every row knowable by then, under `[grants] reads`, in frames of at most 512 KiB, one per credit; its end names each symbol the store does not hold. It fetches and buys nothing; at most 4 are open. `held` lists what the store holds of `bars`, `chains` or `series`, each with its dataset id. See [Read and buy data](docs/plugins/data.md).
- Plugin API 0.4.0, breaking by `docs/reference/compatibility.md`'s table (a new `oneOf` branch): the `buy` ask, a purchase or a `dry_run` quote as `POST /fetch` makes it, answered only inside one of the plugin's verb calls still open and bound to a Desk, and held to the plugin's own data budget and the device's (402 `budget` naming which; 409 `call_settled`, 403 `no_desk`, 404 `desk`). A verb answering 202 (`answers = "changes"`) stays open until its process answers it or exits, its Desk is deleted or 30 minutes pass, at most 8 per plugin (the ninth is 429 `busy`), each listed in Quit's list.
- Plugin API 0.4.0, breaking by `docs/reference/compatibility.md`'s table (a new `oneOf` branch): the `document` ask, under `[grants] desks = ["documents"]`, reads one file of a Desk's documents, 1 MiB at most, as `{name, sha256, bytes_b64}`.
- Wire 0.7.0, additive: `POST /verb/plugins/budget` (`{id, data_budget}`, answered `{id, data_budget, spent_usd}`) sets a plugin's own data budget, which starts at $0. It is answered only on the by-hand token of Taji's window: 403 `hand` to any other, `wire-token` and your agent's included. Taji's window sets it from Plugins.
- Wire 0.7.0, additive: a plugin's row in `GET /read/plugins` and in `GET /`'s `plugins` carries `data_budget` and `spent_usd` (decimal strings), `desk_records` and `notices`. An event row carries `plugin`, the id of the plugin that added it (else `null`), and `notice`; each plugin's rows are a ring of 100 of its own beside the 500 shared ones. Under `notices = true` a row may be a notice, at most one every 30 s per plugin, which Taji's window toasts as `<id> · plugin: <title>`.
- A plugin replaces its own search texts for each Desk, scored in `GET /read/desks?q=` with its `found` shown under its id, and its own busy items, which `GET /read/busy` and Quit's list show as `<id>: <item>`.
- GEX works per Desk: `desk/<id>/taji-gex/watch` keeps the Desk's watched symbols, at most 8, in its records; `desk/<id>/taji-gex/levels` reads their levels from the newest chain day Taji holds; the Desk summary's `taji-gex` key and Desk search name them; an events row, shown as a notice, says when net gamma changes sign; `desk/<id>/taji-gex/backfill` asks to buy chain days under the budget you set for GEX. Its skill gains `levels.md`.
- The Rust SDK serves all of it but `document`: `pull`, `on_desk`, and `Cx::{changed, field, event, notice, search, busy, scan, held, buy, desks, records}`. `taji_plugin` gains `Puller`, `Build::pull`, `DeskMove`, `Plugin::on_desk`, `Frame::{Field, Search, Busy, Cleared, Event}` with their `Emit` methods, `field_key` and `bind`.
- Wire 0.7.0, additive: a plugin's row in `GET /read/plugins` and in `GET /`'s `plugins` carries `fields`, each key it adds to the root or a Desk's summary (`[{node, key, description}]`), so a key read there names its plugin.
- An order your agent stages after reading a process plugin's node, or a Desk's summary holding one of its keys, names that plugin on its approval card and on the draft's proposal: `Read <id>: computed by <id>, not a Taji study`.
- Sidecars and children for a process plugin, plugin API 0.4.0. Additive: a manifest's `[[sidecars]]` rows (`name`, `run`, `runtime = "bun"`), each a helper Taji starts after the process's hello, restarts and ends with it, in the plugin's sandbox; `[process] start = "boot"`, a process that runs from Taji's start; `[process.children]` (`max`, `env`). Breaking by `compatibility.md`'s table, though no plugin that asks for no child meets them: the protocol's `child` ask with its `ok {child, dir}` answer and its refusals (`bad_ask`, `child`, `children`, `sandbox`, `spawn`), and the kernel's `ended` call. A child is refused on Windows (503 `sandbox`). `taji-rs` carries them (`Cx::child`, `Plugin::on_ended`); the TypeScript and Python SDKs do not yet. See `docs/plugins/sidecars.md`.
- Wire 0.7.0, additive: a plugin's row carries `sidecars` (`[{name, confined}]`) and `consent` (`{lines, digest}` or `null`), and `reason` may be `consent`. A plugin shipped with Taji whose grant is widened (a sidecar, a start at boot, children) waits for your consent, given by hand in the window.
- Wire 0.7.0, additive: `GET /read/plugins/<id>/health` answers for every plugin Taji runs, not written ones alone, with a `processes` row per sidecar (`sidecar:<name>`) and child (`child:<k>`) and the fault kind `off`.
- The trading root takes automated sources from code compiled into Taji: a row of limits per source on its one paper or sim account (`TradingRoot::set_rows`, kept in `rows.json`), orders the kernel prices itself (`place_seat`), holds that outlive a restart (`hold`, `release`), a feed of a source's own orders (`owner_feed`), and stored history as of an instant (`Hub::history`). No route reaches any of it yet, and a row on a live account is not put in force.
- A layer's build `Input` carries `name`, its `[[ui.layers]]` row's `label`; `taji.bubbles`' size labels print above each disc after it (`Absorption 634`), so a mark at a level keeps its figure off that level's line.
- `@taji/wire` exports `consts.maxLayerInstances`, the layer instance cap the kernel and the layer contract share.
- Coinbase, Kraken and Bitstamp as keyless crypto providers of live `depth` and `trades`; Bitstamp's book, and a Databento future's live book, are built by the kernel order by order.
- `depth` carries `suspect`, `largest`, `oldest` and `refilled`, nullable, filled where a book is built order by order.
- Order flow's Largest order, Resting time and Icebergs layers, and a `band` word on `depth` and `book`.
- Footprint figures served by the kernel: a `cells` product declaring `figures = "footprint"` gets, on each folded slice, its row height, POC, 70% value area, diagonal imbalances, stacked imbalances, delta and the running delta's extremes, under the words `row`, `imbalance`, `imbalance_min` and `stack`.
- Order flow's Volume profile layer and the `taji.volume_profile` renderer: a footprint folded over the session or the view, docked by side with its POC and value area.
- The footprint's modes (`split`, `delta`, `total`, `profile`) and its `poc`, `value_area` and `imbalances` keys; its rows follow the zoom while `row` is 0.
- The `taji.stats` renderer: a `cells` or `values` product's scalar columns as named rows per bar in the volume band's strip, filled by sign where `signed` names them; order flow's Footprint statistics layer draws each bar's delta and volume so, and its running delta's extremes on request.
- Order flow's Book prints each level's size (`book.size`, `taji.profile`'s `labels`).
- Unusual Whales: link your API token for option flow, option chains with greeks and open interest (so GEX and the options panes run on it) and daily implied volatility.
- Plugins your agent writes, in Python or TypeScript: a backend that computes a product from hub data, or a source that fetches one from a vendor through its own proxy, its key a marker. `POST /verb/plugins/<id>/write` (with `edit`, `check` and `seat`) refuses a manifest asking for more than written code may have (409 `manifest`), lints and type-checks the files under the sandbox with ruff and ty or `tsc` and Biome, runs a backend twice on fixtures and its prefix, a source's `hello` alone, then stores the numbered version and seats it; a failure is 422 `check` at its file and line and stores nothing. `GET /read/plugins/<id>/versions`, `<N>/files` and `health` read it back; `read/plugins` lists it `written`, its catalog rows `yours`. Its rows carry its version, its figures read "untested" until a study tests them, and a read, pane or approval over its product names `<id>@N` and the hosts it reaches (`Sourced.reach`). Its process tree is killed past 2 GiB resident or 240 CPU-seconds in any 60 s.
- `taji-sdk`'s `Refusal::is_unserved()`: whether a read was refused because no source serves it (`404 not_listed`, `501 not_served`).
- `@taji/process`, the TypeScript SDK a written plugin imports, run on Taji's Bun through `taji-process.js`, which ships with its declarations.
- The docs name each language and runtime a plugin is written in: a process in any language that speaks `taji-plugin/1`; Rust on `taji-sdk`, or compiled into the kernel on `taji-plugin`; Python on CPython 3.15 on the `taji` SDK; TypeScript on Bun on `@taji/process`, and in the window on `@taji/plugin`. Your agent writes Python or TypeScript. An indicator is Rust, compiled to WebAssembly and run in a sandbox: the Linux package compiles one today, the macOS and Windows packages from their next release.
- An environment per written plugin, with any package, laid on demand. Python's `packages` resolve to a hashed `requirements.lock` (binary wheels alone) and `package.json`'s `dependencies` to a `bun.lock` (install scripts off), stored with the version and laid once per lock into the state dir from PyPI or npm, under the sandbox behind a proxy admitting that registry alone; the four checkers are laid the same way at the first write in each language, and nothing of either ships in the app. Offline, a write that needs a lay answers 503 `network` naming the host and stores nothing.
- Wire 0.7.0, additive: a study row's `distribution` carries `below` and `above`, the base's bars outside its bins scaled to n; the card counts them at each edge.
- `draft/stage` and `draft/edit` take an optional `rationale` from your agent, plain text up to 500 characters, shown on its proposal as `actor.rationale`.
- Wire 0.7.0, additive: an outcome row and an event carry `draft_rev`, the `rev` of the draft that sent the order, else `null`.
- Wire 0.7.0, additive: an order of ours (`PlacedOrder`) carries `draft_rev`, the `rev` of the draft that sent it, else `null`, kept across a restart; the agent's placed line reads it off the account's orders, not the events log.
- Wire 0.7.0, additive: a study's `product` and `distance` features take an optional `on` symbol beside their column (`{"product": {…}, "on": "index:$VIX"}`), the symbol whose rows they read, else each event's; the study's data needs list that column on the class of `on`, else of each of its symbols.
- Wire 0.7.0, additive: each Desk keeps its own takeaway, read at `desk/<id>/takeaway` and framed when it changes; `ui/takeaway` is the newest takeaway of any Desk. `ui/takeaway`'s verb takes `{desk}` to clear that Desk's alone, and `at_utc` beside it to clear it only while it is that takeaway.
- Wire 0.7.0, additive: a study's `close` feature takes an optional `timeframe` (`{"close": {"symbol": "index:$VIX", "timeframe": "D"}}`), the interval of the bars it reads, the study's when unset: at each bar it reads the newest of them closed by that bar's end, so `D` is the last session's close. The `index-day-trade` playbook's VIX split reads it, drops its `vix_product` and `vix_column` params, and is served by any provider of `index` bars.
- Wire 0.7.0, additive: a study's `only` keeps the events whose feature at the entry bar is above a figure, or with `holds: false` at or below it, an unread one dropped; the base rate stays every bar, so a narrowed card counts what that `splits` side does. Refused with `window`, as `splits` is.
- Wire 0.7.0, additive: a `read/plugins` product row carries `figures`, its manifest's word (`footprint`), else `null`; a `[[ui.layers]]` row carries `bars`, its read folded onto the chart's bars in any slot (`taji.stats`'s always, `false` refused), and `height`, a `foot` layer's strip in CSS px, 12 to 240. `taji.stats` and `taji.columns` are refused off the `foot` slot.
- Wire 0.7.0, additive: a study card carries `narrowed`, the spec's `only` in words ("Only where gap is above 0"), `null` unnarrowed; the card's text says it.
- Wire 0.7.0, additive: a takeaway fact's `to` anchor takes an optional `row`, at most 40 characters and not with `price`, served back unchanged for the window to ring that pane row.
- Wire 0.7.0, additive in a request, breaking in the answers that echo a spec (`StudyRun.spec`): a study's `splits` and `only` take a `trigger` feature (1 where the trigger fires at the entry bar, else 0) and a `column` feature (a column of the event's own product row; a null puts the event on neither side), both refused beside `window` and in `near`.

### Changed

- Wire 0.8.0, breaking: Desk custom indicators and saved playbooks keep version history with optional one-line `note`s (`GET /read/desk/<id>/{indicators/<name>,playbooks/<playbook>}/versions`, `POST /verb/desk/<id>/{indicators/<name>,playbooks/<playbook>}/seat`, and `GET /read/desk/<id>/catalog/playbook/<id>@<N>`; a second `playbooks/write` keeps the first, and legacy flat `playbooks/<id>.md` files move to `1.md` at boot); a custom's catalog `id` is now its bare name, so one picked from the catalog follows a revert or the agent's next write, while bindings and alerts saved as `name@N` keep that version.
- A study run without `revises` revises the newest study on its desk asking the same question over the same symbols (the same playbook, else the same events kind naming the same product, table or trigger, the trigger's numbers aside), so asking "Is this real?" at 3%, then 4%, reads variant 2 and divides the bar. A pane over a written plugin's product wears the badge of the newest study of its rows, on whichever column it tested, where it read the `score` column alone.
- Wire 0.8.0, breaking: `POST /verb/plugins/<id>/seat`'s `x-taji.gate` is `plain` where it was `none`. Its gate refuses the plain `page` token 403 `hand`, and a phone's device token past its passkey window 401 `passkey`; `local`, the agent and the by-hand page are admitted.
- Wire 0.8.0, breaking (a new `oneOf` branch of `StudyFinding`): a study spec takes `each_event`, which a playbook whose card leads with `each_event` sets on its studies; its rows' `finding` reads `each_event` with every case over the floor, and no mean, quantiles or `edge` at any n, so Should I hold this through earnings? lists each past report's reaction however many there are. A study's text lists each case of a row under the floor or so, its day and return, where it said each case was listed and listed none.
- A layer's box texts print at one size, the largest from 12 down to 9 px at which every text fits; a number of 1,000 or more takes the longest of `1.07K`, `1.1K`, `1K` that fits, and a layer where some text fits no form prints none, its fills still drawn.
- A `dock` is a column no other layer draws under: the best bid and ask lines, bubbles, footprint cells and the statistics band end at its left edge, and its figures draw over the last-price dash.
- `taji.stats` fills every row's cell by its size (`muted` where unsigned) from 0.04 to 0.96 of the bar's span, names each row in the price gutter with no price tick beside the band, and takes 16 px a row unless the manifest row sets `height`; a stock builder's `footRows` hook answers the names.
- A `foot` layer holds its band only while it draws or its first build is pending; an empty, faulting or daily-chart band is freed, and the candles' volume returns.
- Plugin API 0.4.0, breaking: a manifest's `skill` is up to 16 `.md` files in its package, 64 KiB together, each path's segments `[A-Za-z0-9_.-]`, none ending in `.`, and no two paths the same but for case. Each is shown at consent and laid at `skills/taji/references/plugins/<id>/<path>`, its `SKILL.md` included, and listed in `references/plugins.md`; a plugin no longer seated loses its folder there. The core `SKILL.md` holds no plugin section.
- Plugin API 0.4.0, breaking: a `[[kernel.fields]]` key matches `^[a-z0-9_-]+$` and is one of its plugin's claims or `<claim>_<word>`, for a compiled-in plugin too; a key another plugin adds to the same node is refused at seat. Wire 0.7.0, breaking in values: on `GET /` and a Desk's summary a core key wins over a plugin's key of the same name.
- A process plugin's node's `GET /describe` line ends `; computed by <id>, not a Taji study`.
- A process plugin's `get` of `bars` or `chains` reads the store alone: a span Taji does not hold is 409 `fetch_first` until you, your agent or a chart reads it, or the plugin buys it inside one of its verb calls. Its bars come only from sources admitted now. `GET /get/chains` with `store_only` over shut days alone, holding none, is 409 `fetch_first`, where it answered empty.
- While you, your agent or a chart is reading one of a process plugin's figures (a read of its node or product still open, or a live subscription to its product held), that plugin's `get` of `bars` or `chains`, and a `chains` stream it begins then, fill what a free source holds, so a plugin's pane on a fresh Desk no longer reads 409 `fetch_first` for data that costs nothing. A priced span is still a `buy`; on its own the plugin still reads the store alone.
- Consent lines: an installed plugin with a skill, or a process plugin with a verb, now says more ("Adds to your agent's skill, under references/plugins/<id>/: …"; "Can ask for data purchases while its verbs run, up to a budget you set for it, which starts at $0."), so it must be installed again: until then its row is refused "install it again" and `plugins/enable` answers 409 `consent`. A plugin shipped with Taji with a skill or a verb waits for your consent again. New lines name `desk_records`, `notices` ("Can show notices in Taji's window, at most one every 30 s.") and `[grants] desks`.
- A plugin's events row reaches no linked channel (phone, chat, webhook), notice or not, and sounds in the window only as a notice. Any plugin may add one, not only a compiled-in one; a process plugin's row names no account.
- `POST /verb/plugins/install` answers 409 `vault` where another publisher's package must forget the installed one's link while the vault is locked, and 500 `io` where its record or budget cannot be written. `POST /verb/plugins/<id>/write` refuses, 409 `manifest`, a written plugin declaring `desk_records`, `notices`, `[[kernel.fields]]`, a node path holding `{` or `[grants] desks`.
- Wire 0.7.0, breaking: `POST /verb/plugins/enable`'s body is `PluginEnable {id, digest?}` where it was `InstalledPlugin {id}`; every body the old one took is still taken. It answers 409 `consent` for a plugin waiting on consent and 403 `hand` for a consent not given by hand. `POST /verb/plugins/disable` of such a plugin forgets its consent.
- Wire 0.7.0, breaking: `PluginFault.version` and `PluginProcess.log_tail` may be `null`. A sidecar's or a child's log tail is served to the window alone; a written plugin's own is served as before.
- The plugins shipped with Taji reserve their ids and what they claim: a copy of one under `TAJI_PLUGINS` or `TAJI_BUNDLED`, or a plugin whose claims overlap one's, is a refused row, and installing or writing one answers 409 `claim`.
- Tailscale's helper runs under the same supervisor as a plugin's sidecars: restarted with a growing delay, off after five exits in ten minutes, their logs under `<state>/plugins/<id>/run/`.
- Plugin API 0.4.0, for the manifest's, the kernel columns', the refusal's and the indicator source's changes below, and a product's `figures` and the `taji.volume_profile` renderer, which a 0.3 kernel refuses. A manifest's `taji` range is `>=0.4, <0.5`. A layer's `renderer` is the schema's `enum` of stock renderers or a `ui/<name>.js` file, so a later stock renderer is an additive change.
- A folded read or stream asks a session or range slice with `grid=session` or `grid=range`, a typed word; `every` is seconds alone, and `every`, `timeframe` and `grid` are one of three. `grid` joins the words a product may not declare.
- A manifest's `[ui]` table holds at most 16 rows, up from 8.
- An indicator your agent writes, or a plugin's, is one Rust file (`use taji::*;`), compiled at write on your machine by the `rustc` Taji ships (`bin/taji-rustc/`, against Taji's prebuilt wasm32 libraries, with no C toolchain) and run in the kernel under wasmtime with fuel and a 4 MiB memory, one instance per symbol; a compile error answers with rustc's line and column. `CustomIndicator.source`, `IndicatorCheck.source`, `RecipeCustom.source`, `RecipeCustomAsk.source`, a custom's `CatalogRow.source` and `[[kernel.indicators]] source` are Rust (breaking). A stored AssemblyScript version faults where bound, and a plugin whose indicator script is `.ts` is refused at seat, each saying to rewrite it in Rust.
- Wire 0.7.0: the written-plugin routes (`POST /verb/plugins/<id>/write`, `edit`, `check` and `seat`; `GET /read/plugins/<id>/versions`, `<N>/files` and `health`); a `read/plugins` row's `written` and `source` `written`; `CatalogRow.origin` `yours`; `Sourced.reach`; `LinkForm.hosts`; `Card.stated`; an arranged answer's and pane's `origin`; the codes `base`, `checker`, `edit`, `network` and `version`; `CustomIndicator.source` and `IndicatorCheck.source` in Rust.
- A plugin product's rows gain the kernel column `stated` (`taji_plugin::KERNELS` is four). A `history` row of a plugin holding `net.hosts` or `[sign_in]` is knowable at the time it states, capped at its receipt (it was the receipt), and reads `stated: true`; a study using one leads "On the source's own times, which Taji cannot check.", its badge reads "tested on the source's times:", and the count since Keep skips it.
- The manifest gains `[process.bun]` (`run[0]` a `.ts` script on Taji's Bun) and `[process.python] packages` (PEP 508 requirements by name, resolved only by a write: refused in any other manifest, which keeps its `lock`); a refusal on the plugin protocol gains `at {file, line, column}`. `taji plugin check` runs a Python or Bun plugin's steps instead of skipping them.
- The key sheet names, in Taji's own line above the plugin's text, the hosts its key is sent to (`Form.hosts`), for every plugin.
- A route row's all-in adds the SEC Section 31 fee ($20.60 per million of proceeds from 2026-04-04, by the trade's ET session date) to an equity or option sale with a stated price where the venue declares it passes the fee through (`VenueFacts.levies`, `Levy::Sec31`; Alpaca and Robinhood do); its `basis` names the fee, reads "SEC fee not measured" where the venue declares none or no price is stated, keeps it with an unknown commission ("commission not measured; SEC fee $x"), and a short's says borrow is not measured. A `VenueFacts` literal ending `..VenueFacts::NONE` declares no levy. No wire field changes.
- A chart frame's path always names its pane, `desk/<id>/chart/<pane>/<node>`, on a one-pane desk too (its `changed` frames and the `node` of a verb's answer); a client matching the short `desk/<id>/chart/<node>` stops matching, and the compatibility check does not call it breaking.
- A read pinned to a source of a plugin refused at boot is refused as any unseated source is, 501 `not_served` `<id> is not running: <the plugin's refusal>` (such as `no sandbox: …`), in place of 422 `not_linked` `not linked; run taji-link`.
- The line under an agent's proposal says sending waits for you or an approval.
- `ui/takeaway` is the newest takeaway any Desk holds (by `at_utc`, a tie the greater Desk id): dismissing or deleting the Desk of the newest makes another Desk's it, where it read unset before. No wire field changes.
- Wire 0.7.0, breaking for studies stored before this release: a stored study is stamped with the format of what it keeps beside its card, and one stamped older or not at all answers 409 `stored_older` ("stored by an older Taji: run it again") to `instruments/compare`, on a split side too, and to the read of one such study, where each fell back before (compare judged exits on closes, a split side answered 404 `not_listed`, `near` stayed as it ran); so does one whose kept lines do not read or restore. In the studies list such a study carries the refusal as `refused` (`null` on every other study, never absent), its card's `near` `null`. Run it again to read it whole.
- Wire 0.7.0, breaking: a study's legacy `split` is removed (`Spec.split`, `Row.split`, `Split`); `splits` with a `trigger` or `column` feature parts the events as it did, except that it is refused beside `window` (a window's move starts before the entry the split is judged at), an event whose column is null stays in the whole on neither side (where `split` dropped it), and the sides are `splits[].rows` (where they were `rows` with `split` set); a card's `rows` are the whole.
- Wire 0.7.0, breaking: a study row's 1% `histogram` is removed (`Row.histogram`, `Histogram`). A path study without `bins` carries `distribution`, its returns at the row's horizon in 1% bins, on several symbols or a benchmark too; `Distribution.unit` (`price` or `percent`, required) says which, and `Edge.ret` (required) is the periods' mean return the trade's way, the EV a percent distribution shows. The `gap-day` playbook's card names `distribution`.
- Wire 0.7.0, breaking: `StudyRun.spec` is `null` on a stored study whose spec no longer reads (such as one holding `split`), which is listed with `refused` `stored_older` ("stored by an older Taji, its spec no longer reads: post it again"), as is one whose card no longer reads ("run it again"), where either was left out of the list before.

### Removed

- The compiled-in door's `Native::{on_desk, busy, search, event, events_sink}`, `DeskEvent`, `Busy`, `Search`, `EventSink` and `PluginEvent`: a compiled-in plugin uses `Plugin::on_desk` and `Emit`. The plugin sections of the core `SKILL.md`.
- `TAJI_TAILSCALE_SIDECAR`.
- AssemblyScript: its SDK and compiler (`packages/asc`), `bin/taji-asc.js` and `substrate/taji-indicators-wasm`.
- The WhatsApp channel, its helper and `Markup::WhatsApp` (plugin API).

### Fixed

- A pane's capture (`GET /read/ui/capture?pane=`) waits for the pane's entrance fade to end: on a fast display one taken just after a pane opened was of dimmed pixels.
- A stored table's badge, its pane's head and `GET /read/desk/<id>/badge?table=`, reads tested when a study tests what one of its columns' `origin` badge is of (a fold's product column, a plot's Desk custom), where only a rank study on the table counted, so a table with no rank step read `untested` forever.
- A plugin's throw that no frame of its own files placed (`throw "no quotes"`), 500 `python` or `typescript` with no `at`, faults its health as a throw, where it faulted nothing.
- Uninstalling a plugin removes its home even where the plugin made a folder read-only; where removal still fails it answers 500 `io` and keeps the plugin off.
- `set_provider` naming a refused plugin's source answers 501 `not_served` with the plugin's refusal as `reason`, as a `get/bars` pinned to it does, where it answered 422 `not_linked`.
- `GET /read/plugins/index` offers an installed artifact with `refused` `installed`, as `plugins/install` answers it, and no `Updates <name> from <v> to <v>.` line, where it offered it as an update of itself.
- A dock layer's box texts draw, sized to the dock's width: `taji.profile`'s labels never printed.

### Security

- A plugin's buying window opens only for a call you made by hand in a sheet, your agent made or the local token made. A `buy` or quote inside a call Taji's page made, a plugin's own pane among its callers, is 403 `page`, so no plugin starts its own purchase. GEX's `backfill` no longer admits the page token: 403 `scope`.
- A plugin speaks only in its own name (constraints P9): its field keys sit under its claims and never replace a core key, its `changed` names only its own bound nodes, its rows, notices, busy items and search texts carry its id, and its skill files sit under its own folder and leave with it. No desk verb or bound node reaches a plugin for a Desk Taji does not hold, and the kernel makes and removes record folders through a handle that follows no link out. A plugin buys or quotes only inside one of its verb calls still open, at most 30 minutes, under a budget only you set, by hand.
- A link under a Desk's `documents/`, or `documents` itself as one, is no document: no read of it, your agent's or a plugin's, follows a link out of the Desk's folder.
- A plugin your agent writes is seated by its write, even when it reaches a host; every host it reaches is named in Taji's chrome, and stopping it is yours (`plugins/disable`, which your agent cannot call). It serves no core product, posts nowhere, opens no websocket holding a marker and reaches only the hosts it names. Installing a plugin stays your act.
- A written indicator naming `include_str`, `include_bytes`, `include`, `env`, `option_env`, `path` or `debugger_visualizer` anywhere is refused before it compiles, since each reads a file or variable at compile time. So is a character outside ASCII anywhere but a comment or a literal, and a `---` frontmatter block opening the source, since either can hide such a name. `rustc` itself runs unsandboxed, with a cleared environment and limits of 60 s and 1 GiB: a compile-time read by any other name is not stopped.

### Known limits

- Plugins and data: no source sells a past chain day, so GEX's backfill stops 502 `not_landed` at its first buy, paid at its quote, with no day bought. A budget of $0 still admits a $0 buy. The budgets hold a buy's gated quote; a later quote or a vendor's bill can pass them. A process `get` of a span Taji lacks on a metered source still asks the vendor's price on your key outside any call, and its reads of `quotes`, `trades` and `news` reach the vendor outside any call. A plugin's spend is kept by its id, a previous publisher's included. Scan frames and `held` rows name no dataset version. A plugin's root fields, event rows, notices, search `found` and products carry no label, and an order your agent stages after reading only those names no plugin. The Python and TypeScript SDKs serve none of the desk, history or purchase surface, and the Rust SDK has no `document` ask.
- An indicator your agent writes, or a plugin brings, compiles on the Linux package alone: the macOS and Windows packages ship no Rust compiler yet. There a write answers `no Rust compiler at …`, and a plugin's indicator is held with that sentence where it is bound; the plugin itself runs.

## 0.2.0 - 2026-12-10

### Added

- `Taji-linux-x64.deb` for Ubuntu 26.04 x64: installs to `/opt/Taji`, puts `taji` on `PATH`, adds an app-menu entry and loads the window's AppArmor profile; each release builds, attests and smoke-tests it on a stock Ubuntu 26.04 runner.

### Changed

- An indicator your agent writes, or a plugin's, is AssemblyScript importing from `"taji"`, compiled at write and run in the kernel as WebAssembly under wasmtime with fuel and a 4 MiB memory; a compile error answers with the compiler's line. A stored TypeScript indicator faults where bound, saying to rewrite it in AssemblyScript.
- Plugin API 0.2.0: `[[kernel.indicators]]` drops `test`; `source` is AssemblyScript compiled to wasm. A manifest's `taji` range is `>=0.2, <0.3`.
- Wire 0.6.0: `AgentRegistration.bridge` is this kernel's own path, which an agent's entry runs as `taji mcp`; refusal and route texts name `taji link`.
- `bin/` holds one `bun` and the programs it runs (`taji-mcp.js`, `taji-link.js`, `taji-register.js`, `taji-whatsapp.js`, `taji-asc.js`) in place of five compiled executables.
- The helpers are typed `taji link` and `taji register`.
- An agent registered by 0.1.2 runs the removed `bin/taji-mcp` until the new app's kernel boots once and repairs its entry.

### Removed

- The TypeScript indicator lane and V8; `@taji/indicators`, `taji.d.ts`, indicator test modules and `check`'s `tests` (`CheckReport.tests`, `TestResult`: breaking); `taji plugin check --bless` and `products.d.ts`.
- `TAJI_BRIDGE`, `TAJI_REGISTER` and `TAJI_WHATSAPP_SIDECAR`.

### Security

- No indicator script runs outside the wasm sandbox; 0.1.2's V8 known limit is gone.
- Electron 45.7.0, its line's latest Chromium security fixes.

### Known limits

- On stock Ubuntu, a kernel started from a terminal rather than the app menu refuses Yahoo, EDGAR and any plugin that declares hosts: AppArmor denies it the network namespace a sandboxed plugin needs.

## 0.1.2 - 2026-12-09

_Initial release: a signed macOS installer, a signed Windows installer, and Linux builds from source. Wire 0.5.0, plugin contract 0.1.0._

### Added

- The kernel: one local process that owns desks, charts, market data, accounts and orders, behind a loopback wire described by `schema/wire.json`. A read at an instant `at` answers only the rows knowable then, so a backtest sees no bar's future.
- The window: book, calendar, chart, ladder, options, reference, screener and watchlist panes on a desk's canvas, taken from the gallery, dragged, resized, swapped or stacked as tabs, with every layout kept. The option chain streams the strikes on screen from Interactive Brokers, Robinhood Web or TradeStation.
- Desks from recipes: a catalog of desks to start from, each naming the data it needs and which of your links serve it, built for real or as a dry run; your own playbooks saved beside them; and the kernel's studies, which answer a question (a gap day, the move an earnings hold implies) with the evidence each answer rests on.
- Views: stock tables and cards as panes, an answer from your agent floated over the desk and kept, tables and rank studies, and path bands on the chart; product and table columns as alert operands and watchlist columns, with what a study tested and the desk a rule was written on shown through to the approval card.
- Charts: seconds timeframes, 110 built-in indicators, and your own or your agent's in TypeScript, each computed by the kernel; alerts on a price, a move, a drawing, an indicator's plot or a time, sent to your channels; and plugin layers drawn as a heatmap, bubbles, levels, a footprint or a docked profile, each naming its delay.
- Trading: order tickets with the live book, a limit price that tracks the live bid, mid or ask on the instrument's tick until Send, and each instrument's figures and greeks, approvals for orders on a live account, position groups read, regrouped and closed as one, and `taji_sim`, a simulated broker.
- Market data: every print's side and what decided it; option flow, each print with the quote standing at it and its premium; option statistics (implied and historical volatility, call and put volume and open interest) with IV, IV rank, IV percentile and put/call indicators; and `docs/reference/coverage/`, the fields each provider fills, held to its decoders by a test.
- Providers: Alpaca, Cboe, Databento, FRED, Interactive Brokers, Massive, Robinhood Agentic, Robinhood Web (unofficial: uses Robinhood's web API; not officially supported by Robinhood), Schwab, SEC EDGAR, SSGA, TradeStation, Tradovate and Yahoo Finance.
- Plugins: compiled-in and process plugins on `schema/taji.json`; Rust, TypeScript and Python SDKs; `taji plugin new`, `check` and `dev`; install from a local signed registry. Each plugin declares the data it needs, and Taji names what your links lack and which provider would serve it.
- Four feature plugins, bundled with the app and loaded at every boot: GEX (dealer gamma exposure from an option chain), Order flow (a liquidity heatmap, trade bubbles, the book, cumulative delta and a footprint), Dark pool (off-exchange prints, levels and share) and Sector heatmap (an index's members by weight and sector, coloured by the day's change).
- Your agent: an MCP server with nine tools, the skill, `taji-link` and `taji-register`, and the conversation in the window with Claude Code, Codex, Antigravity, Grok, Cursor or Muse.
- Channels (Discord, Slack, WhatsApp, iMessage, webhook), Remote Control, and voice on your own OpenAI or Gemini key, which hands market and desk work to the desk's agent.
- The vault: keys sealed on the device.
- The documentation's source under `docs/`, with `docs-site/` to build it as a site.

### Known limits

- Orders are verified on Alpaca paper alone (stocks, brackets, partial fills, an option, a spread, a reversal): no other venue's orders are, Schwab's have never run against the venue, and no `offered` coverage cell is.
- Robinhood Agentic orders are disabled until its live walk passes; linking it serves market data and account reads only.
- On Alpaca a two-leg option spread sent GTC is refused after the ticket sends it: Alpaca takes only DAY for multi-leg orders, and the ticket does not check.
- On Alpaca, Today's P&L can differ from Alpaca's own intraday figure.
- A stop Taji holds, rather than the venue, does not trigger while the Mac sleeps; a stop set outside the regular session is not told that it triggers only in the regular session.
- The order card does not draw a trailing stop's offset, outside-RTH, OCA or GTD.
- Option flow is read from Massive alone, on an Options Developer plan; below Advanced it carries no quotes, so each print is sided by the tick rule. Databento's is metered, and `fetch` does not buy it.
- Option statistics: Interactive Brokers states an equity's current IV and HV and its call and put open interest and volume; Alpaca an equity's daily call and put volume, 45 days a read, though not on a Basic key: one read needs more than its 200 calls a minute; Massive an equity's daily call and put open interest, on its Options Advanced plan; Cboe the S&P 500's daily IV, from the VIX close; Robinhood Web an equity's or an index's IV, HV, IV percentile, 52-week IV range, call and put volume and put/call ratio, and a year of daily IV.
- The footprint draws on intraday charts only, from when Taji first records it: earlier bars are not backfilled.
- SSGA serves an index's members as of its latest file only: a read of them takes no `at`.
- With no data key linked, the Sector heatmap reads each member's daily bars from Yahoo one at a time, so a session's first read of an index takes up to two minutes; later reads take about a second.
- Readiness checks which providers you have linked, not what your plan with each includes.
- A process plugin's data source cannot yet state the quote standing at a print.
- No hosted plugin registry, and a released kernel holds no registry key: it installs from no registry.
- What the plugin boundary does not hold yet: the "What does Taji not protect yet?" section of `docs/architecture/security.md`.
- In the Agent panel only Claude Code and Antigravity have passed every step; Codex, Cursor, Grok and Muse register but were not walked to the end, and Cursor also sees your own MCP servers beside Taji's.
- Connecting an agent is two hand-typed commands.
- A late voice result is spoken as raw JSON, and on OpenAI the voice answers speech meant for someone else in the room.
- Once a newer release is out, the toolbar's update notice covers the first pane's Settings button.
- On a phone a tap on the chart is taken as a pan, and the window has no layout switching.
- On Ubuntu 24.04 CI runs the workspace tests, but no installed build has been walked there, and the Windows installer has not been run on a Windows machine.
- A source build needs six toolchains and about 10 GB, with no preflight check.

[0.5.5]: https://github.com/TajiAI/Taji/releases/tag/v0.5.5
[0.5.4]: https://github.com/TajiAI/Taji/releases/tag/v0.5.4
[0.5.3]: https://github.com/TajiAI/Taji/releases/tag/v0.5.3
[0.5.1]: https://github.com/TajiAI/Taji/releases/tag/v0.5.1
