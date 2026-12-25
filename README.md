<div align="center">

<img src=".github/readme/logo.svg" width="96" alt="">

# Taji

**The open source operating system for trading, built for you and your agent.**

[![CI](https://img.shields.io/github/actions/workflow/status/TajiAI/Taji/ci.yml?branch=main&style=flat-square&label=ci)](https://github.com/TajiAI/Taji/actions/workflows/ci.yml) [![Release](https://img.shields.io/github/v/release/TajiAI/Taji?style=flat-square&label=release)](https://github.com/TajiAI/Taji/releases/latest) [![Discord](https://img.shields.io/badge/Discord-join-5865F2?style=flat-square&logo=discord&logoColor=white)](https://discord.gg/xSPSSp3VFb) [![Licence](https://img.shields.io/badge/licence-Apache--2.0-C9A961?style=flat-square)](LICENSING.md) ![macOS, Windows and Linux](https://img.shields.io/badge/macOS%20%C2%B7%20Windows%20%C2%B7%20Linux-supported-4c4c4c?style=flat-square) ![Telemetry](https://img.shields.io/badge/telemetry-none-2ea44f?style=flat-square)

[Install](#install) · [Quickstart](docs/guide/first-session.md) · [Connect your agent](docs/guide/agent.md) · [Build a plugin](docs/plugins/README.md) · [Docs](https://docs.taji.is)

</div>

![Taji's window: Robinhood is linked, a live SPY chart is joined by a second chart, an option chain and a ladder, which are resized and rearranged, the user asks by voice, their agent marks a supply zone, and its sell limit is approved from a phone.](.github/hero.gif)

<p align="center"><sub>Link Robinhood, arrange live panes your way, talk to your agent, and approve its limit from your phone.</sub></p>

## Why Taji

Trading tools have no common ground. Your charts, brokerage, data feeds and agent each live in their own app, so when the market opens you're pasting screenshots from one into another.

Taji is the common ground: a kernel on your machine that every brokerage, data feed and pane plugs into, with two equal clients, you in its window and your agent over MCP. Every piece of data and every action is [one API](docs/api/README.md) they share, and your scripts call it too.

**A platform built for the future.** Taji is built in Rust with security, performance, and extensibility encoded in its DNA. Any trading workflow can be built even better on Taji, in the open.  

**AI-pilled.** Your agent is a core pillar of Taji, not a chatbot stapled on. It reads and acts on everything you can, with your permission. Type to it, or just talk.

**Get the most out of your services.** Taji runs on your own brokerages, data providers and AI subscription, with no extra fees.

**[Read the manifesto](docs/manifesto.md)**: why we built Taji, and where it's going.

<table>
<tr>
<td width="50%" valign="top"><img src=".github/readme/open.svg" width="28" alt=""><br><b>Free and open source</b><br>Runs on your machine. No account, no subscription, no telemetry.</td>
<td width="50%" valign="top"><img src=".github/readme/edge.svg" width="28" alt=""><br><b>Unlock your edge</b><br>Taji connects brokerages, data providers and <a href="docs/guide/agent.md">AI agents</a>, together in one window, with no new fees on top.</td>
</tr>
<tr>
<td width="50%" valign="top"><img src=".github/readme/secure.svg" width="28" alt=""><br><b>Secure by default</b><br>Credentials are sealed on your device and go only to their own vendor.</td>
<td width="50%" valign="top"><img src=".github/readme/plugin.svg" width="28" alt=""><br><b>Extensible by nature</b><br>Everything in Taji is a <a href="docs/plugins/README.md">plugin</a>. From real-time volume footprints to dealer positioning, your edge is a plugin away, and any data of your own, from a <a href="docs/cookbook/python-csv-source.md">CSV</a> to a private feed, comes in as one. Built for and by the trading community.</td>
</tr>
</table>

<div align="center">

<sub><b><a href="docs/reference/vendors.md">BROKERAGES AND DATA</a></b></sub>

<img src="plugins/alpaca/ui/mark.svg" height="30" alt="Alpaca">&nbsp;&nbsp;&nbsp;<img src="plugins/ibkr/ui/mark.svg" height="30" alt="Interactive Brokers">&nbsp;&nbsp;&nbsp;<img src="plugins/robinhood-agentic/ui/mark.svg" height="30" alt="Robinhood">&nbsp;&nbsp;&nbsp;<img src="plugins/schwab/ui/mark.svg" height="30" alt="Schwab">&nbsp;&nbsp;&nbsp;<img src="plugins/tradestation/ui/mark.svg" height="30" alt="TradeStation">&nbsp;&nbsp;&nbsp;<img src="plugins/tradovate/ui/mark.svg" height="30" alt="Tradovate">&nbsp;&nbsp;&nbsp;<img src="plugins/cboe-daily/ui/mark.png#gh-light-mode-only" height="30" alt="Cboe"><img src=".github/readme/cboe.png#gh-dark-mode-only" height="30" alt="Cboe">&nbsp;&nbsp;&nbsp;<img src="plugins/databento/ui/mark.svg" height="30" alt="Databento">&nbsp;&nbsp;&nbsp;<img src="plugins/massive/ui/mark.png" height="30" alt="Massive">&nbsp;&nbsp;&nbsp;<img src="plugins/unusual-whales/ui/mark.svg" height="30" alt="Unusual Whales">&nbsp;&nbsp;&nbsp;<img src="plugins/ssga/ui/mark.svg" height="30" alt="State Street">&nbsp;&nbsp;&nbsp;<img src="plugins/coinbase/ui/mark.svg" height="30" alt="Coinbase">&nbsp;&nbsp;&nbsp;<img src="plugins/kraken/ui/mark.svg" height="30" alt="Kraken">&nbsp;&nbsp;&nbsp;<img src="plugins/bitstamp/ui/mark.svg" height="30" alt="Bitstamp">&nbsp;&nbsp;&nbsp;<img src="plugins/yahoo/ui/mark.svg" height="30" alt="Yahoo Finance">

<sub><b>AGENTS</b></sub>

<img src="ui/src/art/logos/claude.svg" height="30" alt="Claude Code">&nbsp;&nbsp;&nbsp;<img src=".github/readme/codex.svg#gh-light-mode-only" height="30" alt="Codex"><img src="ui/src/art/logos/codex.svg#gh-dark-mode-only" height="30" alt="Codex">&nbsp;&nbsp;&nbsp;<img src="ui/src/art/logos/cursor.svg" height="30" alt="Cursor">&nbsp;&nbsp;&nbsp;<img src="ui/src/art/logos/antigravity.svg" height="30" alt="Antigravity">&nbsp;&nbsp;&nbsp;<img src="ui/src/art/logos/muse.svg" height="30" alt="Muse">&nbsp;&nbsp;&nbsp;<img src=".github/readme/grok.svg#gh-light-mode-only" height="30" alt="Grok"><img src="ui/src/art/logos/grok.svg#gh-dark-mode-only" height="30" alt="Grok">

</div>

## A look inside

**Build the desk you want.** Pull any pane from the gallery and drop it where you like, drag a gap to resize, swap panes, or stack them as tabs. Every pane is a plugin, and every layout is kept.

![One SPY chart becomes a desk: an option chain is added and swapped with it, a ladder is found by search and dropped under the chart, the columns are resized, and positions are stacked as a tab.](.github/readme/canvas.gif)

**Trade from the chart.** Positions, working orders and their exits are lines you drag, across every account you link.

![A chart with a position, working orders and their exits drawn as lines.](.github/readme/trading.png)

**Live bars beside years of history.** Each chart names its source; Taji reads them as one.

![Two SPY charts: live one-minute bars beside three years of daily bars.](.github/readme/data.png)

**Backtest decades, then trade on what you find.** Your agent tests an idea across decades of history, read as of each day so no bar knows its future, then brings the answer to the live chart: an indicator added, an alert set, an order waiting for your approval.

![The agent is asked to backtest buying SPY when it closes back above its 200-day average over twenty years; it reads the history as of each day, reports a small edge with its numbers, then adds the 200-day average to the live chart and sets an alert on it for the next reclaim, which the Alerts pane lists.](.github/readme/backtest.gif)

**Your desk on your phone.** [Remote Control](plugins/tailscale/README.md) opens the same Taji from anywhere with Face ID; nothing is installed on the phone.

<p align="center"><img src=".github/readme/phone-desk.png" width="30%" alt="A chart, two approvals waiting.">&nbsp;&nbsp;<img src=".github/readme/phone-chain.png" width="30%" alt="An option chain, a spread drafted.">&nbsp;&nbsp;<img src=".github/readme/phone-chats.png" width="30%" alt="Chats, listed by desk."></p>

## Features

<table>
<tr><th width="22%"></th><th width="39%">You, in the window</th><th width="39%">Your agent, over MCP</th></tr>
<tr><td><b>Market data</b><br><sub>Real-time and historical</sub></td><td>Every <a href="docs/reference/coverage/README.md">source you link</a>, and any data of your own <a href="docs/cookbook/python-csv-source.md">as a plugin</a>, read as one and stored on your machine.<br><kbd>Bars</kbd> <kbd>Quotes</kbd> <kbd>Depth</kbd> <kbd>Trades</kbd> <kbd>Option chains</kbd></td><td>The same data as typed rows, never a screenshot.<br><kbd>read</kbd> <kbd>wait</kbd></td></tr>
<tr><td><b>Backtesting</b><br><sub>Decades of history, no lookahead</sub></td><td>Every bar your sources hold, stored on your machine and read as of any date.</td><td>Tests your idea across decades of point-in-time reads, then sets the alerts and places the orders its findings call for.<br><kbd>read</kbd></td></tr>
<tr><td><b>Charts</b><br><sub>110 indicators, and your own</sub></td><td>Drawings, alerts and orders on the plot.<br><kbd>Candles</kbd> <kbd>Heikin Ashi</kbd> <kbd>Renko</kbd> <kbd>Compare</kbd></td><td>Sees where your crosshair rests, then points, draws, adds an indicator or writes a new one in Rust, compiled on your machine by the Rust compiler Taji ships and run sandboxed in the kernel.</td></tr>
<tr><td><b>Panes</b><br><sub>Dragged, resized and stacked into <a href="docs/guide/desks.md">layouts</a></sub></td><td><kbd>Chart</kbd> <kbd>Ladder</kbd> <kbd>Options</kbd> <kbd>Screener</kbd> <kbd>Watchlist</kbd> <kbd>Book</kbd> <kbd>Calendar</kbd> <kbd>Reference</kbd></td><td>Reads every pane you see: nothing in the window is hidden from it.</td></tr>
<tr><td><b>Trading</b><br><sub>Paper, live and simulated</sub></td><td><a href="docs/guide/trading.md">One book</a> across every brokerage you link. Trade from the ticket, the chart or the ladder.</td><td>Places orders, and stages one in your ticket when you ask. A live one waits for your approval by default.</td></tr>
<tr><td><b>Voice</b><br><sub>Talk to Taji</sub></td><td>Agentic voice, built in: press <kbd>⌘⇧V</kbd> and ask out loud. Runs on your own <a href="plugins/openai/README.md">OpenAI</a> or <a href="plugins/gemini/README.md">Gemini</a> key.</td><td>Hears your words as its prompt and has its answer spoken back. The voice itself places and approves nothing.</td></tr>
<tr><td><b>Plugins</b><br><sub>Rust, Python, TypeScript or any language</sub></td><td>Every data source, brokerage, pane and indicator is a <a href="docs/plugins/README.md">plugin</a>, the chart included. Write one in Rust, Python on CPython 3.15, TypeScript (a backend on Bun, a pane in the window) or <a href="docs/plugins/protocol.md">any language</a>, and an <a href="docs/indicators/README.md">indicator</a> in Rust, compiled to WebAssembly and run in a sandbox. One your agent writes is marked yours, names every host it reaches, and stops at your switch.</td><td>A plugin's verbs and data reach it through the same <a href="docs/guide/agent.md">nine tools</a>. Writes its own: a backend that computes a product from your data, or a source that fetches one from a vendor, in Python on CPython 3.15 or TypeScript on Bun, with any package it declares, type-checked and linted at its write and run sandboxed, its figures untested until a study tests them. Or a pane in TSX, drawn in Taji's window with no bundler, which it reads back as text.</td></tr>
</table>

## Install

| | From a release | From source |
|---|---|---|
| macOS 27+, Apple Silicon | [Download `Taji-macos-arm64.dmg`](https://github.com/TajiAI/Taji/releases/latest/download/Taji-macos-arm64.dmg) | [Build from source](docs/guide/install.md) |
| Windows 11 24H2 build 26100.9278+ with KB5120998 for process plugins, x64 | [Download `Taji-windows-x64-setup.exe`](https://github.com/TajiAI/Taji/releases/latest/download/Taji-windows-x64-setup.exe) | [Build from source](docs/guide/install.md#windows) |
| Debian 13+ or Ubuntu 26.04+, x64 | [Download `Taji-linux-x64.deb`](https://github.com/TajiAI/Taji/releases/latest/download/Taji-linux-x64.deb) | [Build from source](docs/guide/install.md#linux) |

Taji is 0.x: start on the simulator, and place your first live orders small.

Every release and its notes are on [GitHub Releases](https://github.com/TajiAI/Taji/releases); [Install Taji](docs/guide/app.md) walks each route, then verifying a download, updating and uninstalling. From source, with the toolchain installed, at the repository root:

```sh
make setup
make dev
```

The first run needs no account and no key: when Taji is open, go on to [the quickstart](docs/guide/first-session.md), which ends in an order on the simulated broker. [If it fails](docs/guide/install.md#if-it-fails).

## Privacy and security

Taji is local-only: no account, telemetry, analytics or crash reporting, and no Taji server receives your keys, accounts or orders. Keys are sealed in a vault on your device and go only to their vendor, never to your agent, the window's page, an installed plugin or one your agent writes. Beyond the keyless defaults, data leaves only toward what you link (brokerages, data providers, your agent platform, voice, channels and Remote Control) and the hosts a plugin your agent writes names, which Taji's own chrome shows. [Security](docs/architecture/security.md) ties each claim to its test and lists the keyless defaults, one of them Taji's: `logos.taji.is` (it receives your IP and every symbol the window draws, positions and tickets included, and returns its logo; `TAJI_LOGO_URL=` turns it off). The update notice asks GitHub's API, a bare GET at boot and every 24 h; `TAJI_NO_UPDATE_CHECK=1` turns it off. Report a vulnerability through [SECURITY.md](SECURITY.md).

> [!IMPORTANT]
> Taji is published only at `github.com/TajiAI/Taji`. The [Discord](https://discord.gg/xSPSSp3VFb) linked above is Taji's only community, and nobody from Taji will message you first. Nobody from Taji will ask for your keys, passwords or vault backup; a copy that does is not Taji.

## Contributing

[CONTRIBUTING.md](CONTRIBUTING.md) says how to report an issue and send a pull request; both are welcome. [AGENTS.md](AGENTS.md) has the build and test commands and the rules for working in the repository.

## Licence

[Apache-2.0](LICENSE-APACHE)

## Disclaimer

> [!WARNING]
> Taji is not financial, investment or tax advice. Trading can lose money, with margin, options or futures more than you put in. A connected agent can place orders, real-money ones on a live account (each waits for your approval unless you turn approvals off); you are responsible for every order sent. Taji is provided as is, without warranty or liability (Apache-2.0 sections 7 and 8).

Taji is independent: not affiliated with, partnered with or endorsed by any brokerage, data provider, agent platform or service it works with. Their marks are theirs, used only to identify them. Yahoo Finance, on with no key, is read by automated access its terms forbid; the first run says so, and Connections turns it off.
