# Build plugins

**A plugin is the deepest way to fit Taji to your workflow: a manifest and the code behind it that add a backend, panes and chart layers, or indicators of your own, served on the same wire as Taji's.**

To use the plugins that ship with the app, or to turn one off, add or remove one, read [Use plugins](../guide/plugins.md); this page is for building them.

Everything Taji does beyond its core is a plugin: every data source, brokerage, messaging channel and pane, the chart included. A plugin declares what it adds in one file, `taji-plugin.toml`, and the kernel serves each addition on the same wire your window and your agent already use.

- **A backend.** A plugin adds verbs your agent calls as tools, nodes it reads, data sources and data products of its own ([Your first plugin](first-plugin.md), [Add a data source](source.md)), and your agent can write one while Taji runs ([Plugins your agent writes](written.md)).
- **On each desk.** A process plugin serves a verb and a node per desk, adds a key to a desk's summary, keeps records per desk, adds rows and notices to the events log, words to desk search and items to Quit's list ([A plugin on each desk](desks.md)), reads history across many symbols as of an instant and buys data inside its own verb calls under a budget you set ([History and purchases](data.md)).
- **Views.** It adds panes to Taji's window and layers drawn on the chart from its own products ([Write a pane](pane.md), [Draw a chart layer](layer.md)), and your agent can write a pane while Taji runs ([a written pane](written.md#how-does-your-agent-write-a-pane)).
- **Indicators of its own.** It ships script indicators that you draw on a chart like any other ([Your first plugin](first-plugin.md)).
- **Orders you armed.** It proposes strategies that place, reprice and cancel orders on a sim or paper account inside what you armed, run as a program Taji starts or in its own process ([Strategies](strategies.md)).
- **Published by you.** You pack a plugin into a registry you sign, and Taji installs it by its consent digest, then updates or removes it ([Publish a plugin](publish.md)). There is no hosted registry, and a release kernel holds no registry key: installing from a registry needs a debug kernel and your own signed registry.

## How it works

1. **Declare.** You list what the plugin adds in `taji-plugin.toml`: verbs, nodes, sources, products, indicators, panes and layers ([the manifest](manifest.md)).
2. **Serve.** A program answers what the manifest declares: a process in any language that speaks `taji-plugin/1`, or a Rust crate compiled into the kernel ([how one runs](#how-does-a-plugin-run-beside-the-kernel)).
3. **Use.** The kernel reads every plugin into one registry at boot, and the wire, your agent's tools and its skill all come from that registry, so a plugin's verb is callable from the window and from your agent the moment it loads.

This page then tells you which kind of plugin you need and what a process plugin can and cannot do.

## What is a plugin?

A plugin is a directory holding a manifest, `taji-plugin.toml`, and the code that serves what the manifest declares: routes your agent can call (verbs), values it can read (nodes), data sources, its own data products, script indicators, panes and chart layers. The [manifest reference](manifest.md) lists every table.

The registry is what `GET /read/plugins` serves. The kernel knows only the seam every plugin is built on, `taji_plugin` ([0003](../decisions/0003-plugin-on-sdk-alone.md)), and names one plugin itself: `taji`, which owns `taji.sessions`.

What a plugin adds is its own API, not Taji's. A vendor's data, though, fills a platform product, such as `bars` or `quotes`, that a second provider could fill too, so no vendor's shape reaches your window or your agent ([0004](../decisions/0004-capabilities-through-the-hub.md)).

## Which kind do I need?

Pick the row that matches what you want Taji to do. Each kind is a set of manifest tables; one plugin can be more than one kind, as a feature that also draws a layer.

| You want | Kind | Runs | Declares | Start with |
|---|---|---|---|---|
| Your agent to call your code and read its state | verb and node | a process | `[[kernel.verbs]]`, `[[kernel.nodes]]` | [Your first plugin](first-plugin.md) |
| Something different on each desk: a verb and a node per desk, a key in its summary, its own records, event rows and notices, search words and busy items | desk | a process | `[[kernel.verbs]]` and `[[kernel.nodes]]` under `desk/{desk}/`, `[[kernel.fields]]`, `desk_records`, `notices` | [A plugin on each desk](desks.md) |
| History across many symbols as of an instant, and data bought while one of its verbs runs | history and purchase | a process | `[grants] reads`; a verb on a desk to buy in | [History and purchases](data.md) |
| Bars, quotes or a product of your own from a vendor or a file | source | a process, in Python or Rust | `[[sources]]`, `[[products]]` | [Add a data source](source.md) |
| A view of your own in Taji's window | pane | a framed page beside its process (a window-only plugin runs no process, so `TAJI_PLUGINS` refuses it: it loads only through a registry install, or shipped with Taji) | `[[ui.panes]]` | [Write a pane](pane.md) |
| A product computed from Taji's data, with a script and a chart layer | feature | a process; `taji plugin new --feature` scaffolds one in Rust | `[grants] reads`, `[[products]]`, `[[kernel.indicators]]` | [Build a feature plugin](feature.md) |
| One of your products drawn on the chart | layer | the window, from a feature's rows | `[[ui.layers]]` | [Draw a chart layer](layer.md) |
| A script of your own that ships with a plugin and reads `d.product` | indicator | the kernel compiles the script | `[[kernel.indicators]]` with `category`, `description` and `needs` | [The manifest](manifest.md#kernelindicators), [Inputs: `d.product`](../indicators/inputs.md) |
| Alerts and fills sent to a messaging app, and your replies heard | channel | compiled into the kernel | a `Channel` arm | [Write a channel](channel.md) |
| A data source or brokerage built into Taji, with orders | provider | compiled into the kernel | `[[sources]]`, `[[link]]`, a venue arm | [Write a compiled-in provider](provider.md) |
| A voice model you talk to, handing your words to the desk's agent | voice | compiled into the kernel | a `Voice` arm, a `[[link]]` with `group = "Voice"` | [Write a voice arm](provider.md#write-a-voice-arm) |
| Helper programs beside your process: one kept running with it, or one started per piece of work; or a process that runs from Taji's start | sidecar and child | each in the sandbox beside a process, under its grants | `[[sidecars]]`, `[process.children]`, `[process] start = "boot"` | [Sidecars and children](sidecars.md) |
| A product your agent computes or fetches, or a pane it draws, written while Taji runs | written backend, source or pane | a process, in Python or TypeScript, or a pane in TSX, each version checked and numbered by the kernel | `[[sources]]`, `[[products]]`, `[process.python] packages`, `package.json` or `[[ui.panes]]` | [Plugins your agent writes](written.md) |

Once a process plugin works, [Publish a plugin](publish.md) packs it into a registry you sign so Taji installs it.

## How does a plugin run beside the kernel?

A plugin runs in one of two tiers. Tier 1 is compiled in: a Rust crate composed into a kernel binary with `taji::Kernel::new().add(P::default).run()`, which builds inside Taji's tree only (`plugins/hello` is the smallest). Tier 2 is a process: a program in any language that speaks `taji-plugin/1`, one JSON object a line over its stdin and stdout ([the process protocol](protocol.md)). Tier 2 is the tier you can write outside the tree, for some kinds ([below](#which-kinds-can-you-build-outside-a-taji-checkout)).

```mermaid
flowchart LR
  clients["Window and agent"] -->|"wire"| kernel["Kernel registry"]
  kernel --> tier1["Compiled-in plugins"]
  kernel -->|"stdio"| proc["Process plugin"]
  proc --- sandbox["OS sandbox"]
  proc -->|"CONNECT"| proxy["Its own proxy"]
  proxy --> hosts["Granted hosts"]
  kernel -->|"framed page"| pane["Pane in the window"]
```

Read it from the left. Your window and your agent reach the kernel over the wire, and the kernel's registry answers every plugin's routes. A compiled-in plugin runs inside the kernel's process. A process plugin runs as its own program in the OS sandbox and talks to the kernel over stdio alone; its only network is its own proxy, which reaches the hosts its manifest grants. A pane is a page the window draws in a sandboxed frame, which holds no token and reaches the kernel only through the window.

The kernel starts a process plugin at its first call, or as soon as it is seated when its manifest declares `start = "boot"`, under its sandbox. A call unanswered in `call_timeout_s` (30 s by default) answers `504 timeout` and the process keeps running; a call of an `answers = "changes"` verb waits up to 30 minutes instead. If the process exits, every call in flight answers `502 plugin_exited`, and the next call restarts it after 1, 2, 4, then 8 s (a seated `start = "boot"` plugin restarts at the wait's end, with no call). The fifth exit in 10 minutes turns it off until the next boot, so one broken plugin never takes the kernel down with it. Its sidecars and children run in the sandbox beside it, each supervised on its own ([Sidecars and children](sidecars.md)).

## What does a process plugin look like at work?

`plugins/echo` is the smallest process plugin, written in Rust on `taji-sdk`. Its manifest declares one verb, `echo/say`, which takes `{"text"}`, and one node, `echo`, which reads the last text it was told. Staged in `TAJI_PLUGINS`, it loads beside the kernel's compiled-in plugins. Telling it `hello` with `POST /verb/echo/say` answered:

```json file="examples/overview/say.json"
{
  "said": "hello"
}
```

Then `GET /read/echo` read its node:

```json file="examples/overview/node.json"
{
  "text": "hello"
}
```

And `GET /describe/plugins` counted the registry:

```json file="examples/overview/plugins.json"
{
  "line": "29 plugins, 29 enabled, 1 verbs"
}
```

*Captured 2026-12-04 on a keyless headless kernel, with `plugins/echo` staged in `TAJI_PLUGINS`.*

Follow the call through the outputs:

- **Say.** The kernel matched `echo/say` to echo's row in the registry, started its process in the sandbox and sent it the call over stdio. The process answered `{"said": "hello"}`, and the kernel served that answer as the verb's.
- **Read.** Having answered, the process sent the kernel a `set` of its node. The kernel holds the value, so `GET /read/echo` read `hello` without asking the process again.
- **Count.** The registry holds 31 plugins: those Taji carries, echo, and `csv-source` and `samplefeed`, which every capture kernel stages. Echo's is the only plugin verb, and every one of them is enabled.

## What can a process plugin not do, and why?

A process plugin is code you did not write running on your trading machine, so the kernel admits it with less than a compiled-in plugin gets. It cannot:

- Hold a key, a token or any secret value. One that signs in declares `[sign_in]` of kind `key` or `oauth` and exactly one source; its process holds markers that its relay swaps for your key toward the declared hosts alone ([0005](../decisions/0005-no-key-reaches-a-client.md)).
- Reach the network except through `CONNECT` on its own proxy to a host in `[grants] net.hosts`, or through its relay. It cannot reach the wire, `localhost` or a port Taji listens on.
- Place or read orders, or read an account, except as a [strategy](strategies.md) you armed, which reads its own row's orders, fills and positions: its `[grants] reads` names data products only, and venues are compiled in.
- Buy data, or ask its price with `buy`'s `dry_run`, outside one of its verb calls still open on a desk, or past the budget you set for it by hand, which starts at $0 ([History and purchases](data.md)). Its `get` of `bars` or `chains` reads only what Taji holds.
- Replace a core key on the root or a desk's summary, or push a key, a node's `changed`, a row, a notice, a search word or a busy item under any id but its own ([A plugin on each desk](desks.md)).
- Draw in a browser, or in Taji's window outside its frame, except a `[[ui.layers]]` layer, which the window draws from the `Shapes` a stock renderer or your packed builder returns ([Draw a chart layer](layer.md)).
- Declare a native indicator: its `[[kernel.indicators]]` rows ship scripts.
- Serve a core product other than `index_daily` (history), `bars` (history and live), `quotes` and `depth` (now and live), `chains` (history), `trades` (live) and `earnings` (history, `equity`).
- Declare a plan, a cost, limits or a rank. A new source lands last; you reorder sources with `POST /verb/link/prefer`.
- Take a first-party provider's id, or a source id other than its plugin's id or `<id>-<word>`.
- Run on a kernel outside its manifest's `taji` range (one your agent wrote is asked at its write alone), or unconfined on a release kernel: only a debug build under `TAJI_UNSANDBOXED=1` skips the sandbox. Before a process starts, the kernel runs its own binary under a plugin's sandbox as a canary, with a proxy for a plugin granted the network and with no network for one that is not, and starts none of that kind if the sandbox lets the canary through.

## Which kinds can you build outside a Taji checkout?

Taji publishes `taji-sdk` on crates.io and no other SDK, and `taji-open`, the crate that builds the `taji` binary (`taji plugin new`, `check` and `dev`), is not published: you build `taji` once from a checkout. Past that:

| Kind | Outside a checkout | What needs one |
|---|---|---|
| A process in any language over [the protocol](protocol.md) | Yes: a manifest and a program | |
| A backend or source your agent writes | Yes: it is posted to a running Taji, which carries the runtimes, both SDKs and the checkers (a source build lays the checkers itself) | |
| A Rust feature backend | Yes, on `taji-sdk`; its layers draw with a stock renderer | `check`'s `draw` step, which says `SKIP` |
| A Python plugin | No | the Python SDK is not published, and the runtime is the checkout's `.python` |
| A pane, or a custom layer builder | No | `ui/pack.ts` and `bun`; `@taji/plugin` is not published; `check`'s `pane` step says `SKIP` |
| A provider or a channel | No | it is compiled into the kernel |

## Which source answers a read?

A read that names no provider falls past every source that is unlinked, off (`data.<id>=false`), down (the fifth exit), failing or missing the symbol. When none serves it, the answer is `404 not_listed` or `501 not_served`. A read pinned with `provider=<id>` never falls. On an Arrow answer, the metadata's `provider` names the source of each item.

## What do you build against?

Outside Taji's tree you hold this guide, `schema/taji.json` and an SDK, for the kinds [above](#which-kinds-can-you-build-outside-a-taji-checkout). `schema/taji.json` is the contract, version `0.4.0` (`taji_plugin::API`): the manifest and every message are its `$defs`, the only surface Taji promises, versioned by [the compatibility rules](../reference/compatibility.md). The SDKs carry no promise while that version is `0.x`.

| SDK | Serves | From |
|---|---|---|
| Rust, `taji-sdk` | verbs, nodes, pulled desk nodes and products; reads the hub through `Cx::get` and `Cx::stream`, history through `Cx::scan` and `Cx::held`; buys inside a verb call through `Cx::buy`; hears desk moves (`Cx::desks`, `Cx::records`, `on_desk`); says `changed`, `field`, `event`, `notice`, `search` and `busy` | crates.io; source in `packages/taji-rs` |
| Python, `taji` | what `taji-sdk` serves, by the names [below](#which-call-has-which-name-in-each-sdk), and data sources with their sign-in | this repository, `packages/taji-py/src/taji/__init__.py` |
| TypeScript, `@taji/process` | the same, on Taji's Bun; a written backend or source too | this repository, `packages/taji-ts/index.ts` ([Plugins your agent writes](written.md#what-do-the-sdks-give-it)) |
| Window, `@taji/plugin` | a pane's frame and its port to the window | this repository, `packages/plugin` ([a plugin's window half](window.md)) |
| A written pane's `@taji/plugin`, `@taji/plugin/chart` and `@taji/plugin/kit` | what a pane your agent writes in TSX may import, beside the npm packages its `package.json` declares: Taji's parts, Base UI and icons from the kit, `draft` and `usePickedAccount` to stage orders under `[ui] trades` | this repository, `packages/plugin/pane/plugin.d.ts`, `chart.d.ts` and `kit.d.ts` ([what a written pane can import](written.md#what-can-a-written-pane-import)) |
| Compiled in, `taji-plugin` | every kind, inside the kernel | this repository, `engine/crates/taji-plugin` |

Taji publishes none of the others to PyPI, npm or crates.io: PyPI's `taji` is a placeholder Taji holds, and any other package of those names there is not Taji's. Each process SDK refuses to start when what it registers differs from the manifest. `taji plugin new <id> --feature` scaffolds a Rust feature plugin, and `--pane` a window-only one that draws a `Chart`.

### Which call has which name in each SDK?

Each process SDK sends and hears the same [`taji-plugin/1`](protocol.md) lines. Python's and TypeScript's asks are awaited, and an ask the kernel refuses raises or throws `Refused`; Rust's block.

| Call | Rust, `taji-sdk` | Python, `taji` | TypeScript, `@taji/process` |
|---|---|---|---|
| A verb | `Plugin::verb` | `@p.verb(route)` | `p.verb(route, (args, bindings) => …)` |
| A node's value | `Plugin::node` | `p.set(node, value)` | `p.set(node, value)` |
| A pulled node (a path holding `{`) | `Plugin::pull` | `@p.pull(path)` | `p.pull(path, (read) => …)` |
| A product's reads and subs | `Plugin::product`, `Product::history`, `Product::live`, `Sub::push`, `Sub::shut` | `@p.read`, `@p.stream`, `p.push`, `p.shut`, `p.end` | `p.read`, `p.stream`, `p.push`, `p.shut`, `p.end` |
| A desk move, the desk list, record folders | `Plugin::on_desk`, `Cx::desks`, `Cx::records` | `@p.on_desk`, `p.desks`, `p.records` | `p.onDesk`, `p.desks`, `p.records` |
| Said unasked | `Cx::changed`, `field`, `event`, `notice`, `search`, `busy`, `record` | `p.changed`, `field`, `event`, `notice`, `search`, `busy` | the same |
| A read of the hub | `Cx::get` (rows decoded) | `await p.get(product, query)`, `rows=True` decoded | `await p.get(product, query)`, `{ rows: true }` decoded |
| A live feed | `Cx::stream` | `async with p.feed(product, query) as feed` | `await p.feed(product, query)` |
| History, what the store holds | `Cx::scan`, `Cx::held` | `async with p.scan(…) as scan`, `await p.held(…)` | `await p.scan(…)`, `await p.held(…)` |
| A purchase inside a verb call | `Cx::buy` | `await p.buy(product, query, quote=False)` | `await p.buy(product, query, { quote })` |
| A child, and its end | `Cx::child`, `Plugin::on_ended` | `await p.child(argv, …)`, `@p.on_ended` | `await p.child(argv, grants)`, `p.onEnded` |
| A strategy proposed, checked, held | `Cx::propose`, `Cx::check`, `Cx::hold`, `Cx::release` | `p.propose`, `p.check_proposal`, `p.hold`, `p.release` | `p.propose`, `p.checkProposal`, `p.hold`, `p.release` |
| A `process` row traded | `Cx::automation`, a `Lane`; `Plugin::on_park`, `Plugin::on_seated` | `p.automation`, a `taji.automation.Lane`; `@p.on_park`, `@p.on_seated` | `p.automation`, a `Lane`; `p.onPark`, `p.onSeated` |
| A sign-in's check, its login | none | `@p.check`, `p.login` | `p.check`, `p.login` |

The SDKs' name for a strategy is `automation`. Its check is `check_proposal` and `checkProposal` there because `check` is the sign-in's. A lane's turn is `async with lane.turn() as t` in Python and `await lane.turn(async (t) => …)` in TypeScript; each keeps its decisions and feed cursor in the Rust SDK's files under `taji-sdk/` in `HOME`, so a plugin rewritten in another of the three finds them. An armed child's program, `taji-automation/1`, has Rust's `automation::Program` alone.

## What is not built yet?

- The author loop is boot discovery, `taji plugin new`, `taji plugin check` (fixtures, no kernel), `taji plugin dev` (a throwaway kernel playing the fixtures live) and a local registry. A change to the manifest or the program is not reloaded: stop `plugin dev` and run it again. The window half is the exception: `bun run ui/pack.ts <dir> --watch` repacks the pane's `<dir>/ui/index.js` and each custom layer builder on every save, and with `TAJI_PLUGINS=<dir>/..` and `taji ui`, reopening the pane loads the new bundle. There is no hosted registry, and a release kernel installs from none.
- Rows cross the process protocol as JSON, bars as decimal strings, not as Arrow, which the wire's `get` answers.
- Script and layer scope not built: strategies, backtests and a perps margin model; script libraries, imports and a script screener; snapshot products in `d.product`; a bar-replay control; TPO and matrix renderers; GEX on futures (ES).
- Order flow's icebergs, largest-order and resting-time layers ask for a by-order book, which the hub routes to a provider that builds one: Bitstamp's crypto, keyless. A future's (Databento's) is built but not routed until its live read is measured, so on live futures the three layers draw nothing. `taji plugin dev` plays the fixture's order events as a by-order book, so the plugin's own fixture serves them.
- A provider's `statistics` stored by an older build count as held, so a stat a newer build of that provider adds shows only past the held span.
- Daily put/call volume from an Alpaca Basic key does not land: one read lists every live contract and reads their bars, more calls than Basic's 200 a minute, and a background read the gate refuses is not asked again that day. IV, IV rank and IV percentile come from Robinhood, IBKR or Cboe.
- The packaged app carries each bundled plugin's `indicators/` and `ui/` whole, tests and sources beside the packed `index.js`; the Plugins sheet shows each plugin's mark, its line and, on its page, what it adds and its version.

## What plugins ship with Taji?

To change or debug a vendor plugin, read its `plugins/<id>/ARCHITECTURE.md`: how the vendor works and how Taji is built on it, as [TradeStation's](../../plugins/tradestation/ARCHITECTURE.md).

**Brokerages and data**: [Alpaca](../../plugins/alpaca/README.md), [Bitstamp](../../plugins/bitstamp/README.md), [Cboe](../../plugins/cboe-daily/README.md), [Coinbase](../../plugins/coinbase/README.md), [Databento](../../plugins/databento/README.md), [SEC EDGAR](../../plugins/edgar/README.md), [Financial Modeling Prep](../../plugins/fmp/README.md), [FRED](../../plugins/fred/README.md), [Interactive Brokers](../../plugins/ibkr/README.md), [Kraken](../../plugins/kraken/README.md), [Massive](../../plugins/massive/README.md), [Robinhood](../../plugins/robinhood-agentic/README.md), [Schwab](../../plugins/schwab/README.md), [SSGA](../../plugins/ssga/README.md), [TradeStation](../../plugins/tradestation/README.md), [Tradovate](../../plugins/tradovate/README.md), [Unusual Whales](../../plugins/unusual-whales/README.md), [Yahoo Finance](../../plugins/yahoo/README.md).

**Channels** (each carries every alert and every fill, exit, rejection, approval and relink, to every linked channel, Webhook included): [Discord](../../plugins/discord/README.md), [iMessage](../../plugins/imessage/README.md), [Slack](../../plugins/slack/README.md), [Webhook](../../plugins/webhook/README.md).

**Voice**: [Gemini](../../plugins/gemini/README.md), [OpenAI](../../plugins/openai/README.md).

**Panes**: [Book](../../plugins/book/README.md), [Calendar](../../plugins/calendar/README.md), [Chart](../../plugins/chart/README.md), [Ladder](../../plugins/ladder/README.md), [Options](../../plugins/options/README.md), [Reference](../../plugins/reference/README.md), [Stock panes](../../plugins/stock/README.md), [Stock Screener](../../plugins/screener/README.md), [Watchlist](../../plugins/watchlist/README.md).

**Indicators**: [Indicators](../../plugins/indicators/README.md).

**Features**: [GEX](../../plugins/taji-gex/README.md), [Order flow](../../plugins/taji-orderflow/README.md), [Dark pool](../../plugins/taji-darkpool/README.md), [Sector heatmap](../../plugins/taji-sectors/README.md). They ship with Taji and load by default, in the app and in `make dev` ([`TAJI_BUNDLED`](../reference/configuration.md#taji_bundled)). To change one, build it from a source checkout and stage it in a directory `TAJI_PLUGINS` names, which wins over the shipped copy in that checkout's kernel ([the GEX recipe](../cookbook/gex-profile.md)); the app's package reserves the ids it ships, so the app refuses such a copy. Sector heatmap has no backend, so a kernel refuses it under `TAJI_PLUGINS`; its page says how to change it.

**Remote access**: [Tailscale](../../plugins/tailscale/README.md).

The examples, fixtures and shared library the guides and gates use have no page: `plugins/hello`, `plugins/echo`, `plugins/pyecho`, `plugins/outsider`, `plugins/keyed`, `plugins/probe`, `plugins/pyfeed`, `plugins/gexfeed`, `plugins/samplefeed`, `plugins/pyvendor` and `plugins/robinhood-reads` (`NO_PAGE` in `engine/crates/taji-docs/tests/docs.rs`).

## What proves these claims?

Each claim on this page is held by a gate in `engine/crates/taji/scripts/` or a test:

- `process_gate.sh`: verbs, nodes, MCP `describe`, restart, a refused range or claim, an indicator, `plugins/probe` and `plugins/echo`.
- `python_gate.sh`: the Python runtime and `plugins/pyecho`; with `GATE_ONLINE=1`, `plugins/pyvendor`.
- `outsider_gate.sh`: `index_daily`, `earnings`, a product of the plugin's own, `quotes`, the store across a restart, `plugins/pyfeed`, `plugins/keyed` and the fall-through.
- `plugin_install_gate.sh`: the install lifecycle. `frame_gate.sh`: framed panes. `plugin_gate.sh`: `plugins/hello`.
- `sidecar_gate.sh`: a plugin shipped to run from boot waiting for your consent, a reserved id, a sandboxed sidecar, a child and the boot's reap of a killed kernel's programs, on `docs/plugins/examples/sidecars`.
- `cargo test -p taji-open --test heavy_signs_in` and `cargo test -p taji-host --test heavy_relay`: sign-in and the relay.
- `generative_gate.sh m7`: a written backend and source in Python and TypeScript, their refusals, health, hosts and stated times, and a pane beside a Python backend.
- `generative_gate.sh m9` and `pane_gate.sh`: a written pane's write, its refused import, its served modules, its write's time and its fault; in Taji's window its mount, its remount on the next version and its text read.
- `catalog_gate.sh` and `cargo nextest run -p taji-open --test heavy_headless catalog`: GEX on a desk, its desk check, pulled levels, summary key, skill files and records (the gate), and a buy refused at its $0 budget (both).

## See also

- [Your first plugin](first-plugin.md): a Python plugin of your own with a verb, a node and an indicator drawn on a chart.
- [Plugins your agent writes](written.md): a backend, source or pane written while Taji runs, checked, numbered and seated by the kernel.
- [Strategies](strategies.md): orders a plugin proposes and you arm, its lanes and their asks, halts, park and what is closed today.
- [A plugin on each desk](desks.md) and [History and purchases](data.md): what a process plugin serves per desk, the history it reads and the data it buys.
- [The manifest](manifest.md), [the process protocol](protocol.md) and [a plugin's window half](window.md): the contract, table by table.
- [The plugin platform](../architecture/plugins.md): the registry, the tiers and install, from the inside.
- [Security](../architecture/security.md): what the sandbox, the proxy and the relay hold back.
