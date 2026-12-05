# Changelog

Every release of Taji, newest first, in the [Common Changelog](https://common-changelog.org) format with a Security group, and a Known limits group where a release ships with any. Each release is a signed tag, and its GitHub release carries the same text. While the version is 0.x any release may break a client: each entry names the wire and plugin-contract versions it ships, and `docs/reference/compatibility.md` says what a change in those breaks.

## [0.1.0] - 2026-12-04

_Initial release: a signed macOS installer, a Windows preview installer, and Linux builds from source. Wire 0.1.0, plugin contract 0.1.0._

### Added

- The kernel: one local process that owns desks, charts, market data, accounts and orders, behind a loopback wire described by `schema/wire.json`. A read at an instant `at` answers only the rows knowable then, so a backtest sees no bar's future.
- The window: book, calendar, chart, ladder, options, reference, screener and watchlist panes on a desk's canvas, taken from the gallery, dragged, resized, swapped or stacked as tabs, with every layout kept. The option chain streams the strikes on screen from Interactive Brokers, Robinhood Web or TradeStation.
- Charts: 106 built-in indicators, and your own or your agent's in TypeScript, each computed by the kernel; alerts on a price, a move, a drawing, an indicator's plot or a time, sent to your channels; and plugin layers drawn as a heatmap, bubbles, levels, a footprint or a docked profile, each naming its delay.
- Trading: order tickets with the live book and each instrument's figures and greeks, approvals for orders on a live account, position groups read, regrouped and closed as one, and `taji_sim`, a simulated broker.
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

[0.1.0]: https://github.com/TajiAI/Taji/releases/tag/v0.1.0
