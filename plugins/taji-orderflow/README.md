# Order flow

A symbol's live book and tape as a liquidity heatmap, heatmaps of each price's largest order and how long its oldest has rested, trade bubbles, best bid and ask lines, traded volume by side at the plot's foot, a footprint on the chart's bars with its statistics at the plot's foot, a volume profile and the latest book at the chart's right edge, absorption, sweeps and large trades marked on the tape, five studies read from the resting book (imbalance, outside liquidity, walls, large lots and level strength), a book summed across crypto venues, and seven scripts: cumulative delta, absorption, sweeps, large trades, volume imbalance, the session's VPOC and a bar's delta. It serves seventeen products from the `depth` and `trades` Taji already streams for equity, future and crypto items, stored once a binding streams the item, except the heatmap's `depth`, whose history is the kernel's recorded book.

## What it needs

A live order book (TradeStation, Interactive Brokers, Schwab, Robinhood Agentic; Alpaca, Coinbase, Kraken and Bitstamp for crypto, with no key) for Liquidity, Best bid and ask, Book and the [studies from the book](#studies-from-the-book), and live trades (Alpaca, TradeStation, Massive, Interactive Brokers; Coinbase, Kraken and Bitstamp for crypto) for Prints, Volume, the cumulative delta and Level strength. Largest order, Resting time and Icebergs ask for a book built order by order, and Taji routes them past any provider that builds none: Bitstamp for crypto, with no key. A future's by-order book (Databento) is built but not yet routed; it turns on once its live read is measured, and until then these three layers draw nothing on futures from a live link. `taji plugin dev` plays the fixture's order events as a by-order book, so the three layers draw on the fixture's `future:ESZ26`.

| Data | Stocks | Futures | Crypto |
|---|---|---|---|
| Live order book (`depth`) | TradeStation, Interactive Brokers, Schwab, Robinhood Agentic | TradeStation, Interactive Brokers | Alpaca, Coinbase, Kraken, Bitstamp (by order), Interactive Brokers |
| Live trades (`trades`) | Alpaca, TradeStation, Massive, Interactive Brokers | TradeStation, Massive, Interactive Brokers | Alpaca, Coinbase, Kraken, Bitstamp, Massive, Interactive Brokers |

Databento serves both as history read per request. Yahoo Finance's free stream is not a tape (a frame is not a print), so it feeds neither. Every provider's cells: [data coverage](../../docs/reference/coverage/data.md).

Order flow ships with Taji and loads by default; to change it, build it in its own directory (`cargo build --locked` there) and stage it, with its `taji-plugin.toml`, `SKILL.md` and `indicators/`, in a directory `TAJI_PLUGINS` names for a kernel built from a source checkout, the way [the GEX recipe](../../docs/cookbook/gex-profile.md) stages GEX. The app's package reserves the id, so the app refuses such a copy. Add its layers or its scripts (`cvd`, `absorption`, `sweeps`, `large_trades`, `volume_imbalance`, `vpoc`, `bar_delta`) from the chart's Indicators list: layers are under the Plugins category, scripts under `taji-orderflow`. The catalog marks each "needs a link" until a linked provider serves the order book or trades it reads.

## Use

| Product | One row is |
|---|---|
| `taji-orderflow.depth` | a column of the book, a second wide by default: `step`, `price` and `value` (the second's peak resting size at each price; where a pulled level and a live one share a price, the larger of the two), `bid` and `ask` (the best at the second's close, null where the book has no side), `levels` and `venues` where the book states them, and `missing` on a [composite book](#composite-book), which the word `composite` asks for; stamped at the start of the span it sums, and `feed`, the book's state where it is not live: `behind` (its newest frame is over 2 s behind its vendor's stamp), `stale` or `lost`. The word `band` (default 200, 1 to 1,000) keeps that many price levels a side, nearest the touch first; the word `span_ms` (default 1,000, 100 to 3,600,000) is the column's width, and the chart asks 0.1, 0.2 or 0.5 s columns when zoomed in; the word `row` (default 0, one tick) is the least price a row spans: the book is folded onto rows of whole ticks at least that wide, 1,000 ticks at most, and the chart asks two pixels of its price axis. History is read off the kernel's book tape at the width asked: not stored by the plugin, it survives a restart, and a span the kernel did not record has no column, which the chart hatches. Where the book states fewer levels than it held, a level that left a full side's window stays in the column at its last size until the book restates it, crosses it, 10 min pass or the feed is lost |
| `taji-orderflow.largest` | a second's column of the book as on `depth`, `value` the largest single order resting at each price; `band` and `feed` as on `depth`; needs a by-order book (Bitstamp crypto) |
| `taji-orderflow.resting` | a second's column of the book as on `depth`, `value` the seconds the price's oldest order has rested at the second's close, counted from when Taji first saw the order (a snapshot's orders from the snapshot, so a redial restarts them); `band` and `feed` as on `depth`; needs a by-order book (Bitstamp crypto) |
| `taji-orderflow.prints` | a print: `price`, `size` and `side` |
| `taji-orderflow.icebergs` | a second and price where an order's size was shown again after its fills exhausted it: `price` and `size`, the size refilled there; needs a by-order book (Bitstamp crypto) |
| `taji-orderflow.delta` | a second with prints: `buy`, `sell` and `unknown` sizes, `delta` (`buy - sell`) and `gap`, the rows the feed dropped, `span_ms` 1,000; stamped at the second. Read with `every` or `timeframe`, each column is summed over the slice and `span_ms` is its width |
| `taji-orderflow.bbo` | the best `bid` and `ask` at a second's close |
| `taji-orderflow.book` | the resting book at a second's close, `price`, `value` (bids positive and asks negative) and `size`, the resting size unsigned; `band` bands it as on `depth` |
| `taji-orderflow.footprint` | a second's traded size at each `price`: `value`, and its `buy`, `sell` and `unknown` parts, and `gap`. Read with `every`, `timeframe` (intraday) or `grid` (`session` or `range`), the kernel sums the seconds into each slice and fills the slice's figures, below |
| `taji-orderflow.absorption` | a price that held while one side traded into it over `window_s` (5 s) past the threshold: `price`, `size`, `side` (1 buyers absorbed sellers, -1 sellers absorbed buyers) and `threshold` |
| `taji-orderflow.sweeps` | a run of at least `prices` (3) rising or falling prices inside `window_s` (1 s) past the threshold: `from_price`, `price`, `size`, `side`, `prices` and `threshold` |
| `taji-orderflow.large` | a same-side burst of fills at most `gap_ms` (1) apart, read as one aggressor's order, past the threshold: `price` (its last), `size` (the sum), `side`, `prints` and `threshold` |

A study's threshold is `min_volume` where it is above 0, else the mean plus `sd_mult` population standard deviations of its samples over the last `sd_minutes`, which marks nothing before it holds 30 samples.

**Footprint figures.** `footprint` declares `figures = "footprint"`, so on a folded read the kernel fills its figure columns from the slice's summed rows, under four words ([the manifest reference](../../docs/plugins/manifest.md#figures) lists them and their bounds). Each rule is Taji's own:

- **Row** (`row`, default 0): prices are merged into rows of `row` in price, each labelled by its low edge. A `row` above 0 is snapped to a whole number of the item's ticks (the tick at the slice's lowest price), at least one; at 0 the row is the tick, else, with no tick known (a coin, a forex pair), the smallest gap between two traded prices. Where that makes over 1,000 rows over the slice's range, the row widens to the least 1, 2 or 5 × 10ⁿ ticks that makes no more. The row used is served as `row`.
- **POC**: the row with the most `value`, the lowest on a tie.
- **Value area** (`val`, `vah`): from the POC, the larger neighbouring row is added (equal: the nearer, then the one above) while the area holds at most 70% of the volume; the first that would pass 70% ends it.
- **Imbalance** (`imbalance`, default 3; `imbalance_min`, default 0): a buy imbalance at a row where its `buy` is at least `imbalance` times the `sell` one row below, a sell imbalance where its `sell` is at least `imbalance` times the `buy` one row above, the size above 0 and at least `imbalance_min`; at 0 that floor is the slice's mean cell, `Σ(buy + sell) / (2 × rows)`. A diagonal row outside the slice's traded range is not compared; one inside it with no trade is 0.
- **Stacks** (`stack`, default 3): a run of at least `stack` adjacent rows flagged on one side; `stack_buy` and `stack_sell` hold the run's length at each of its rows, `stacks_buy` and `stacks_sell` count the runs.
- **Delta**: `delta` is Σ `buy` − Σ `sell` and `delta_at` each row's `buy - sell`; `max_delta` and `min_delta` are the running delta's largest and smallest after each second, from 0, so never under or over 0. Unknown-side size is in `value` and `volume`, in no delta or imbalance.

```
GET /get/taji-orderflow.delta?symbols=future:ESZ26
```

Nineteen chart layers draw them:

- `Liquidity` (`taji.heatmap`, behind the bars): `depth`.
- `Largest order` (`taji.heatmap`, behind the bars): `largest`.
- `Resting time` (`taji.heatmap`, behind the bars): `resting`.
- `Prints` (`taji.bubbles`): `prints`.
- `Icebergs` (`taji.bubbles`): `icebergs`.
- `Absorption` (`taji.bubbles`, each mark's size labelled): `absorption`.
- `Sweeps` (`taji.bubbles`, each mark's size labelled, a segment over the prices it took): `sweeps`.
- `Large trades` (`taji.bubbles`, each mark's size labelled): `large`.
- `Best bid and ask` (`taji.levels`): `bbo`.
- `Volume` (`taji.columns`, in the volume band's strip, where the candles' volume columns yield to it): `delta`'s `buy`, `sell` and `unknown` stacked, a column per heatmap column.
- `Footprint` (`taji.footprint`, under the candles, which narrow to a thin body): `footprint` on the chart's bars, intraday only; its numbers print at one size, in the longest of `1.07K`, `1.1K`, `1K` that fits, or none where one does not fit. `mode` shows sell and buy apart (`split`), their difference (`delta`), their sum (`total`) or a bar a row (`profile`); `poc` outlines the POC row, `value_area` marks the value area just inside the bar's left edge, and `imbalances` fills each imbalance at full strength over cells otherwise shaded faintly and joins a stack's rows. While `row` is 0 the rows follow the zoom, each at least 12 px tall.
- `Footprint statistics` (`taji.stats`, in the volume band's strip): `footprint` on the chart's bars, a row each for the bar's delta and its volume, and the running delta's extremes where `columns` adds `max_delta` and `min_delta`; every row filled by its size, delta by its sign (`signed`), a band 16 px a named row (two rows, 32 px; four with `max_delta` and `min_delta`, 64 px), each row named in the price gutter and the legend (`names`), its band freed where it draws nothing.
- `Book imbalance` (`taji.columns`, at the plot's foot): `book_imbalance`'s `bid` and `ask` stacked.
- `Outside liquidity` (`taji.columns`, at the plot's foot): `book_outside`'s `bid_outside` and `ask_outside` stacked.
- `Liquidity walls` (`taji.marks`): `book_walls`, a dot at each wall's price, and the size added or pulled at its price.
- `Large lots` (`taji.marks`): `book_lots`, a dot and the size at each side's largest tracked lot.
- `Level strength` (`taji.marks`): `book_strength`, a dot and the refilled size at each side's price.
- `Volume profile` (`taji.volume_profile`, in the dock): `footprint` folded over the session at the view's right edge (`range` `session`, `grid=session`) or over the view (`view`, `grid=range`), a bar a row split by side (`sides`), each row's size printed (`labels`), the POC row in the accent colour and rows outside the value area fainter (`opacity` inside it).
- `Book` (`taji.profile`, in the dock, each level's `size` printed by the axis, on short rows the largest levels'): `book`. No other layer draws under the dock: the heat, the best bid and ask lines and the bubbles end at its left edge, and its figures draw over the last-price dash.

Each heatmap layer's settings hold `ramp`, `scale`, `upper_percentile` (96, 80 to 100) and `lower_percentile` (15, 0 to 80). `⌥ ⇧ ↑` brightens the focused chart's heatmap by lowering its `upper_percentile` 2; `⌥ ⇧ ↓` dims it by raising it 2.

`taji plugin check .` writes each layer's shot to `target/check/draw/` for you to look at.

The `cvd` script is the running sum of `delta` rows per bar, reset at each session's first bar. It plots `cvd` and takes the `session` input.

Each script below is an operand an alert can watch (`of: {indicator: {name, params: {}, plot}}`), read at the chart's interval:

- `absorption`, `sweeps`, `large_trades`: the bar's marks of that study summed by side; plots `buyers` and `sellers` (`absorption` buyers absorbed sellers, `sweeps` buyers swept the asks, `large_trades` buy-side bursts).
- `volume_imbalance`: `(buy − sell) / (buy + sell)` over the last `length` bars of `delta` rows (default 20); plots `imbalance`, na with no volume.
- `vpoc`: the session's busiest traded price off the footprint's base rows, the lowest on a tie; plots `vpoc` over the chart and takes the `session` input.
- `bar_delta`: the bar's `delta` rows summed; plots `delta` and `volume` (buy plus sell).

**The side is an estimate where the feed does not state it.** A print's `side` is the kernel's (`trades.side`): the venue's where it states one, else the quote standing at it, else the tick rule, and `0` where none decides; a print can be inferred, so `side`, `buy`, `sell`, `unknown` and `delta` stay marked `estimated`.

**Limits:**

- A heatmap's legend note leads with the feed where it is not live (`Feed behind`, `Stale`, `Feed lost`). A column's `feed` is the book's state at its close; a kept level keeps its size, never marked in the draw.
- A book states N levels a side (`levels`: 20 on the fixture's ES-like book); prices outside them draw as outside the book, never as empty.
- The newest second's `delta` lands a grace (250 ms) after the second closes, so a quiet tape does not hold it back. A print that reaches the plugin later than that, for a second already closed, is not folded into the live row; a history read of that second has it.
- A print with no size is no row and no part of `delta`. Rows the feed dropped count in `gap` of the next row of a second with a sized print.
- `prints`, `delta` and `footprint` reach a day back (`reach_s`) from the live venue's trade history (Coinbase and Kraken today), read in 5-minute pieces newest first, so a fresh chart fills as they land. `delta` and `footprint` rows name their `tape` (the provider whose prints they count) and say `sampled` where that tape is a sample (Robinhood's equities), which the legend shows.

Try it with `taji plugin dev . --headless`, which plays `fixtures/` live, and `taji plugin check .`, which also holds the feed-gap line `fixtures/trades.jsonl` states. [Build a feature plugin](../../docs/plugins/feature.md) says how both read.

### Composite book

The word `composite` on `depth` (off by default, crypto alone) sums one book from every linked venue. Turn it on in the Liquidity layer's settings, or read it:

```
GET /get/taji-orderflow.depth?symbols=crypto:BTC/USD&composite=1
```

**Which books join.** Every provider Taji routes the item's live `depth` to, each asked for alone and never delayed. A provider that does not list the item, is off or refuses is left out; one that joins alone is still a composite. Only crypto composes: a crypto provider's book is its own venue's, while two providers of one stock or future book carry the same venues, and their sum would count a level twice.

**The sum.** Sizes resting on the same side at the same price add. No price is converted or offset, and a composite frames at most once each 100 ms. **A crossed composite stays crossed:** a bid on one venue at or over an ask on another is two true rows, so a column's `bid` and `ask` can cross, and they are drawn as served.

**Venues that drop out.** `venues` names the venues in a column and `missing` the joined ones that are not (the legend says `without <venue>`). A venue is missing until it has sent a book, and while its feed is lost, it is shut or it has ended. A stale venue stays in, and the column's `feed` is the worst any of its rows carries. While every held book is lost they are all still drawn, with `feed` `lost`. When every venue's book has ended the composite ends, and a venue that ended alone rejoins only when the composite is asked again.

**Nothing trades on a composite.** An order goes to one account at one venue, while most of a composite level rests elsewhere and its best bid and ask belong to no venue. The [Ladder](../ladder/README.md) never reads one. Its readers are the Liquidity layer, plugins and your agent. A composite column has no `levels` and keeps no level that left a venue's window, and `bbo`, `book`, the studies below and the by-order products do not take the word.

### Studies from the book

Five figures read from the resting book, each a row a second stamped at the second's start (`span_ms` 1,000), stored like the other products. Every number column is an operand an alert can watch with no script. Each study reads one provider's book, as Taji routes it. All five are Taji's own rules.

```
GET /get/taji-orderflow.book_walls?symbols=crypto:BTC/USD
```

Shared rules:

- While the book is stale or lost, the second's row is there and every figure in it is null. A feed that is only behind still computes.
- The outlier size of a side, for walls and lots, is the mean plus `sd_mult` population standard deviations of the sizes of its levels in the read's `band`; there is none under 10 levels or at 0. `min_volume` above 0 replaces it.

**Book imbalance** (`book_imbalance`): `bid` and `ask`, the summed sizes of the best `band` price levels a side (10) at the second's close, unweighted, and `imbalance` = (`bid` - `ask`) / (`bid` + `ask`), from -1 to 1, null where both are 0. No view range or distance weight enters, so an alert and every chart read one value.

**Outside liquidity** (`book_outside`): with the mid the mean of the best bid and ask, `bid_outside` is the size bid under mid × (1 - `range_pct`/100) and `ask_outside` the size asked over mid × (1 + `range_pct`/100) (`range_pct` 1). The book is read on rows of `row_ticks` ticks (100), 1,000 rows a side; `bid_reach` and `ask_reach` are the furthest prices read. Null where a side is empty. *What it misses:* size beyond the reach.

**Liquidity walls** (`book_walls`), on a 1-tick grid, `band` levels a side (200):

- A side's wall (`bid`, `bid_size`; `ask`, `ask_size`) is its largest level at or over the outlier size, the nearest the touch on a tie.
- Added (`bid_added_at`, `bid_added`, and the ask's) is the price whose size rose most against `window_s` seconds ago (5), where the rise reaches the outlier size now.
- Pulled (`bid_pulled_at`, `bid_pulled`, and the ask's) is the price whose size fell most, where the fall reaches the outlier size of that earlier second. A price no longer in the side's `band` counts as 0.
- Each event is reported in one row. Where there is none the size is 0 and the price null.

*What it misses:* a fall is a cancel or a fill, and a book by level does not tell them apart.

**Large lots** (`book_lots`): a book by level names no order, so a lot is a jump in one level's size. The book is read on a 1-tick grid, `band` levels a side (200), ten frames a second.

- A lot is placed where a price's size rises by at least the outlier size between two frames. A later jump at a tracked price adds to it.
- It is gone when the price's size falls under its size at placement minus half the lot, or the price leaves the `band`.
- Each second's row holds each side's largest tracked lot (`bid`, `bid_lot`, `bid_age_s`, and the ask's) and the counts tracked (`bid_lots`, `ask_lots`).

*What it misses:* orders landing on one price inside 100 ms are one lot; an order spread over prices or frames is none; a lot leaves by cancel or fill alike. Where a provider sends orders one by one, `largest` is the exact figure.

**Level strength** (`book_strength`): size that traded at a price without the shown size falling as much. It reads the book on a 1-tick grid, `band` levels a side (50), and the item's trades; a print of unknown side is left out.

- For each second and price, `traded` is that second's prints there (bids take seller-initiated prints, asks buyer-initiated), `fell` is the size at the second's open less at its close, never under 0, and `refilled` is `traded` - `fell`, never under 0.
- A side's figure is its price of largest `refilled` (`bid`, `bid_traded`, `bid_refilled`, and the ask's), where it reaches the threshold: `min_volume` above 0, else the mean plus `sd_mult` (2) population standard deviations of each second's largest `refilled` a side over `sd_minutes` (10), from 30 samples. Under it the sizes are 0 and the price null.
- A second is computed when the next one's frame arrives, so rows trail by one second.

*What it misses:* refilled size is an iceberg's refill or new orders arriving, alike. The book and the tape are each routed on their own and may be different venues', in which case the figure is wrong and nothing marks it.

## Open

- A bubble's tooltip states its group's largest row, not the group's sum (a served figure, [0001](../../docs/decisions/0001-kernel-computes.md)): a group is an 8 px box of time and price set by the zoom, which no served column states, so serving the sum needs a price-step word on the `marks` fold.
- A user contrast control for the bubbles' sizes and the size keys: `min_size`, `size_ref`, `lower` and `upper` as `style` rows in `plugins/taji-orderflow/taji-plugin.toml`; the renderers already read them, and `min_size` has no absent default, so a row changes what draws.
- The heatmap with bubbles misses the pan budget under 20 prints a second, and that case is ungated.

## References

- `plugins/taji-orderflow/taji-plugin.toml`
- `plugins/taji-orderflow/AGENTS.md`
