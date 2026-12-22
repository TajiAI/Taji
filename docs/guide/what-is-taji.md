# What is Taji

Taji is a free, open source trading terminal that runs on your machine, built for you and your AI agent. Your agent reads every figure and takes every action you can, and a live order waits for your approval. The [quickstart](first-session.md) puts a chart on your screen with no account and no key.

## What can Taji do?

No fixed layout, no fixed data source, no fixed toolset, and one API under all of it.

- **Your layout.** Build each desk from any panes and save it as a layout.
- **Your data.** Link the brokerages and vendors you use, or bring your own file or feed.
- **Your tools.** Add indicators, plugins and chat channels, or have your agent write them.
- **One API.** The window, your agent and your scripts call the same local routes.
- **Your yes.** A live order from your agent waits until you approve it.

[Fit Taji to your workflow](fit-your-workflow.md) builds one such setup step by step. Coming from TradingView? See [Taji vs TradingView](tradingview.md).

### Customizable

Your desk is yours to build: every pane, layout, chart and key.

Charts in many styles, drawings your agent reads, watchlists, notes and your own hotkeys ([Desks and panes](desks.md)).

### Extensible

Everything beyond Taji's core is a plugin, the chart included, and yours runs like Taji's own.

A plugin adds tools your agent calls, data sources, panes and chart layers, in Python, Rust or any language ([Plugins](../plugins/README.md)).

### Open

Taji is Apache-2.0, free, and runs with no account, no subscription and no telemetry.

You pay your brokerages, data vendors and AI subscription directly; Taji adds no fee ([0002](../decisions/0002-taji-embeds-no-model.md)).

### AI-native

Your agent reaches every piece of data and every action through nine MCP tools.

Claude Code, Codex, Cursor and others work on your own sign-in: they read your chart, draw on it, write indicators and stage orders ([Connect your agent](agent.md)).

### Fast

One Rust kernel computes each figure once and serves it to every client.

Your 110 built-in indicators are compiled in, a live tick advances only the forming bar, and reads come from the store on your machine first.

### Private and secure

Beyond [what Taji contacts before you link a key](../architecture/security.md#what-does-taji-contact-before-you-link-a-key), data leaves your machine only toward what you link, and your agent never holds a key.

Keys are sealed in a vault on your device, plugins run sandboxed, and live orders wait for you ([Security](../architecture/security.md)).

### Your data and accounts

Every source and account you link reads as one, and what you fetch is yours to keep.

Day one needs no key: Yahoo Finance, Cboe, SEC EDGAR, SSGA and three crypto exchanges are on ([Coverage](../reference/coverage/README.md)).

### Indicators

Taji has 110 indicators built in, and your agent writes the next one in Rust.

The kernel checks each write, and a script cannot look ahead ([Your first indicator](../indicators/first-indicator.md)).

### Strategy

Taji watches the market and carries out what you set while you do something else; it never originates a trade.

Alerts on any price or plot, exits Taji holds itself, and messages wherever you are ([Set an alert](alerts.md)).

## How do the pieces fit?

```mermaid
flowchart LR
  you["You"] --> win["Window"]
  agent["Your agent"] -->|"MCP"| mcp["MCP bridge"]
  win -->|"API"| kern["Kernel"]
  mcp -->|"API"| kern
  scripts["Your scripts"] -->|"API"| kern
  kern --> hub["Hub"]
  hub <--> store[("Store")]
  sources["Data sources"] --> hub
  kern <-->|"orders"| brokers["Brokerages"]
```

You, your agent and your scripts reach one kernel over the same local API. Market data reaches it through the hub, which keeps what it reads on your machine; brokerages take your orders ([Architecture](../architecture/overview.md)).

## Who is Taji for?

Someone who trades their own money with their own agent and has limited attention for markets: someone with a day job, or an intraday trader at the screen.

## What will Taji not do without you?

- **Place your agent's live order.** It waits for your approval in the window, and only your hand turns that off ([0008](../decisions/0008-live-orders-wait-for-approval.md)).
- **Mix paper and live.** A live account refuses an order not marked live, and a paper one refuses one that is ([Orders](../architecture/orders.md)).
- **Show your agent a key.** Keys go only to their vendor ([0005](../decisions/0005-no-key-reaches-a-client.md)).

Taji is not a robo-advisor, a trading bot, a signal service or a financial advisor, and it embeds no AI model.

## What needs a key, and where does it run?

Nothing, to start: the simulated broker `taji_sim` and keyless data are on. Keyless stock data is delayed and marked so. A brokerage account, a paid data vendor or voice needs your key.

Taji runs on macOS (Apple Silicon), Windows x64, and Debian 13 or Ubuntu 26.04 on x64 ([Install Taji](app.md)).

## See also

- [Manifesto](../manifesto.md): why we built Taji and where we are taking it.
- [Architecture](../architecture/overview.md): each process and interface.
- [Decisions](../decisions/README.md): why each rule stands.
- [Glossary](../reference/glossary.md): the terms Taji uses.
