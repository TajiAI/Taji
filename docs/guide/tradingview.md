# Taji vs TradingView and Pine Script

Your data, your AI, your accounts, your platform, without limits. Taji is free and open source, runs on your machine, and connects to the brokerages, data providers and AI subscription you already have, which you pay for separately, at their own prices.

| | Taji | TradingView | See it |
|---|---|---|---|
| Your layout | Any panes in any arrangement, saved per desk as layouts, and a pane or chart layer of your own as a plugin | A script adds plots, drawings and tables to a chart[^limits] | [Tutorial](fit-your-workflow.md) |
| Your data sources | Any brokerage or vendor Taji has a plugin for, and a source plugin for any other feed or file | Its own data providers, and `request.seed()` from a GitHub repository its author maintains[^otf] | [Recipe](../cookbook/python-csv-source.md) |
| Your tools | Indicators, plugins whose verbs your agent calls as tools, and channels that reach you where you are | Pine scripts and libraries[^libraries] | [Guide](../plugins/first-plugin.md) |
| Price | Free and open source, Apache-2.0 | $12.95 to $199.95 a month, billed annually, after a limited free Basic plan[^pricing] | [Install](app.md) |
| Where it runs | Your machine | TradingView's servers, where your scripts and alerts run[^pine][^pine-alerts] | [Security](../architecture/security.md) |
| Market data | Real-time and deeper history from your brokerage or a data provider such as Databento, Massive or Unusual Whales, at their prices, or live crypto from Coinbase, Kraken and Bitstamp with no key: use what you already have access to, or buy it directly from your brokerage or vendor | Charges extra for real-time data, per exchange, on top of the plan: Ultimate with real-time US stocks, S&P and Dow Jones indices and CME futures is $228.90 a month[^data] | [Coverage](../reference/coverage/README.md) |
| History | No plan cap on bars: every bar you fetch is stored on your machine and read again without asking the vendor twice | 5K to 40K historical bars by plan; minute history for 180 days on Essential and 365 on Plus[^pricing] | [Data](../architecture/data.md#what-happens-when-you-read-the-same-bars-twice) |
| Testing an idea | A rule written as an indicator runs over every bar the chart holds, each trade counted on the bar its result is known, so the test never sees ahead; your agent writes it, runs it and reads the tally back | A strategy simulates orders and writes a strategy report[^strategies], over the plan's 5K to 40K bars[^pricing] | [Recipe](../cookbook/backtest-200-day-reclaim.md) |
| AI | Your agent, on Claude, GPT, Gemini or Grok through the subscription you already have, reaches every piece of data and every capability Taji has: it runs deep backtests over every bar you have stored, writes and tests indicators and plugins, and assists you in real time from your charts, panes and live quotes, at no extra cost from Taji | AI Copilot is a paid add-on below Ultimate[^pricing]; it defaults to DeepSeek V4.1 Flash, and Claude Sonnet 5.5 uses 7.5 times the allowance per request, with a refill at the add-on's price[^copilot]. 10 to 500 MCP requests, 100 to 500 AI Screener scans and 50 to 500 AI alert generations by plan[^pricing] | [Recipe](../cookbook/agent-writes-an-indicator.md) |
| Brokerages | Alpaca, Interactive Brokers, TradeStation and Tradovate, paper and live, and Schwab and Robinhood, live alone, in one book; market data comes from the best source you have, and Intelligent routing sends each order to the account its router picks. What each brokerage takes is listed in [Coverage](../reference/coverage/README.md) | The brokers it integrates[^brokers] | [Guide](trading.md) |
| Custom indicators | Rust, the open language Taji's own kernel and built-ins are written in, which your agent already writes | Pine Script, TradingView's own language, run only on TradingView[^pine] | [Compare](../indicators/pine.md) |
| What a script reads | Bars, events, the tape, quotes and auction imbalance; through a plugin, the order book, option chains with greeks and any vendor or file | Bars, events, financials, economic series and a volume footprint; bid, ask and the aggressor on 1-tick charts[^otf][^release] | [Recipe](../cookbook/orderflow-heatmap.md) |
| Beyond indicators | Plugins add verbs your agent calls as tools and nodes it reads; data sources, and products of their own computed from Taji's data or a vendor's; panes in Taji's window; chart layers drawn from their products; indicators of their own | Plots, drawings and tables on a chart;[^limits] a strategy's simulated orders and its strategy report[^strategies] | [Guide](../plugins/first-plugin.md) |

What indicators and plugins read, from the trade tape to the order book and option chains, and every difference in depth, from execution and history to repainting and limits: [Taji indicators and plugins vs Pine Script](../indicators/pine.md).

## The short answer

Taji has charts in candles, Heikin Ashi, Renko and more, drawing tools, 110 built-in indicators, alerts, an option chain, a screener, and paper and live trading through your own brokerages ([What is Taji](what-is-taji.md)). A first run needs no account and no key.

Taji has no fixed layout, no fixed data source and no fixed toolset, so you fit it to how you trade, and your agent reaches all of it: it runs deep backtests over every bar you have stored, writes and tests your indicators and plugins, and assists you in real time from your charts, panes and live quotes ([Connect your agent](agent.md)). It is free and runs on your machine, real-time data comes from the brokerage or vendor you already pay, every bar you fetch is kept with no plan cap, and six brokerages take orders into one book. Your indicators are Rust, read the tape, quotes, the order book and option chains, and grow into plugins with a backend, panes and chart layers of their own.

## What you can do in Taji and not in TradingView

- **Let your agent trade, and approve each order.** Ask Claude Code, Codex or Cursor to buy 10 SPY at a limit on your live account; the order waits in Taji's window until you approve it ([Have your agent place an order](../cookbook/agent-sim-order.md)). TradingView's terms say not to let an AI client place, change or cancel broker orders[^mcp].
- **Have your agent build an indicator all day.** Your agent writes a Rust indicator, and your own machine checks, tests and draws it, with no daily count ([Have your agent write an indicator](../cookbook/agent-writes-an-indicator.md)). On TradingView every Pine check, run and backtest is a call against a cap of 10 to 500 a day[^mcp][^mcp-blog].
- **Backtest over all your history, as often as you like.** Bars you fetch stay cached on your machine, and point-in-time reads refuse a look ahead, so your agent can run a test over all the history your sources hold again and again without a daily cap or a bar limit ([Backtest a 200-day reclaim](../cookbook/backtest-200-day-reclaim.md) runs a test over every daily bar the chart holds and shows its tally; [Data](../architecture/data.md#what-can-a-read-see-at-an-instant), a read as of a past date and what it leaves out). TradingView caps history at 5K to 40K bars by plan[^pricing].
- **Chart your own data.** Point Taji at your Databento or Massive account, or at a CSV file, and chart it beside everything else ([Chart your own CSV](../cookbook/python-csv-source.md)). On TradingView, data you bring is `request.seed()`, from a GitHub repository its author maintains[^otf], and real-time data is priced per exchange[^data].
- **Keep it all on your machine.** Your desks, indicators, alerts and bars stay on your computer and your keys are sealed there, with no account and no telemetry ([Data](../architecture/data.md#what-happens-when-you-read-the-same-bars-twice) shows a second read answered from the store on your machine, no vendor asked; [Security](../architecture/security.md)). TradingView runs your scripts and alerts on its servers[^pine][^pine-alerts].
- **Port your Pine scripts with one prompt.** Your agent reads a Pine indicator, maps each line, writes the Rust, adds it to your chart and reads the last values back for you to set beside TradingView's ([Bring your Pine scripts](../indicators/pine.md#bring-your-pine-scripts) shows one port side by side; [Porting a Pine script](../../agent/skills/taji/references/pine.md) is the map your agent follows).
- **Test an indicator before it reaches a chart.** Taji compiles your indicator and holds it to four invariants on every write, and refuses one that fails; Pine is checked by its compiler[^mcp-blog] ([Your first indicator](../indicators/first-indicator.md)).

## Coming from TradingView

1. **Your first chart.** Taji opens on a daily chart of SPY from Yahoo Finance, with no account and no key ([Quickstart](first-session.md)).

   ![A daily candlestick chart of a made-up SPY series with volume, labelled CSV source](examples/first-chart/shot.png)

   *Captured 2026-12-04 on a headless kernel reading a made-up daily series for SPY: your chart shows the market on your date.*

2. **Your layout.** You tile charts and panes into a desk and save it as a layout ([Desks and panes](desks.md)), then fit it with your own data, a plugin's pane and your indicator ([Fit Taji to your workflow](fit-your-workflow.md)).
3. **Your indicators.** You add any of the 110 built-in indicators to a chart, and your agent ports a Pine script you bring ([Taji indicators and plugins vs Pine Script](../indicators/pine.md)).
4. **Your broker.** You link your brokerage and place orders from the ticket, the chart or the ladder ([Place and cancel orders](trading.md)), and [Coverage](../reference/coverage/README.md) lists what each brokerage takes.
5. **Your agent.** You connect Claude Code, Codex, Cursor or the agent you already run, and it reads and works on your chart while you watch ([Connect your agent](agent.md)).

## Questions

### Can Taji replace TradingView?

Yes, and more. Taji has charts, drawing tools, indicators, alerts and layouts over stocks and ETFs, indices, futures, options, futures options, crypto and forex, and trading through your own brokerages, as [Coverage](../reference/coverage/README.md) lists class by class ([What is Taji](what-is-taji.md)). It adds a desk you lay out as you like, plugins that bring any data source or tool, open source code that runs on your machine, and an agent of your own that reaches every piece of data and every capability Taji has.

### Can I run my Pine scripts?

Not as they are: your agent ports a Pine indicator to Rust, adds it to your chart and reads its last values back for you to compare ([Bring your Pine scripts](../indicators/pine.md#bring-your-pine-scripts) shows one port side by side; [Porting a Pine script](../../agent/skills/taji/references/pine.md) is the map your agent follows). It does not port strategies, a script that imports a library, user-defined types, enums or methods, `varip`, `request.financial`, `request.economic` or `request.seed`, most `syminfo.*` fields, or a script that requests Heikin Ashi or other non-standard bars.

### What does Taji cost?

Nothing: Taji is free and open source under Apache-2.0 ([LICENSING.md](../../LICENSING.md)). You pay your brokerages, data providers and AI subscription directly, at their own prices, and Taji adds no fee. TradingView's paid plans are $12.95 to $199.95 a month, billed annually[^pricing].

### Do I need an AI subscription?

No. Taji's window works without an agent: you chart, draw and trade by hand ([Quickstart](first-session.md)). When you want one, you connect the agent you already pay for ([Connect your agent](agent.md)).

### Is real-time data included?

A keyless Taji charts Yahoo Finance's delayed data. Real-time data comes from the brokerage or data provider you link, at their prices ([Coverage](../reference/coverage/README.md)). TradingView prices real-time data per exchange, on top of its plans[^data].

### Where do my alerts and scripts run?

On your machine: the kernel judges each alert and runs each script there, so an alert fires while Taji runs ([How an indicator executes](../indicators/execution.md#where-does-your-script-run)).

### Which brokerages take orders?

Alpaca, Interactive Brokers, TradeStation and Tradovate, paper and live, and Schwab and Robinhood, live alone, as [Coverage](../reference/coverage/README.md) marks `sent`. No Schwab order, and no Robinhood stock or crypto order, has been run on a live account yet. `taji_sim`, Taji's simulated account, takes orders with no key.

TradingView is a trademark of its owner, named here only to identify it; Taji is independent of TradingView and not affiliated with or endorsed by it.

## See also

- [Install Taji](app.md)
- [Connect your agent](agent.md)
- [Taji indicators and plugins vs Pine Script](../indicators/pine.md), what each reads and every difference in depth
- [Porting a Pine script](../../agent/skills/taji/references/pine.md)

[^pricing]: TradingView, "Pricing", [tradingview.com/pricing](https://www.tradingview.com/pricing/), fetched 2026-12-03. Prices are labelled "Special price" and shown per month, billed annually.
[^data]: TradingView, "Data coverage", [tradingview.com/data-coverage](https://www.tradingview.com/data-coverage/), fetched 2026-12-03: real-time fees per month, US Stock Markets bundle $9.95, S&P Indices $7.00, Dow Jones Indices $5.00, CME Group (E-mini included) $7.00. With Ultimate at $199.95 that is $228.90 a month.
[^brokers]: TradingView, "Brokers", [tradingview.com/brokers](https://www.tradingview.com/brokers/), fetched 2026-12-03.
[^pine]: TradingView, "Welcome to Pine Script", [tradingview.com/pine-script-docs/welcome](https://www.tradingview.com/pine-script-docs/welcome/), fetched 2026-12-03: "run them on our servers".
[^pine-alerts]: TradingView, "Alerts" (Pine Script docs), [tradingview.com/pine-script-docs/concepts/alerts](https://www.tradingview.com/pine-script-docs/concepts/alerts/), fetched 2026-12-03.
[^libraries]: TradingView, "Libraries" (Pine Script docs), [tradingview.com/pine-script-docs/concepts/libraries](https://www.tradingview.com/pine-script-docs/concepts/libraries/), fetched 2026-12-03.
[^strategies]: TradingView, "Strategies" (Pine Script docs), [tradingview.com/pine-script-docs/concepts/strategies](https://www.tradingview.com/pine-script-docs/concepts/strategies/), fetched 2026-12-03.
[^limits]: TradingView, "Limitations" (Pine Script docs), [tradingview.com/pine-script-docs/writing/limitations](https://www.tradingview.com/pine-script-docs/writing/limitations/), fetched 2026-12-03.
[^copilot]: TradingView, "New in AI Copilot: use Claude, ChatGPT, or DeepSeek", [tradingview.com/blog/en/ai-copilot-claude-chatgpt-deepseek-62292](https://www.tradingview.com/blog/en/ai-copilot-claude-chatgpt-deepseek-62292/), fetched 2026-12-03.
[^mcp]: TradingView, "MCP docs", [tradingview.com/mcp/docs](https://www.tradingview.com/mcp/docs), fetched 2026-12-03.
[^mcp-blog]: TradingView, "TradingView MCP: Pine Script and daily limits", [tradingview.com/blog/en/tradingview-mcp-pine-script-and-daily-limits-62532](https://www.tradingview.com/blog/en/tradingview-mcp-pine-script-and-daily-limits-62532/), fetched 2026-12-03.
[^otf]: TradingView, "Other timeframes and data" (Pine Script docs), [tradingview.com/pine-script-docs/concepts/other-timeframes-and-data](https://www.tradingview.com/pine-script-docs/concepts/other-timeframes-and-data/), fetched 2026-12-03: "it relies on its data providers for the information displayed on charts and accessed by scripts"; `request.seed()` "retrieves data from a user-maintained GitHub repository".
[^release]: TradingView, "Release notes" (Pine Script docs), [tradingview.com/pine-script-docs/release-notes](https://www.tradingview.com/pine-script-docs/release-notes/), fetched 2026-12-03.
