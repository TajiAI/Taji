# Use plugins

You will know which plugins ship with the Taji app, where the window shows them and what each lacks, and how to turn one off, add one, remove one and reach its settings. You need the app [installed](app.md); you never open the repository. To write a plugin instead, start at [Plugins](../plugins/README.md).

## What ships

Four plugins are bundled with the app and load at every boot. Each is a row of `GET /read/plugins` with `source` `build`.

- **GEX**: dealer gamma exposure from an option chain, drawn as levels, a profile by strike and a curve, with two indicators ([Chart dealer gamma exposure](../cookbook/gex-profile.md)).
- **Order flow**: a liquidity heatmap, trade bubbles, best bid and ask, the resting book and a cumulative delta script ([Draw an order-flow heatmap](../cookbook/orderflow-heatmap.md)).
- **Dark pool**: a stock's large off-exchange prints as bubbles, their notional by price, and the off-exchange share of volume ([Dark pool](../../plugins/taji-darkpool/README.md)).
- **Sector heatmap**: an index's members as tiles sized by weight and coloured by the day's change, in a pane ([Sector heatmap](../../plugins/taji-sectors/README.md)).

A copy of the same id in a `TAJI_PLUGINS` directory loads instead of the bundled one, which is skipped ([`TAJI_BUNDLED`](../reference/configuration.md#taji_bundled)). Sector heatmap has no backend, and a kernel refuses a backend-less plugin there, so it has no such override.

## Where you see them

- **The pane gallery.** The dock's All panes lists each pane a plugin adds in a section named for the plugin: Sector heatmap's is under its own name. The gallery's **Get more plugins…** opens the Plugins sheet.
- **The Indicators dialog.** A chart's Indicators list holds every plugin layer and script under a **Plugins** group, each marked with its plugin's name. Rows the chart can draw now come first; a row that a link would ready says what it needs, as `Needs order book · <providers>`. Rows for another class of symbol fold into a last group, `Not for <class>`.
- **The Plugins sheet.** The left bar's **Plugins** opens "Add panes and commands to Taji": **Installed** (plugins you installed), **Development** (plugins from `TAJI_PLUGINS`), **Built in** and **Available** (the registry's offers). The four bundled plugins are cards under **Built in**, each naming the panes and layers it adds; none has a control.

Readiness is what a plugin lacks. A layer or pane reads a product (an option chain, an order book, trades) that a linked provider must serve, so the plugin is ready on a class (`Ready on equities`), or says what it needs and which providers would serve it (`Needs order book on equities · link <provider>`), or is not for that class. An installed plugin's row in the Plugins sheet carries the same line, with a **Link** button to the provider's form. Which provider serves what is in [Coverage](../reference/coverage/README.md).

## Turn one off and on, and remove one

An installed plugin has **Turn off** or **Turn on** and **Remove** on its card in the Plugins sheet; each opens the sheet's list, where **Turn off**, **Turn on** and **Uninstall…** post `plugins/disable`, `plugins/enable` and `plugins/uninstall`. Without the window, post the same verb with the `local` token ([Wire](../reference/wire.md#token-scopes)):

```sh
curl -s -H "x-taji-token: $(cat "$STATE/wire-token")" -d '{"id":"<plugin id>"}' "http://127.0.0.1:$(cat "$STATE/wire-port")/verb/plugins/disable"
```

`$STATE` is the state directory ([Find your data](app.md#find-your-data)).

- **Off** stops the plugin's process and takes its verbs, nodes, link forms and skill out. Its row stays, `enabled` false with `reason` `disabled`. The choice is written to `plugins.json` in the state dir and a launch seats only enabled records, so it holds across restarts until you turn it on.
- **On** seats it again, if what its package says is still what you agreed to; otherwise it answers `409 consent` and you install it again.
- **Uninstall** forgets the plugin's link, removes its record and deletes its files.

A bundled plugin has none of these: all three verbs answer `409 not_installed` for an id the build or `TAJI_PLUGINS` holds, so it stays on every launch. Close its panes and remove its layers from a chart to stop seeing it. To load none of the four, set `TAJI_BUNDLED` to an empty value when you start Taji from a terminal. A `TAJI_PLUGINS` plugin has no card controls either: take its directory out and restart.

## Add one

- **From a registry.** A plugin is installed by its consent digest: the sheet's **Install…** shows every line the plugin may reach and installs only what you read, with no relaunch. An update is the registry's higher version, offered as **Update to <version>…**. The registry is a signed directory you name in [`taji.plugins.registry`](../reference/configuration.md#tajipluginsregistry); there is no hosted one, and a released app holds no registry key, so it installs from none. [Publish a plugin](../plugins/publish.md) packs and signs one on a debug build.
- **From a directory.** Start Taji with [`TAJI_PLUGINS`](../reference/configuration.md#taji_plugins) naming a directory of process plugins. It is read at boot, so restart to change it, and it loads only a plugin with a `[process]` table.

## Settings

A plugin's pane keeps its own settings under `plugin.<id>.…` keys in `settings.json`, read with `GET /read/ui/settings` ([`plugin.<id>.…`](../reference/configuration.md#pluginid)). A pane writes only its own plugin's keys.

## What a plugin cannot do

- **Add a data source, brokerage or channel to the app.** Those kinds are compiled into the kernel, so the packaged app has none to add; building one needs a checkout ([Write a compiled-in provider](../plugins/provider.md), [Write a channel](../plugins/channel.md)).
- **Do more than its manifest asks.** A process plugin runs in the OS sandbox with only the grants its manifest names: no key, no network beyond its granted hosts, no orders ([The plugin platform](../architecture/plugins.md)). Where the OS cannot sandbox it, the kernel refuses it and its row says why.

## Your agent

A plugin's verbs and products reach your agent over MCP as soon as it loads: the bridge derives a tool for each named verb and lists the rest in `describe`, and a plugin that is off answers `plugin_disabled` ([the skill](../../agent/skills/taji/SKILL.md)). Your agent cannot install, turn on, turn off or uninstall one: only you can, in the window ([Connect your agent](agent.md)).

## Next

- [Plugins](../plugins/README.md): what a plugin is and how to build one.
- [Publish a plugin](../plugins/publish.md): a registry you sign, the consent digest, update and remove.
- [Configuration](../reference/configuration.md): `TAJI_BUNDLED`, `TAJI_PLUGINS`, `taji.plugins.registry` and a plugin's settings.
