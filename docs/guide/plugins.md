# Use plugins

You will know which plugins ship with the Taji app, where the window shows them and what each lacks, how to turn one off, add one, remove one, set its data budget and reach its settings, and what its notices look like. You need the app [installed](app.md); you never open the repository. To write a plugin instead, start at [Plugins](../plugins/README.md).

## What ships

Four plugins are bundled with the app and load at every boot. Each is a row of `GET /read/plugins` with `source` `build`.

- **GEX**: dealer gamma exposure from an option chain, drawn as levels, a profile by strike and a curve, with two indicators ([Chart dealer gamma exposure](../cookbook/gex-profile.md)).
- **Order flow**: a liquidity heatmap, largest-order and resting-time heatmaps, trade bubbles, icebergs, best bid and ask, the resting book and a cumulative delta script ([Draw an order-flow heatmap](../cookbook/orderflow-heatmap.md), [Draw the largest order and the resting time at every price](../cookbook/orderflow-orders.md)).
- **Dark pool**: a stock's large off-exchange prints as bubbles, their notional by price, and the off-exchange share of volume ([Dark pool](../../plugins/taji-darkpool/README.md)).
- **Sector heatmap**: an index's members as tiles sized by weight and coloured by the day's change, in a pane ([Sector heatmap](../../plugins/taji-sectors/README.md)).

In a kernel built from a source checkout (`make dev`), a copy of the same id in a `TAJI_PLUGINS` directory loads instead of the bundled one, which is skipped ([`TAJI_BUNDLED`](../reference/configuration.md#taji_bundled)). The app's package reserves the ids it ships and their routes: there a `TAJI_PLUGINS` copy of one, or a plugin claiming its routes, is a refused row naming the package. Sector heatmap has no backend, and a kernel refuses a backend-less plugin there, so it has no such override.

## Where you see them

- **The pane gallery.** The dock's All panes lists each pane a plugin adds in a section named for the plugin: Sector heatmap's is under its own name. The gallery's **Get more plugins…** opens the Plugins sheet.
- **The Indicators dialog.** A chart's Indicators list holds every plugin layer and script under a **Plugins** group, each marked with its plugin's name. Rows the chart can draw now come first; a row that a link would ready says what it needs, in the kernel's sentence (`Needs order book on equities: link <provider>`). Rows for another class of symbol fold into a last group, `Not for <class>`.
- **The Plugins sheet.** The left bar's **Plugins** opens it, on two tabs under one search.
  - **Discover** is what Taji can do, by category: **Tools**, **Brokers**, **Market data**, **Agents**, **Reach you** and **Voice**; **All** shows them together. Tools are the plugins that add a pane or a chart layer: those that ship with Taji, those you installed or your agent wrote, those in `TAJI_PLUGINS`, and the registry's offers. Each is a tile, its first screenshot (or its mark where it has none) over its name and one line, the manifest's `[card]` `value` or else its `about`; one that is off says `Off`. The other categories hold the rows of the Connections page, each with its own **Link**, **Connect** or **Turn on**, and a broker's or a data source's row opens its page there.
  - **Yours** is what you have: **Written by your agent** (each with the hosts its version reaches), **Connected** (what you linked), **Installed**, **Development** (plugins from `TAJI_PLUGINS`) and **Ships with Taji**. A plugin's row says `On` or `Off`, with the reason where that is not your own switch, and has **Turn off** or **Turn on**.
  - **The search** looks through every category by name, line and category. Its last row, **Ask your agent to make it**, puts the words you typed into your desk's composer, before any draft of yours, and sends nothing; when every category is read and nothing matches, Return does it. With no agent connected it offers **Connect** instead.
  - **A tool's page**, opened from its tile or its row, shows its picture, its state and its acts. **On your chart** lists its chart layers: **Add** puts one on the focused chart, a layer that lacks a source says so with a **Link** to one that serves it, and one already there reads `On your chart`. Each pane has **Open**. Below are what it is, what it may do (its helpers, hosts, trades grant and data budget) and its id, version and publisher.

  **Robinhood** is under Ships with Taji too, since it runs a helper program outside Taji's sandbox, which its page names (`Its window helper runs outside Taji's sandbox, with your access`). A bundled plugin that runs from boot (none of the four does) reads `Off` and `Waits for your consent` until you turn it on.

![A 1-minute chart of the replayed S&P 500 with GEX's three layers bound: the legend lists GEX levels, GEX profile and GEX curve, the levels drawn as lines tagged on the price axis and the profile and curve docked at the right](../cookbook/examples/gex-profile/shot.png)

On a chart, a plugin's layer draws with its plugin's name beside its own in the legend; the pictures here hide that tag. Above, GEX's three layers over a replayed S&P 500 ([Chart dealer gamma exposure](../cookbook/gex-profile.md) draws it).

![A 10-second chart of the replayed stock DARK from 10:31 to 10:39 with Dark pool's two layers bound: its off-exchange prints drawn as bubbles over the candles, sized by shares, green for a stated buy, pink for a stated sell and grey for neither, the largest near 149.93 at 10:38; and their notional by price docked at the price axis](examples/darkpool-prints/shot.png)

Dark pool over `taji plugin dev`'s replay of `plugins/taji-darkpool/fixtures/`, its layers bound at a `min_usd` of 100,000 rather than the default 1,000,000, so eight minutes of the recording show nine prints. Its `setup.sh` holds both products open from boot, so the kernel records their rows before the picture ([the example](examples/darkpool-prints/calls.json)).

Readiness is what a plugin lacks. A layer or pane reads a product (an option chain, an order book, trades) that a linked provider must serve, so the plugin is ready on a class (`Ready: trades from <provider>`), or says what it needs and which providers would serve it (`Needs order book on equities: link <provider>`), or is not for that class. The kernel words each, and every surface draws its sentence. A tool's page on the Plugins sheet says what each layer and pane lacks, and nothing where it is ready, with a **Link** to the provider's form beside a layer your focused chart cannot draw yet. Which provider serves what is in [Coverage](../reference/coverage/README.md).

Every surface reads the same rows over the wire. On a keyless Taji with GEX in its `TAJI_PLUGINS`, `GET /read/plugins` lists every plugin, one row each: GEX's has `source` `dev`, as a plugin from that directory does, where the app's bundled copy reads `build`, `enabled` true and its three layers, `taji-gex.walls`, `taji-gex.profile` and `taji-gex.curve`. `GET /read/catalog/layer/taji-gex.walls` is the GEX levels row of the Indicators dialog: with no option chains linked, each class's `readiness` sentence names what to link.

```json file="examples/plugins/layer.json"
{
  "id": "taji-gex.walls",
  "kind": "layer",
  "title": "GEX levels",
  "about": "Each contract priced by Black-Scholes (Black-76 on futures) from its iv at the snapshot's spot, to its last trade time, at rate_pct.",
  "origin": "plugin",
  "plugin": "taji-gex",
  "version": "0.1.0",
  "needs": [
    {
      "product": "chains",
      "span": "history",
      "fields": [
        "iv",
        "open_interest"
      ]
    },
    {
      "product": "bars",
      "span": "history",
      "optional": true
    }
  ],
  "uses": [],
  "readiness": [
    {
      "class": "equity",
      "missing": [
        {
          "product": "chains",
          "span": "history",
          "providers": [
            "alpaca",
            "massive",
            "robinhood-agentic",
            "schwab",
            "tradestation",
            "unusual-whales",
            "yahoo"
          ]
        }
      ],
      "sentence": "Needs option chains on options: link Alpaca, Massive, Robinhood, Schwab, TradeStation or Unusual Whales or turn on Yahoo Finance",
      "short": "Needs a source · Alpaca, Massive +5"
    },
    {
      "class": "index",
      "missing": [
        {
          "product": "chains",
          "span": "history",
          "providers": [
            "alpaca",
            "massive",
            "robinhood-agentic",
            "schwab",
            "tradestation",
            "unusual-whales",
            "yahoo"
          ]
        }
      ],
      "sentence": "Needs option chains on options: link Alpaca, Massive, Robinhood, Schwab, TradeStation or Unusual Whales or turn on Yahoo Finance",
      "short": "Needs a source · Alpaca, Massive +5"
    },
    {
      "class": "future",
      "missing": [
        {
          "product": "chains",
          "span": "history",
          "providers": []
        }
      ],
      "sentence": "Needs option chains on future options: no provider serves it",
      "short": "Not available"
    }
  ],
  "schema": {
    "type": "object",
    "properties": {
      "expiries": {
        "description": "Which expiries count.",
        "type": "string",
        "default": "all",
        "enum": [
          "all",
          "0dte",
          "week",
          "month",
          "front",
          "to_friday",
          "to_next_friday",
          "to_opex",
          "to_next_opex",
          "to_q_opex"
        ]
      },
      "lens": {
        "description": "Which exposure.",
        "type": "string",
        "default": "gamma",
        "enum": [
          "gamma",
          "delta",
          "vanna",
          "charm",
          "vega",
          "iv_oi",
          "oi"
        ]
      },
      "rate_pct": {
        "description": "Risk-free rate, percent a year.",
        "type": "number",
        "default": 4,
        "maximum": 20,
        "minimum": 0
      },
      "style": {
        "type": "object",
        "properties": {
          "columns": {
            "description": "Which price columns draw, comma-separated.",
            "type": "string",
            "default": "flip,call_wall,put_wall,magnet,max_pain"
          },
          "emphasis": {
            "description": "The column drawn solid in the accent.",
            "type": "string",
            "default": "flip"
          },
          "move": {
            "description": "The expected move's low and high columns, as lo:hi: a bracket at the last row, the move and spot marked.",
            "type": "string",
            "default": ""
          },
          "names": {
            "description": "Each level's words, as column=Words pairs, comma-separated.",
            "type": "string",
            "default": ""
          },
          "used": {
            "description": "With move, the column of the move used, printed beside spot.",
            "type": "string",
            "default": ""
          }
        },
        "additionalProperties": false,
        "x-order": [
          "columns",
          "emphasis",
          "names",
          "move",
          "used"
        ]
      },
      "units": {
        "description": "Dollars, or the underlying's own units.",
        "type": "string",
        "default": "usd",
        "enum": [
          "usd",
          "underlying"
        ]
      }
    },
    "x-order": [
      "lens",
      "expiries",
      "units",
      "rate_pct",
      "style"
    ]
  },
  "indicator": {
    "name": "taji-gex.walls",
    "short": "GEX levels",
    "category": "Plugins",
    "pane": "overlay",
    "defaults": {
      "expiries": "all",
      "lens": "gamma",
      "rate_pct": 4,
      "units": "usd"
    },
    "plots": []
  },
  "streams": true
}
```

*Captured 2026-12-04 on a headless kernel with no key.*

## Turn one off and on, and remove one

On the Plugins sheet's **Yours**, an installed plugin has **Turn off** or **Turn on** on its row, and **Remove** beside it on its page; each opens a list of your plugins, where **Turn off**, **Turn on** and **Uninstall…** post `plugins/disable`, `plugins/enable` and `plugins/uninstall`. A plugin your agent wrote has **Turn off** or **Turn on** alone: it cannot be removed. Without the window, post the same verb with the `local` token ([Wire](../reference/wire.md#token-scopes)):

```sh
STATE="$HOME/Library/Application Support/Taji"
curl -s -H "x-taji-token: $(cat "$STATE/wire-token")" -d '{"id":"<plugin id>"}' "http://127.0.0.1:$(cat "$STATE/wire-port")/verb/plugins/disable"
```

`STATE` is the state directory, here macOS's ([Find your data](app.md#find-your-data) has each system's).

- **Off** stops the plugin's process and takes its verbs, nodes, link forms and skill out. Its row stays, `enabled` false with `reason` `disabled`. The choice is written to `plugins.json` in the state dir and a launch seats only enabled records, so it holds across restarts until you turn it on.
- **On** seats it again, if what its package says is still what you agreed to; otherwise it answers `409 consent` and you install it again.
- **Uninstall** forgets the plugin's link, removes its record and deletes its files.

A bundled plugin that runs from boot is listed there under **Shipped with Taji**, with its helpers, **Turn on** or **Turn off**, and no **Uninstall…**. It starts only on your consent, given by hand in the window:

- **Turn on** posts `plugins/enable`, which answers `409 consent` with every line the plugin may reach. The window draws them on a consent page like an install's, and its **Turn on** posts `plugins/enable {id, digest}` with the digest of the lines you read. The plugin starts at once and at every launch after, while its lines are the ones you consented to; one whose lines change waits for your consent again. The `local` token cannot turn it on: that answers `403 hand`.
- **Turn off**, shown once you have consented, also while the plugin is off because its process stopped, posts `plugins/disable`, which forgets the consent and ends its process and helpers; it waits for your consent again.

Every other plugin under **Ships with Taji** has **Turn off** or **Turn on** too, listed under **Shipped with Taji**, with no **Uninstall…**. Either choice is written to `plugins.json`, so a launch leaves out a plugin you turned off until you turn it on:

- **A bundled one** (Dark pool, GEX, Order flow, Sector heatmap) turns off and on at once, as an installed one does: off stops its process and takes its verbs, nodes, layers and panes out; on seats it again.
- **A compiled-in one** (Robinhood, Tailscale) switches at the next launch. Until then it runs on, nothing of it touched (no order, strategy or paired phone), and its row says **Off after relaunch** or **On after relaunch**. From a launch that leaves out a brokerage, each strategy on its accounts is held `plugin_off` until you resume it once the brokerage is on again.

`plugins/uninstall` answers `409 not_installed` for any of them. To load none of the four bundled ones, set `TAJI_BUNDLED` to an empty value when you start Taji from a terminal. A `TAJI_PLUGINS` plugin has no switch: take its directory out and restart.

## Add one

- **From a registry.** A plugin is installed by its consent digest: **Install** on an offer's page shows every line the plugin may reach and installs only what you read, with no relaunch. An update is the registry's higher version, offered as **Update to <version>…**. The registry is a signed directory you name in [`taji.plugins.registry`](../reference/configuration.md#tajipluginsregistry); there is no hosted one, and a released app holds no registry key, so it installs from none. [Publish a plugin](../plugins/publish.md) packs and signs one on a debug build.
- **From a directory.** Start Taji with [`TAJI_PLUGINS`](../reference/configuration.md#taji_plugins) naming a directory of process plugins. It is read at boot, so restart to change it, and it loads only a plugin with a `[process]` table.

## A plugin's data budget

A plugin that runs its own process and has commands may buy market data while one of its commands runs, as GEX's backfill asks to buy option chains. Each such plugin has a data budget of its own, which starts at $0, so it buys nothing that costs money until you set one. Its page on the Plugins sheet reads `Data budget $<budget> · $<spent> spent`.

1. Click **Set budget** on its page. The page is titled `Data budget of <name> (<id>)` and says what it may spend now and has spent.
2. Type the dollars it may spend in all, and click **Set**.

Your device's [data budget](../reference/glossary.md#data-budget) holds every buy too: a buy whose quoted price would pass either is refused. A source that prices the buy again higher as it fetches, or bills more than it quoted, can still take the spend past them. Only you can set a plugin's budget, in the window: your agent, the plugin itself, a script holding `wire-token` and your phone are refused. A buy that costs nothing, a free source's fill, needs no budget. Each purchase is logged naming the plugin and the desk it was made for. What a plugin may buy, and when, is in [History and purchases](../plugins/data.md#who-sets-a-plugins-budget).

## Notices from a plugin

A plugin whose manifest asks for notices may raise them; an installed one's install page says so: `Can show notices in Taji's window, at most one every 30 s.` A notice toasts as `<id> · plugin: <title>`, the plugin's id and a plugin mark, never the name it chose, so a plugin cannot pass for Taji's own notices of fills, rejections and sign-ins; your linked channels do not carry it. A plugin raises at most one every 30 s; its other rows stay in the events log, untoasted and silent. GEX raises one when net gamma of a symbol a desk watches turns positive or negative.

## Settings

A plugin's pane keeps its own settings under `plugin.<id>.…` keys in `settings.json`, read with `GET /read/ui/settings` ([`plugin.<id>.…`](../reference/configuration.md#pluginid)). A pane writes only its own plugin's keys.

## What a plugin cannot do

- **Add a compiled-in data source, brokerage or channel to the app.** Those kinds are compiled into the kernel, so an installed plugin adds none; building one needs a checkout ([Write a compiled-in provider](../plugins/provider.md), [Write a channel](../plugins/channel.md)). A data source your agent writes, in Python or TypeScript, is not one of them: the packaged app runs it ([Plugins your agent writes](../plugins/written.md)).
- **Do more than its manifest asks.** A process plugin runs in the OS sandbox with only the grants its manifest names: no key, no network beyond its granted hosts, no orders ([The plugin platform](../architecture/plugins.md)). Where the OS cannot sandbox it, the kernel refuses it and its row says why.
- **Spend past the budget you set.** A plugin buys data only while one of its commands runs on a desk, and only up to its own budget and your device's.

## Your agent

A plugin's verbs and products reach your agent over MCP as soon as it loads: the bridge derives a tool for each named verb and lists the rest in `describe`, and a plugin that is off answers `plugin_disabled` ([the skill](../../agent/skills/taji/SKILL.md)). Your agent cannot install, turn on, turn off or uninstall one, or set its data budget: only you can, in the window ([Connect your agent](agent.md)).

## Next

- [Plugins](../plugins/README.md): what a plugin is and how to build one.
- [Publish a plugin](../plugins/publish.md): a registry you sign, the consent digest, update and remove.
- [Configuration](../reference/configuration.md): `TAJI_BUNDLED`, `TAJI_PLUGINS`, `taji.plugins.registry` and a plugin's settings.
