# Sector heatmap

An index's members as a sector heatmap: each tile sized by the member's index weight, grouped by sector and coloured by the day's change.

## What it needs

An index's members, which the SSGA plugin serves for the S&P 500 free and with no key, and a quote for each member to colour its tile.

The Sector heatmap ships with Taji and loads by default, in the pane gallery. A kernel refuses it under `TAJI_PLUGINS`, which holds process plugins only (it has no backend), so to change it, build it from a source checkout, pack its window half with `bun run ui/pack.ts plugins/taji-sectors`, then pack it into a registry you sign and install it from there, which needs a debug kernel ([Publish a plugin](../../docs/plugins/publish.md)).

## Use

| Pane | Draws |
|---|---|
| `taji-sectors.map` (Sector heatmap) | `GET /get/constituents` of the index `plugin.taji-sectors.index` names (default `index:$SPX`), read again each minute while shown: one tile a member, labelled with its symbol and change; a click sets the chart's symbol |

A member with no quote keeps its tile in grey, its change `—`; a member with no sector stated is grouped under `No sector`. The line under the plot names the index, the time of its oldest row, `delayed` where a quote is, and the colour key from −3% to +3%.

`plugin.taji-sectors.index` is a setting of the pane's own, set with `POST /verb/ui/settings/set` and `{"key": "plugin.taji-sectors.index", "value": "index:$SPX"}` ([configuration](../../docs/reference/configuration.md#pluginid)); the pane has no control for it. The one index SSGA serves is the S&P 500; any other that no linked source lists shows the kernel's refusal.

It has no backend: the window half alone, drawn by `Chart` from `@taji/plugin/chart`. Build and check: [AGENTS.md](AGENTS.md); to write more panes, `docs/plugins/pane.md` in the Taji checkout.

## Reads

Its read is [Sector map](../../docs/reference/coverage/panels.md#sector-map-sector-map), `constituents` of the index. Its first paint is the `sector-map` row of [First paint](../../docs/reference/coverage/panels.md#first-paint).

## Open

- Keyless, the first `$SPX` read of a session takes about 100 s (warm 1.2 s, all 502 members quoted, measured 2026-12-03): Yahoo's daily bars are one request a symbol, about 0.19 s each, on the Python worker's one lane.
- Treemap group headers overlap when a group is narrow.
- A tile pick with no chart does nothing and says nothing, and no hint or `SHORTCUTS` row names the tile keys.
- The tip reads "Change pct", and a tiny negative change prints "-0.00%".
- The line under the plot says `as of HH:MM` with no date, `delayed` with no lag, and hides the weights file's date; beside the chart its swatch key takes the row and truncates the index, as-of and delayed part away.
- Not built: one tile an issuer (GOOGL and GOOG as one), a universe menu, an industry level, drill-in, size by market cap, volume or equal, a sector's weighted change on its header (a `constituents` column), a member's sparkline, a legend part in the toolkit, and `treemapResquarify`'s stable layout for sizes that refresh inside a day. On a phone most of 500 tiles are under the 44 px target at 390 px wide: tap-to-focus then tap-to-pick is the way today.
