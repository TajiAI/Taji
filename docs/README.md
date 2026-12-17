# Taji documentation

Taji is the open source operating system for trading, built for you and your agent. It is [AI-pilled](reference/glossary.md#ai-pilled): your agent reads and does everything you can, over the same API. Start at [What is Taji](guide/what-is-taji.md) for what it can do today, or at the tab that fits you.

## Get started

Install Taji, take a first session to a chart, and connect your agent.

### Start here

- [What is Taji](guide/what-is-taji.md): what Taji can do today, theme by theme, who it is for, what it will not do without you, and what needs a key.
- [Install Taji](guide/app.md): download the installer or build from source, then verify, update, find your data, uninstall.
- [Quickstart: your first session](guide/first-session.md): a keyless first run to a chart, a `taji_sim` order and your agent reading it back.
- [Fit Taji to your workflow](guide/fit-your-workflow.md): a layout of your own, a chart on your own data file, a plugin's pane and your indicator, each over the wire.
- [Use plugins](guide/plugins.md): the plugins that ship with the app, where the window shows them and what each lacks, turn one off, add and remove one, and its settings.
- [Connect your agent](guide/agent.md): register it over MCP, see its tool calls as wire requests, what it may do, approvals, your phone.
- [Taji vs TradingView and Pine Script](guide/tradingview.md): your data, your AI, your accounts, your platform, without limits; what each costs, its limits, and what you can do only in Taji.
- [Build from source](guide/install.md): build, run, upgrade, stop and reset.

### Use Taji

- [Desks and panes](guide/desks.md): make desks, arrange panes, sync charts and switch layouts in the window or over the wire.
- [Trade](guide/trading.md): accounts, paper and live, place, cancel, approvals.
- [Read market data](guide/market-data.md): one `curl` per product against a keyless Taji (bars, a quote, an option chain, earnings, a past date), each with its captured answer.
- [Set an alert](guide/alerts.md): an alert on a price and on an indicator's plot, in the window or over the wire, read back, and where a fire goes.

## Plugins

The deepest way to fit Taji to your workflow, and how everything beyond its core is built: add a backend, panes, chart layers or indicators of your own, and publish them from a registry you sign.

- [Build plugins](plugins/README.md): what a plugin is, which kind you need, how one runs beside the kernel, and every plugin Taji ships.

### Build

- [Your first plugin](plugins/first-plugin.md): a Python plugin of your own with a verb, a node and an indicator drawn on a chart.
- [Add a data source](plugins/source.md): a keyless Python plugin that serves its own product, read from the wire.
- [Write a pane](plugins/pane.md): a pane a plugin ships, drawn in the window.
- [Build a feature plugin](plugins/feature.md): a product, a layer and a script, from the scaffold to a clean `check`.
- [Draw a chart layer](plugins/layer.md): a profile layer with a shader, from a Python plugin, then the stock renderers and custom builders.
- [Write a channel](plugins/channel.md): a messaging app that reaches your agent from your phone.
- [Publish a plugin](plugins/publish.md): pack a plugin into a registry you sign, install it by its consent digest, then update and remove it.
- [Write a compiled-in provider](plugins/provider.md): build a data source or brokerage into the kernel, and read what it declares before a key is linked.
- [Sidecars and children](plugins/sidecars.md): helper programs a process plugin runs beside it in the sandbox, a plugin that runs from Taji's start, your consent to one shipped with Taji, and the ids the package reserves.
- [A plugin on each desk](plugins/desks.md): a verb and a node per desk, a key in its summary, records the kernel keeps per desk, event rows, notices, desk search words and busy items.
- [History and purchases in a plugin](plugins/data.md): `scan` and `held` over Taji's store, and `buy` inside an open verb call under a budget you set by hand.
- [Strategies](plugins/strategies.md): a source of orders a process plugin proposes and you arm in Taji, its form, its lanes and every ask on them, halts, a park, and what stays closed today.
- [Plugins your agent writes](plugins/written.md): a Python or TypeScript backend or source, or a TSX pane, your agent writes while Taji runs, with its own packages, checked, versioned and seated by the kernel.

### Contract

- [Manifest](plugins/manifest.md): `taji-plugin.toml`: its tables, keys and rules, held to `schema/taji.json`.
- [Protocol](plugins/protocol.md): `taji-plugin/1`: the JSON lines a process plugin and the kernel exchange.
- [Window](plugins/window.md): a plugin's window half: the sandboxed frame, its port and its `@taji/plugin` exports.

## Indicators

Write an indicator in Rust, run it in the kernel and read it on a chart.

- [Indicators](indicators/README.md): what an indicator is and its life from write to chart, followed on one real indicator.
- [Your first indicator](indicators/first-indicator.md): write, check, bind, read, test and fix one on a headless kernel.
- [The indicator SDK](indicators/sdk.md): one Rust file on `taji`, the SDK every indicator uses; why Rust, the file's shape, numbers and na, state, what is refused and why.
- [Execution](indicators/execution.md): where your script runs, what a tick and a close run, why state lives in the indicator struct, recompute, the write check, budgets, faults and versions.
- [Inputs](indicators/inputs.md): tunable inputs, per-bar sources and anchors, declared data reads, reserved settings.
- [Outputs](indicators/outputs.md): plots as columns, colour, fills, drawings and tables, the served shape and the look.

### Reference

- [Indicator reference](../agent/skills/taji/references/indicators.md): every field, kind, default, limit, refusal and fault.
- [Porting a Pine script](../agent/skills/taji/references/pine.md): how a Pine script maps onto an indicator.

### Compare

- [Taji indicators and plugins vs Pine Script](indicators/pine.md): an indicator at Pine's level and a plugin that goes deeper, in TypeScript, Rust and Python; what each reads, the order book and option chains included, every difference side by side, and how to bring your Pine scripts.

## Cookbook

Recipes: each one a short task, its full source, the picture it draws and its real output, then what to change.

- [Cookbook](cookbook/README.md): what a recipe is, the recipes by group, how to run one and how its output is captured.

### Indicators

- [Mark where two EMAs cross](cookbook/ema-cross.md): a fast and a slow EMA over the price, with a triangle at each cross.
- [Draw the prior day's high, low and close](cookbook/prior-day-levels.md): three levels over an intraday chart, from a session anchor and an indicator's state.
- [Colour the volume bars that spike](cookbook/volume-spike.md): volume as a column, coloured where it passes a multiple of its average.
- [Backtest a 200-day reclaim on every bar the chart holds](cookbook/backtest-200-day-reclaim.md): a rule tested as an indicator, its trades, wins and average return counted on the bar each becomes known.

### Your agent

- [Have your agent write an indicator](cookbook/agent-writes-an-indicator.md): one prompt, then the write, check, bind and read your agent makes over MCP, each with the kernel's answer.
- [Have your agent place a `taji_sim` order](cookbook/agent-sim-order.md): stage and place an order over MCP, the approval that parks it until you approve in the window, and the orders read that shows nothing placed yet.
- [Ask whether a signal is real](cookbook/is-this-real.md): your agent runs the `is-this-real` playbook, and the kernel's card says whether a signal's events were followed by an edge, with its counts, floor and verdict.

### The wire

- [Read bars over the wire with curl](cookbook/wire-read-bars.md): the port, the token and one `GET /get/bars` call to your own Taji, its Arrow answer decoded.
- [Stream live quotes over the wire](cookbook/wire-stream-quotes.md): the market socket, one quotes subscription for SPY, and the hello, status and rows frames it sends, decoded.

### Plugins

- [Chart your own CSV of daily bars](cookbook/python-csv-source.md): a Python data source plugin that serves a CSV file's bars, a chart pinned to it and its bars read over the wire.

### Advanced

- [Chart dealer gamma exposure on SPY](cookbook/gex-profile.md): the GEX plugin's levels, profile by strike and curve on a chart, and its flip, walls, magnet and max pain read over the wire.
- [Draw an order-flow heatmap with trade bubbles and cumulative delta](cookbook/orderflow-heatmap.md): the Order flow plugin's liquidity heatmap, prints, best bid and ask, book and cumulative delta, played from its recorded sample.
- [Draw a footprint of each bar's buying and selling at every price](cookbook/orderflow-footprint.md): the Order flow plugin's Footprint, each bar's sold and bought size at every price beside a thin candle, played from its recorded sample.
- [Draw the largest order and the resting time at every price](cookbook/orderflow-orders.md): the Order flow plugin's Largest order and Resting time heatmaps, each drawn alone behind the candles and read over the wire, played from its recorded sample.

## Build with AI

Give your agent the skill that teaches it to drive Taji.

- [Build with AI](ai/README.md): which door your agent needs, from the docs as Markdown to the skill, MCP, the wire and an indicator.
- [Give your agent the docs](ai/docs-for-agents.md): `llms.txt`, Markdown for every page, and the page menu.
- [Talk to your agent](ai/voice.md): a realtime voice in front of your agent: choose a voice, the call bar, what to say, and what happens when the connection drops.
- [Reach your agent from your phone](ai/phone.md): message your agent from Discord, Slack or iMessage, or open the whole window on your phone with Remote Control.
- [The Taji skill](../agent/skills/taji/SKILL.md): how an agent drives Taji: the desk, charts, indicators, alerts, orders.

## API

Taji's backend: one local HTTP and WebSocket API, the same one the window and your agent use, explorable route by route.

- [The Taji API](api/README.md): what you can call, your first call, and why it is built to be called by code.
- [API reference](../schema/wire.json): every route by area, with its words, body, answers and refusals, from the OpenAPI document the kernel serves.
- [Wire](reference/wire.md): listeners, token scopes, envelopes, refusals, feeds, the MCP tools.
- [Compatibility](reference/compatibility.md): what may change in the wire and plugin contracts, and how a client learns of it.

## Understand

Why Taji exists and how it is built.

- [Manifesto](manifesto.md): why we built Taji and where we are taking it.

### Architecture

- [Architecture](architecture/overview.md): each process, how it reaches the kernel, what each token is refused, and the platforms it runs on.
- [Constraints](architecture/constraints.md): the rules no feature, plugin or client may break, each with its reason, its mechanism, its test and its decision.
- [Data](architecture/data.md): how the hub routes, stores and cuts every market data read.
- [Orders](architecture/orders.md): the path an order takes to a broker: who may send it, when it waits for your approval, how it is routed, checked, journaled and reconciled.
- [Security](architecture/security.md): whom Taji trusts, what each boundary stops and what it does not.
- [The plugin platform](architecture/plugins.md): how a plugin is composed, hosted, confined and installed while Taji runs.

## Reference

The configuration, the vocabulary and what each provider serves, each held by the code or a test.

- [Configuration](reference/configuration.md): environment variables, settings, state directory, ports.
- [Glossary](reference/glossary.md): every term Taji uses, one line each, with the page that explains it.
- [Vendors](reference/vendors.md): every vendor plugin against what presenting the vendor asks, generated.
- [Coverage](reference/coverage/README.md): what each provider serves, generated.
- [Capabilities](reference/capabilities.md): every capability group with its page, example and skill section, generated.

## Contribute

Change Taji: what to read first, how to send a change, the checks, and the rules for docs and the window.

- [How Taji tests](contribute/test-strategy.md): which layer a check belongs in, what makes a test deterministic, and what CI leaves out.
- [Testing](contribute/testing.md): which checks a change needs, and how to run them.
- [How Taji is built, tested and released](contribute/ci.md): what CI runs on a pull request, on `main`, nightly and at release, and how to rerun a job.
- [Writing Taji docs](contribute/docs.md): the page types, templates and rules.
- [The window's UI](contribute/ui.md): what the window may compute, scene first, tokens, parts, accessibility and copy.
- [Shoot a README clip or still](contribute/media.md): the reels and scenes behind the README's media, and how to add one.
- [Docs benchmarks](contribute/benchmarks.md): Taji's docs scored against the sites named as benchmarks, and the gaps.
- [AGENTS.md](../AGENTS.md): what to read before editing, the commands and the rules.
- [CONTRIBUTING.md](../CONTRIBUTING.md): how to send a change.
- [SECURITY.md](../SECURITY.md): how to report a vulnerability.

## What these docs are not

They hold no route table, no field list and nothing code states. The routes are the `//!` header of `engine/crates/taji/src/wire/mod.rs`, served as `GET /read/routes`; the plugin contract is `schema/taji.json`; how an agent drives Taji is `agent/skills/taji/SKILL.md`.
