# Draw the largest order and the resting time at every price

The Order flow plugin's two by-order heatmaps colour each price behind the candles by its largest single resting order, Largest order, or by how long its oldest order has rested, Resting time; you draw each alone from the plugin's recorded sample and read the same rows over the wire.

You need Taji [installed](../guide/app.md) or [built from source](../guide/install.md), and `git`. Both layers read a book built order by order: live, Taji routes them to Bitstamp for crypto, with no key, but a capture keeps keyless sources off so it repeats, so `taji plugin dev` plays the plugin's own recording, `plugins/taji-orderflow/fixtures/`, as if it were live, its order events as a by-order book; the examples' `dev` files have the capture do the same:

```sh tab={"label":"macOS"}
# macOS, the installed app
git clone --depth 1 https://github.com/TajiAI/Taji.git taji-src
cp -R /Applications/Taji.app/Contents/Resources/plugins/taji-orderflow taji-orderflow
cp -R taji-src/plugins/taji-orderflow/fixtures taji-orderflow/
/Applications/Taji.app/Contents/Resources/bin/taji plugin dev taji-orderflow
```

```sh tab={"label":"Linux"}
# Linux, the installed app
git clone --depth 1 https://github.com/TajiAI/Taji.git taji-src
cp -R /opt/Taji/resources/plugins/taji-orderflow taji-orderflow
cp -R taji-src/plugins/taji-orderflow/fixtures taji-orderflow/
taji plugin dev taji-orderflow
```

```sh tab={"label":"Windows"}
# Windows (Git Bash), the installed app
git clone --depth 1 https://github.com/TajiAI/Taji.git taji-src
cp -R "$LOCALAPPDATA/Programs/Taji/resources/plugins/taji-orderflow" taji-orderflow
cp -R taji-src/plugins/taji-orderflow/fixtures taji-orderflow/
"$LOCALAPPDATA/Programs/Taji/resources/bin/taji.exe" plugin dev taji-orderflow
```

```sh tab={"label":"Source build"}
# A source build, at the repository root
(cd plugins/taji-orderflow && cargo build)
target/debug/taji plugin dev plugins/taji-orderflow
```

The app ships the plugin with its program built, so `plugin dev` runs that copy as it stands; the recording comes from the clone, since the app does not ship it. `plugin dev` writes its throwaway kernel under the copy's `target/dev/`.

The recording, ten minutes of an ES-like book and tape for `future:ESZ26` around 5,000, is the one [Draw an order-flow heatmap](orderflow-heatmap.md) plays and reads: two bids at 4,998.50, a 1,500-contract order and a 500-lot iceberg, hold while sellers hit them, and a 2,000-contract ask at 5,002.00 is pulled before price reaches it. It is not live data, and its prices are not the market's.

`plugin dev` opens a desk with chart 1 on `future:ESZ26`'s 1-minute candles and the plugin's nineteen layers and seven scripts bound. `calls.json` then moves the chart to 10-second candles, reads one second of the `largest` product, waits for 10:32 to 10:39 to play, takes every binding but Largest order, Best bid and ask, Volume, Book and Cumulative delta off the chart and frames those seven minutes. The recording plays at real speed, so the capture takes about 12 minutes:

```json file="examples/orderflow-orders/calls.json" title="calls.json"
[
  {"method": "POST", "route": "/verb/desk/{desk}/chart/set_timeframe", "body": {"timeframe": "10s"}},
  {"name": "largest", "at": "{pin+235}", "method": "GET", "route": "/get/taji-orderflow.largest?symbols=future:ESZ26&from={pin+230}&to={pin+231}", "until": "length >= 1"},
  {"at": "{pin+663}", "method": "GET", "route": "/get/taji-orderflow.largest?symbols=future:ESZ26&from={pin+120}&to={pin+540}", "until": "length >= 420"},
  {"name": "bound", "method": "GET", "route": "/read/desk/{desk}/chart/indicators"},
  {"method": "POST", "route": "/verb/desk/{desk}/chart/remove_indicator", "body": {"id": "{bound.[] | select(.definition.id == \"taji-orderflow.liquidity\") | .id}"}},
  {"method": "POST", "route": "/verb/desk/{desk}/chart/remove_indicator", "body": {"id": "{bound.[] | select(.definition.id == \"taji-orderflow.resting\") | .id}"}},
  {"method": "POST", "route": "/verb/desk/{desk}/chart/remove_indicator", "body": {"id": "{bound.[] | select(.definition.id == \"taji-orderflow.footprint\") | .id}"}},
  {"method": "POST", "route": "/verb/desk/{desk}/chart/remove_indicator", "body": {"id": "{bound.[] | select(.definition.id == \"taji-orderflow.stats\") | .id}"}},
  {"method": "POST", "route": "/verb/desk/{desk}/chart/remove_indicator", "body": {"id": "{bound.[] | select(.definition.id == \"taji-orderflow.profile\") | .id}"}},
  {"method": "POST", "route": "/verb/desk/{desk}/chart/remove_indicator", "body": {"id": "{bound.[] | select(.definition.id == \"taji-orderflow.prints\") | .id}"}},
  {"method": "POST", "route": "/verb/desk/{desk}/chart/remove_indicator", "body": {"id": "{bound.[] | select(.definition.id == \"taji-orderflow.icebergs\") | .id}"}},
  {"method": "POST", "route": "/verb/desk/{desk}/chart/remove_indicator", "body": {"id": "{bound.[] | select(.definition.id == \"taji-orderflow.absorption\") | .id}"}},
  {"method": "POST", "route": "/verb/desk/{desk}/chart/remove_indicator", "body": {"id": "{bound.[] | select(.definition.id == \"taji-orderflow.sweeps\") | .id}"}},
  {"method": "POST", "route": "/verb/desk/{desk}/chart/remove_indicator", "body": {"id": "{bound.[] | select(.definition.id == \"taji-orderflow.large\") | .id}"}},
  {"method": "POST", "route": "/verb/desk/{desk}/chart/remove_indicator", "body": {"id": "{bound.[] | select(.definition.id == \"taji-orderflow.book_imbalance\") | .id}"}},
  {"method": "POST", "route": "/verb/desk/{desk}/chart/remove_indicator", "body": {"id": "{bound.[] | select(.definition.id == \"taji-orderflow.book_outside\") | .id}"}},
  {"method": "POST", "route": "/verb/desk/{desk}/chart/remove_indicator", "body": {"id": "{bound.[] | select(.definition.id == \"taji-orderflow.book_walls\") | .id}"}},
  {"method": "POST", "route": "/verb/desk/{desk}/chart/remove_indicator", "body": {"id": "{bound.[] | select(.definition.id == \"taji-orderflow.book_lots\") | .id}"}},
  {"method": "POST", "route": "/verb/desk/{desk}/chart/remove_indicator", "body": {"id": "{bound.[] | select(.definition.id == \"taji-orderflow.book_strength\") | .id}"}},
  {"method": "POST", "route": "/verb/desk/{desk}/chart/remove_indicator", "body": {"id": "{bound.[] | select(.definition.id == \"absorption\") | .id}"}},
  {"method": "POST", "route": "/verb/desk/{desk}/chart/remove_indicator", "body": {"id": "{bound.[] | select(.definition.id == \"sweeps\") | .id}"}},
  {"method": "POST", "route": "/verb/desk/{desk}/chart/remove_indicator", "body": {"id": "{bound.[] | select(.definition.id == \"large_trades\") | .id}"}},
  {"method": "POST", "route": "/verb/desk/{desk}/chart/remove_indicator", "body": {"id": "{bound.[] | select(.definition.id == \"volume_imbalance\") | .id}"}},
  {"method": "POST", "route": "/verb/desk/{desk}/chart/remove_indicator", "body": {"id": "{bound.[] | select(.definition.id == \"bar_delta\") | .id}"}},
  {"method": "POST", "route": "/verb/desk/{desk}/chart/remove_indicator", "body": {"id": "{bound.[] | select(.definition.id == \"vpoc\") | .id}"}},
  {"method": "POST", "route": "/verb/desk/{desk}/chart/set_visible_range", "body": {"from": "{pin+120}", "to": "{pin+540}"}, "shot": true}
]
```

![The replayed ESZ26 10-second chart from 10:32 to 10:39 New York: the Largest order heatmap behind thin candles, its legend scaled 23 to 742, mostly dark and mid-blue rows with scattered orange and yellow cells, stopping near 10:38 where the Book's strip begins; two white rows cross it, the ask at 5,002.00 from the left edge to near 10:35:30 and the bid at 4,998.50 to the heatmap's end; the best bid and ask as two stepped lines that sit on the bid row from 10:33 to 10:34, climb through 5,002.00 to about 5,003.25 near 10:37 and ease back, tagged BD 5,000.00 and AS 5,000.25 on the price axis; the resting book as bars at the right edge, asks pink above bids teal, 2K printed at the ask and at the bid; each second's traded volume along the price pane's foot; and a Cumulative delta pane below that falls to its low just after 10:34 and recovers part by 10:37](examples/orderflow-orders/shot.png)

1. **`set_timeframe`** moves chart 1 to 10-second candles, as in [the heatmap](orderflow-heatmap.md).
2. **`largest`** reads `GET /get/taji-orderflow.largest` from `{pin+230}` to `{pin+231}`: the column of 10:33:50 New York, one second of the book, each price's largest resting order. `{pin}` is the capture's pinned clock, 10:30 New York on 2026-12-04, and the recording's loop starts on it. `"at": "{pin+235}"` waits until that second has closed, and `until` repeats the read until its row is there.
3. **`"at": "{pin+663}"`** reads 10:32 to 10:39, 420 seconds, at 10:41:03; `until` holds the capture until all 420 columns are there. Its answer is no output.
4. **`bound`** reads the chart's bindings, `GET /read/desk/{desk}/chart/indicators`, from which each `remove_indicator` takes an id.
5. **`remove_indicator`**, twenty-one times, as [the heatmap's](orderflow-heatmap.md) does. Liquidity and Resting time go because the three heatmaps share the space behind the candles and paint over one another. Footprint prints traded size in every cell and Footprint statistics goes with it; Volume profile docks where Book draws. Prints, Icebergs, Absorption, Sweeps and Large trades draw bubbles over the cells this picture is about, the five studies from the book draw marks and columns over them, and Session VPOC a line. The scripts but `cvd` each open a pane under the chart. Best bid and ask, Volume, Book and Cumulative delta stay.
6. **`set_visible_range`** frames 10:32 to 10:39, and `shot` photographs the chart after it.

Read the picture from left to right:

- **One order is the bid wall**, 10:32 to 10:38: the white row at 4,998.50, above the scale's 742 top, is the 1,500-contract order, and it stays white while price sits on it from 10:33 to 10:34 and Cumulative delta falls.
- **One order is the ask wall**, until about 10:35:30: the white row at 5,002.00 ends while the best ask is still under it, and price climbs through 5,002.00 after.
- **The rest is small**: the other rows stay blue, with an orange or yellow cell where one order of a few hundred rests, as the 595 at 5,000.75 in the read below.

The second read at 10:33:50:

```json file="examples/orderflow-orders/largest.json"
[
  {
    "ts_utc": 1796398430,
    "ts_ms": 1796398430000,
    "span_ms": 1000,
    "step": 0.25,
    "price": [
      4993.75,
      4994,
      4994.25,
      4994.5,
      4994.75,
      4995,
      4995.25,
      4995.5,
      4995.75,
      4996,
      4996.25,
      4996.5,
      4996.75,
      4997,
      4997.25,
      4997.5,
      4997.75,
      4998,
      4998.25,
      4998.5,
      4998.75,
      4999,
      4999.25,
      4999.5,
      4999.75,
      5000,
      5000.25,
      5000.5,
      5000.75,
      5001,
      5001.25,
      5001.5,
      5001.75,
      5002,
      5002.25,
      5002.5,
      5002.75,
      5003,
      5003.25,
      5003.5
    ],
    "value": [
      210.0,
      19.0,
      39.0,
      68.0,
      41.0,
      93.0,
      13.0,
      32.0,
      61.0,
      20.0,
      34.0,
      207.0,
      46.0,
      50.0,
      31.0,
      130.0,
      9.0,
      42.0,
      13.0,
      1500.0,
      8.0,
      56.0,
      48.0,
      15.0,
      70.0,
      207.0,
      11.0,
      42.0,
      595.0,
      59.0,
      28.0,
      29.0,
      57.0,
      2000.0,
      63.0,
      29.0,
      35.0,
      367.0,
      343.0,
      79.0
    ],
    "levels": null,
    "venues": null,
    "feed": null,
    "knowable_utc": 1796398431,
    "recorded": true,
    "version": "0.1.0",
    "stated": false
  }
]
```

- The column has 40 cells, 4,993.75 to 5,003.50, `step` 0.25 apart; `value` is the largest single order resting at each price over the second.
- 4,998.50 holds 1,500, not the 2,000 [`depth`](orderflow-heatmap.md) sums there: the iceberg's 500 is another order. 5,002.00 holds 2,000, one order. No other price holds more than 595, at 5,000.75, and the least is 8, at 4,998.75.
- `levels`, `venues` and `feed` are `null`: `plugin dev` plays the book with no `scope`, which states the first two, and `feed` is set only where the book is not live.
- `knowable_utc`, `recorded`, `version` and `stated` are the kernel's on every plugin row, as on [the heatmap's `depth`](orderflow-heatmap.md); `recorded` is `true` here: the column came from the kernel's record of the product.

*Captured 2026-12-04 on `taji plugin dev plugins/taji-orderflow --headless`, playing the plugin's generated `fixtures/`.*

## Resting time

The second example reads `resting` in place of `largest` and removes Largest order in place of Resting time; the rest is the same:

```json file="examples/orderflow-orders-resting/calls.json" title="calls.json"
[
  {"method": "POST", "route": "/verb/desk/{desk}/chart/set_timeframe", "body": {"timeframe": "10s"}},
  {"name": "resting", "at": "{pin+505}", "method": "GET", "route": "/get/taji-orderflow.resting?symbols=future:ESZ26&from={pin+500}&to={pin+501}", "until": "length >= 1"},
  {"at": "{pin+663}", "method": "GET", "route": "/get/taji-orderflow.resting?symbols=future:ESZ26&from={pin+120}&to={pin+540}", "until": "length >= 420"},
  {"name": "bound", "method": "GET", "route": "/read/desk/{desk}/chart/indicators"},
  {"method": "POST", "route": "/verb/desk/{desk}/chart/remove_indicator", "body": {"id": "{bound.[] | select(.definition.id == \"taji-orderflow.liquidity\") | .id}"}},
  {"method": "POST", "route": "/verb/desk/{desk}/chart/remove_indicator", "body": {"id": "{bound.[] | select(.definition.id == \"taji-orderflow.largest\") | .id}"}},
  {"method": "POST", "route": "/verb/desk/{desk}/chart/remove_indicator", "body": {"id": "{bound.[] | select(.definition.id == \"taji-orderflow.footprint\") | .id}"}},
  {"method": "POST", "route": "/verb/desk/{desk}/chart/remove_indicator", "body": {"id": "{bound.[] | select(.definition.id == \"taji-orderflow.stats\") | .id}"}},
  {"method": "POST", "route": "/verb/desk/{desk}/chart/remove_indicator", "body": {"id": "{bound.[] | select(.definition.id == \"taji-orderflow.profile\") | .id}"}},
  {"method": "POST", "route": "/verb/desk/{desk}/chart/remove_indicator", "body": {"id": "{bound.[] | select(.definition.id == \"taji-orderflow.prints\") | .id}"}},
  {"method": "POST", "route": "/verb/desk/{desk}/chart/remove_indicator", "body": {"id": "{bound.[] | select(.definition.id == \"taji-orderflow.icebergs\") | .id}"}},
  {"method": "POST", "route": "/verb/desk/{desk}/chart/remove_indicator", "body": {"id": "{bound.[] | select(.definition.id == \"taji-orderflow.absorption\") | .id}"}},
  {"method": "POST", "route": "/verb/desk/{desk}/chart/remove_indicator", "body": {"id": "{bound.[] | select(.definition.id == \"taji-orderflow.sweeps\") | .id}"}},
  {"method": "POST", "route": "/verb/desk/{desk}/chart/remove_indicator", "body": {"id": "{bound.[] | select(.definition.id == \"taji-orderflow.large\") | .id}"}},
  {"method": "POST", "route": "/verb/desk/{desk}/chart/remove_indicator", "body": {"id": "{bound.[] | select(.definition.id == \"taji-orderflow.book_imbalance\") | .id}"}},
  {"method": "POST", "route": "/verb/desk/{desk}/chart/remove_indicator", "body": {"id": "{bound.[] | select(.definition.id == \"taji-orderflow.book_outside\") | .id}"}},
  {"method": "POST", "route": "/verb/desk/{desk}/chart/remove_indicator", "body": {"id": "{bound.[] | select(.definition.id == \"taji-orderflow.book_walls\") | .id}"}},
  {"method": "POST", "route": "/verb/desk/{desk}/chart/remove_indicator", "body": {"id": "{bound.[] | select(.definition.id == \"taji-orderflow.book_lots\") | .id}"}},
  {"method": "POST", "route": "/verb/desk/{desk}/chart/remove_indicator", "body": {"id": "{bound.[] | select(.definition.id == \"taji-orderflow.book_strength\") | .id}"}},
  {"method": "POST", "route": "/verb/desk/{desk}/chart/remove_indicator", "body": {"id": "{bound.[] | select(.definition.id == \"absorption\") | .id}"}},
  {"method": "POST", "route": "/verb/desk/{desk}/chart/remove_indicator", "body": {"id": "{bound.[] | select(.definition.id == \"sweeps\") | .id}"}},
  {"method": "POST", "route": "/verb/desk/{desk}/chart/remove_indicator", "body": {"id": "{bound.[] | select(.definition.id == \"large_trades\") | .id}"}},
  {"method": "POST", "route": "/verb/desk/{desk}/chart/remove_indicator", "body": {"id": "{bound.[] | select(.definition.id == \"volume_imbalance\") | .id}"}},
  {"method": "POST", "route": "/verb/desk/{desk}/chart/remove_indicator", "body": {"id": "{bound.[] | select(.definition.id == \"bar_delta\") | .id}"}},
  {"method": "POST", "route": "/verb/desk/{desk}/chart/remove_indicator", "body": {"id": "{bound.[] | select(.definition.id == \"vpoc\") | .id}"}},
  {"method": "POST", "route": "/verb/desk/{desk}/chart/set_visible_range", "body": {"from": "{pin+120}", "to": "{pin+540}"}, "shot": true}
]
```

![The replayed ESZ26 10-second chart from 10:32 to 10:39 New York, the same as Largest order's but for the heatmap: Resting time, its legend scaled 22 to 344, a dark-blue strip along the best bid and ask lines with a block above and a block below, each running from teal through orange to pale yellow by about 10:36:50 and then falling back to blue and teal, the lower block's bottom edge rising as price climbs; one pale row at 4,998.50 runs on to the heatmap's end near 10:38, where the Book's strip begins](examples/orderflow-orders-resting/shot.png)

1. **`resting`** reads `GET /get/taji-orderflow.resting` from `{pin+500}` to `{pin+501}`, the column of 10:38:20, at `{pin+505}`.
2. **`remove_indicator`** takes Largest order off in place of Resting time.

Read the picture from left to right:

- **The orders age**, 10:32 to about 10:36:50: above and below the touch each price's colour runs from teal through orange to pale yellow as its oldest order goes on resting; along the stepped bid and ask lines, where orders come and go, it stays dark.
- **The oldest leave**, about 10:36:50: the colour falls back to blue and teal at every price but 4,998.50; the orders that had rested there longest are gone, and those behind them are younger.
- **The bid wall stays**: the pale row at 4,998.50 runs to the heatmap's end.

The second read at 10:38:20:

```json file="examples/orderflow-orders-resting/resting.json"
[
  {
    "ts_utc": 1796398700,
    "ts_ms": 1796398700000,
    "span_ms": 1000,
    "step": 0.25,
    "price": [
      4996.5,
      4996.75,
      4997,
      4997.25,
      4997.5,
      4997.75,
      4998,
      4998.25,
      4998.5,
      4998.75,
      4999,
      4999.25,
      4999.5,
      4999.75,
      5000,
      5000.25,
      5000.5,
      5000.75,
      5001,
      5001.25,
      5001.5,
      5001.75,
      5002,
      5002.25,
      5002.5,
      5002.75,
      5003,
      5003.25,
      5003.5,
      5003.75,
      5004,
      5004.25,
      5004.5,
      5004.75,
      5005,
      5005.25,
      5005.5,
      5005.75,
      5006,
      5006.25
    ],
    "value": [
      7.0,
      11.0,
      22.0,
      41.0,
      44.0,
      63.0,
      69.0,
      77.0,
      501.0,
      234.0,
      226.0,
      222.0,
      214.0,
      208.0,
      208.0,
      203.0,
      193.0,
      192.0,
      181.0,
      3.0,
      7.0,
      11.0,
      22.0,
      41.0,
      44.0,
      51.0,
      69.0,
      76.0,
      215.0,
      234.0,
      226.0,
      222.0,
      214.0,
      208.0,
      208.0,
      203.0,
      193.0,
      192.0,
      181.0,
      3.0
    ],
    "levels": null,
    "venues": null,
    "feed": null,
    "knowable_utc": 1796398701,
    "recorded": true,
    "version": "0.1.0",
    "stated": false
  }
]
```

- The column has 40 cells, 4,996.50 to 5,006.25; `value` is the seconds each price's oldest order had rested at the second's close.
- 4,998.50's oldest order has rested 501 s, since about 10:30, the recording's start: the bid wall. The prices from 4,998.75 to 5,001.00 and from 5,003.50 to 5,006.00 hold orders of 181 to 234 s, those from 4,996.50 to 4,998.25 7 to 77 s, those from 5,001.25 to 5,003.25 3 to 76 s, and 5,006.25 one of 3 s.
- The other columns are `largest`'s.

*Captured 2026-12-04 on `taji plugin dev plugins/taji-orderflow --headless`, playing the plugin's generated `fixtures/`.*

## Change it

Keep only the five price levels a side nearest the touch, `band`:

```diff
-  {"name": "largest", "at": "{pin+235}", "method": "GET", "route": "/get/taji-orderflow.largest?symbols=future:ESZ26&from={pin+230}&to={pin+231}", "until": "length >= 1"},
+  {"name": "largest", "at": "{pin+235}", "method": "GET", "route": "/get/taji-orderflow.largest?symbols=future:ESZ26&from={pin+230}&to={pin+231}&band=5", "until": "length >= 1"},
```

Keep the trade bubbles and the iceberg marks over the cells:

```diff
-  {"method": "POST", "route": "/verb/desk/{desk}/chart/remove_indicator", "body": {"id": "{bound.[] | select(.definition.id == \"taji-orderflow.prints\") | .id}"}},
-  {"method": "POST", "route": "/verb/desk/{desk}/chart/remove_indicator", "body": {"id": "{bound.[] | select(.definition.id == \"taji-orderflow.icebergs\") | .id}"}},
```

Read another second, 10:35:00:

```diff
-  {"name": "largest", "at": "{pin+235}", "method": "GET", "route": "/get/taji-orderflow.largest?symbols=future:ESZ26&from={pin+230}&to={pin+231}", "until": "length >= 1"},
+  {"name": "largest", "at": "{pin+305}", "method": "GET", "route": "/get/taji-orderflow.largest?symbols=future:ESZ26&from={pin+300}&to={pin+301}", "until": "length >= 1"},
```

## Next

- [Draw an order-flow heatmap with trade bubbles and cumulative delta](orderflow-heatmap.md): the same recording's book, prints and delta.
- [Draw a footprint of each bar's buying and selling at every price](orderflow-footprint.md): the same recording's traded size at every price.
- [Order flow](../../plugins/taji-orderflow/README.md): each product's rows, and which providers serve a by-order book.
- [Send a by-order book](../plugins/provider.md#send-a-by-order-book): what a source sends for these layers to read.
