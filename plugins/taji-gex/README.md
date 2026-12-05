# GEX

Dealer gamma exposure, and the delta, vanna, charm and vega kin, computed from an option chain's own implied volatility and open interest at the underlying's spot. It serves four products for index and equity underlyings (SPX, SPY, QQQ), one row per chain snapshot, sampled every 60 seconds live.

## What it needs

An option chain with implied volatility and open interest on every contract: Alpaca, TradeStation, Massive, Interactive Brokers, Schwab, Robinhood Agentic, or Yahoo Finance with no key.

Databento's chains carry no open interest, so they draw nothing here. Every provider's cells: [data coverage](../../docs/reference/coverage/data.md).

GEX ships with Taji and loads by default; to change it, build it in its own directory (`cargo build --locked` there) and stage it in a directory `TAJI_PLUGINS` names, as [the GEX recipe](../../docs/cookbook/gex-profile.md) does. Add its layers or scripts from the chart's Indicators list: layers are under the Plugins category, its scripts under `taji-gex`. The catalog marks each "needs a link" until a linked provider serves an option chain with `iv` and `open_interest`.

## Use

| Product | One row is |
|---|---|
| `taji-gex.levels` | spot, net, calls, puts, same-day, above and below spot, flip, call and put walls, magnet, max pain |
| `taji-gex.strikes` | net, calls and puts by strike, and net by days to expiry (`d0` to `d121`), the strikes within `window_pct` of spot |
| `taji-gex.curve` | net exposure at hypothetical spots within `window_pct`, in 0.25% steps |
| `taji-gex.expiries` | net, calls and puts by expiry |

Words, on all four: `lens` (`gamma`, `delta`, `vanna`, `charm`, `vega`, `iv_oi`, `oi`), `expiries` (`all`, `0dte`, `week`, `month`, `front`, `to_friday`, `to_next_friday`, `to_opex`, `to_next_opex`, `to_q_opex`), `units` (`usd`, `underlying`) and `rate_pct`; `strikes` and `curve` add `window_pct`.

```
GET /get/taji-gex.levels?symbols=index:$SPX&lens=gamma
```

Two script indicators read them, each taking `lens`, `expiries` and `units`; the catalog shows their source:

- `gex_net`: `levels`' net as a plot with a line at 0, and a card of the regime, net, same-day, calls, puts, magnet, flip, and above and below spot.
- `gex_expiries`: `expiries`' net as bars, one per expiry with its days to go.

Three chart layers draw them: `GEX levels` (flip solid, the walls, magnet and max pain dashed), `GEX profile` (net by strike in the dock, recoloured by `plugins/taji-gex/ui/profile.wgsl`) and `GEX curve` (net at hypothetical spots in the dock). The profile's shader fades each bar from 45% of its alpha at the zero line to full at its end and mutes the smaller bars; where the window cannot run it, the bars draw in the renderer's colours. `golden/` holds each layer's capture: `taji plugin check . --bless` rewrites it, and the shaded profile's `budget` is timed in a 960×600 page ([Draw a chart layer](../../docs/plugins/layer.md)).

Every figure is an estimate. Each product's `model` says how it is computed, and a read serves it with `computed_by` and `estimated`. Dealers are assumed long calls and short puts; a contract with no `iv` or no open interest counts in no column, and a snapshot with no spot or no priced contract is no row.

History is the snapshots Taji held on each New York day, so it starts from first use. The kernel records the rows of `levels`, `strikes` and `curve`; `expiries` is computed on each read.

## Open

- `GEX profile` scales to its largest strike, so one wall thins every other bar, and its rows touch and merge into one silhouette; there is no price fold by zoom, so a one-tick wall can flicker out. Negative bars are told by side alone, not a hatch.
- `GEX levels`: the axis codes (`AS`, `BD`) and the plot label's trimmed price (`5,000.5` beside the axis's `5,000.50`); at 960x600 the call-wall label is clipped and the `MP` tag sits about 36 points off its line.
- The profile's tip is SVG `<title>`, days-to-expiry labels are `--ink-3`, and a layer tip's `est.`, the only estimate mark, is `--ink-3`; sign shows in three colour pairs.
- `history` prices a held snapshot whose rows state no spot at the spot a `chains` read at its second states, as `check` answers one: the kernel holds a snapshot's own row spot and not the quote spot its live frame carried, and a held read states its page's newest stated spot, so such a row may still differ from the one drawn live.
- `history` reads a New York day's last second (23:59:59 ET) only at its first microsecond, and not that where a page ends in the second before: a `chains` read's `at` reaches `at`'s first microsecond alone, and one reaching the next day's first instant spans that day, which the kernel then requires held (`et_days` in `engine/crates/taji-trading/src/hub/get.rs`), so the fix is the kernel's bound, not the plugin's.
- `oi_date` is always null (`plugins/taji-gex/src/lib.rs`), `net` and its kin state no unit, and a chain row with no `multiplier` is priced at 100.
- A pushed row's `knowable_utc` is its receipt floored to the second, and `taji-gex.expiries` declares no `store`.

## References

- `plugins/taji-gex/taji-plugin.toml`
