# GEX

Dealer gamma exposure, and the delta, vanna, charm and vega kin, computed from an option chain's own implied volatility and open interest at the underlying's spot. It serves four products for index and equity underlyings (SPX, SPY, QQQ) and for futures (NQZ26) where a linked provider serves the future's option chain, one row per chain snapshot, sampled every 60 seconds live. A future's options are priced by Black-76.

## What it needs

An option chain with implied volatility and open interest on every contract: Alpaca, TradeStation, Massive, Schwab, Robinhood Agentic, Unusual Whales, or Yahoo Finance with no key.

Databento's and Interactive Brokers' chains carry no open interest, so they draw nothing here; TradeStation's carry it up to 500 contracts a read, so with it as the source of option chains an index or an ETF such as SPY draws nothing and the chart says to pick another. Every provider's cells: [data coverage](../../docs/reference/coverage/data.md).

GEX ships with Taji and loads by default; to change it, build it in its own directory (`cargo build --locked` there) and stage it in a directory `TAJI_PLUGINS` names for a kernel built from a source checkout, as [the GEX recipe](../../docs/cookbook/gex-profile.md) does. The app's package reserves the id, so the app refuses such a copy. Add its layers or scripts from the chart's Indicators list: layers are under the Plugins category, its scripts under `taji-gex`. The catalog marks each "needs a link" until a linked provider serves an option chain with `iv` and `open_interest`.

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

Three chart layers draw them: `GEX levels` (flip solid, the walls, magnet and max pain dashed), `GEX profile` (net by strike in the dock, recoloured by `plugins/taji-gex/ui/profile.wgsl`) and `GEX curve` (net at hypothetical spots in the dock). The profile's shader fades each bar from 45% of its alpha at the zero line to full at its end and mutes the smaller bars; where the window cannot run it, the bars draw in the renderer's colours. `taji plugin check .` writes each layer's shot to `target/check/draw/`, and the shaded profile's `budget` is timed in a 960×600 page ([Draw a chart layer](../../docs/plugins/layer.md)).

Every figure is an estimate. Each product's `model` says how it is computed, and a read serves it with `computed_by` and `estimated`. Dealers are assumed long calls and short puts; a contract with no `iv` or no open interest counts in no column. The chain is every strike of each expiry in the next 60 days, the window Taji's chain reads keep, so later expiries count in no figure. A snapshot is no row with no spot, with open interest stated on less than half its unexpired contracts, or with less than half of that open interest priced: overnight a stock's options may have a few far quotes alone.

A live row priced off a delayed chain feed (Yahoo's, 15 minutes late) is marked: `delayed` true and `delay_s` how late, from the `delay_s` the kernel puts on the chains batch, and its chart layer's legend draws the D with the minutes; so is the row of a first read, off the chain now. A row recomputed from held chain days (`history`, a desk's read) carries null, as does a row recorded before these columns.

History is the snapshots Taji held on each New York day, so it starts from first use: no source sells an earlier chain day yet. A row prices, at its snapshot's spot, the newest row held that day of each contract, so a read of one expiry or of fewer strikes leaves the rest of the chain in it. A live day begins with a read of the chain at every strike, once the strikes near the spot are quoted, and each minute's are priced over it; a row before the day's first such read counts only the strikes read by then, and that read is held as two snapshots, the expiries to 14 days and the rest, so the first of them has a row of its own. Where Taji holds no chain of the symbol that prices (none, or only ones read while its options had too few quotes), a product read through today reads the chain now, from a free source and never by a purchase, and answers its one row, which Taji then holds; one of past days alone, or whose chain only a priced source serves, is refused `409 not_held` until Taji holds one; one whose options carry too few quotes has no row. Where no earlier day prices either, the live product says so on the chart (`shut`) until one does. The kernel records the rows of `levels`, `strikes` and `curve`; `expiries` is computed on each read.

On a desk, each desk keeps its own watch list, at most 8 symbols, in the folder Taji keeps for GEX on that desk (`desk_records`): `POST /verb/desk/<id>/taji-gex/watch {"symbols": ["index:$SPX"]}`. `GET /read/desk/<id>/taji-gex/levels` reads each watched symbol's `levels` row at gamma, every expiry, in dollars at 4%, from its newest held chain day, and the desk's last backfill. It asks `held` first and `scan`s only the days each symbol holds, one scan a run of consecutive held days: a store-only read of a span holding a day the store lacks answers none of that symbol's rows. A refused read of a held day is the symbol's `missing`, and a symbol of no held day is `missing` `409 not_held`: a `taji-gex` product read of it through today reads its chain, and the desk's read answers from that at its next `watch`. GEX names every symbol any desk watches to the recorder (`Cx::record`), which records their chains at each US session close as a watchlist's: Taji keeps that list across restarts while GEX is installed and on, so GEX need not be called again. The desk summary's `taji-gex` key names the watched symbols, desk search finds the desk by them, and a sign change of net gamma between a symbol's two newest held days is told once as a notice (`notices`).

`POST /verb/desk/<id>/taji-gex/backfill {"symbol": "equity:SPY", "from": <UTC seconds>}`, your agent's or the local token's to call and never the window's page's (403 `scope`), is answered 202 and runs on: it quotes, then buys, each weekday's chain from `from` up to the newest day the store holds of the symbol that it does not hold (with none held it is refused `409 fetch_first`), at most 20 days a call, one buy a day, inside its call and under the data budget you set for GEX in Plugins (it starts at $0), stopping at the first refusal. A day counts bought only once the store holds a chain of it after its buy, and the backfill stops `502 not_landed` at a buy after which it holds none: `POST /fetch` buys a chain as of now, so today every backfill stops at its first buy with no day bought, that buy paid at its quote; it shows in Quit's list while it runs, reads back by `scan` the days the store holds once it is done, and keeps its outcome as the desk's `backfill.json`. Both verbs are refused `409 no_records` where Taji keeps no records on this boot (the hello's `records` is false: a stateless or snapshot boot), a desk whose folder an earlier boot made included, or keeps no folder for the desk. What your agent is told: `levels.md`.

## Open

- `GEX profile` scales to its largest strike, so one wall thins every other bar, and its rows touch and merge into one silhouette; there is no price fold by zoom, so a one-tick wall can flicker out. Negative bars are told by side alone, not a hatch.
- `GEX levels`: the axis codes (`AS`, `BD`) and the plot label's trimmed price (`5,000.5` beside the axis's `5,000.50`); at 960x600 the call-wall label is clipped and the `MP` tag sits about 36 points off its line.
- The profile's tip is SVG `<title>`, days-to-expiry labels are `--ink-3`, and a layer tip's `est.`, the only estimate mark, is `--ink-3`; sign shows in three colour pairs.
- `history` prices a held snapshot whose rows state no spot at the spot a `chains` read at its second states, as `check` answers one: the kernel holds a snapshot's own row spot and not the quote spot its live frame carried, and a held read states its page's newest stated spot, so such a row may still differ from the one drawn live.
- `history` reads a New York day's last second (23:59:59 ET) only at its first microsecond, and not that where a page ends in the second before: a `chains` read's `at` reaches `at`'s first microsecond alone, and one reaching the next day's first instant spans that day, which the kernel then requires held (`et_days` in `engine/crates/taji-trading/src/hub/get.rs`), so the fix is the kernel's bound, not the plugin's.
- `oi_date` is always null (`plugins/taji-gex/src/lib.rs`), `net` and its kin state no unit, and a chain row with no `multiplier` is priced at 100.
- A pushed row's `knowable_utc` is its receipt floored to the second, and `taji-gex.expiries` declares no `store`.
- A desk's `taji-gex/levels` is kept by Taji until a watch or backfill on that desk names it changed, or the process exits: a chain day held since does not refresh it, and a sign change it brings is not told until then. Nothing tells the plugin that the recorder stored a chain.

## References

- `plugins/taji-gex/taji-plugin.toml`
