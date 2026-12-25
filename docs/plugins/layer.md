# Draw a chart layer

You build `ladder`, a keyless Python plugin whose product is drawn on a chart as a profile in the dock at the price axis, recoloured by a shader you write, and read over the wire. You need a checkout [built from source](../guide/install.md), `jq`, the network (the keyless kernel reads Yahoo's delayed bars) and Taji's Python from `make setup`, which runs the plugin and decodes the answers.

A layer is one `[[ui.layers]]` row of a plugin's manifest: it names one of the plugin's products and a renderer, and the window draws that product's rows over the chart. The renderer is a stock one (`taji.levels`, `taji.columns`, `taji.stats`, `taji.marks`, `taji.profile`, `taji.heatmap`, `taji.bubbles`, `taji.footprint`, `taji.volume_profile`) or a builder you write. [GEX](../../plugins/taji-gex/README.md), `plugins/taji-gex`, draws three layers this way from a Rust plugin; `ladder` is the smallest of the same shape. The row's fields are in [the manifest reference](manifest.md).

## 1. Declare the product and the layer

Make a directory named for the plugin's id and write its manifest:

```toml file="examples/layer/ladder/taji-plugin.toml" title="taji-plugin.toml"
id = "ladder"
name = "Ladder"
version = "0.1.0"
taji = ">=0.4, <0.5"

[process]
run = ["ladder.py"]
python = {}

[[sources]]
id = "ladder"
reads = [
  { class = "equity", product = "ladder.strikes", span = "history" },
  { class = "equity", product = "ladder.strikes", span = "live", delay_s = 0 },
]

[[products]]
name = "strikes"
description = "A toy ladder: a bar at each whole price around a centre."
shape = "profile"
words = [{ name = "spot", type = "float", default = 100, min = 1, doc = "The price the ladder centres on." }]
columns = [
  { name = "ts_utc", type = "int" },
  { name = "price", type = "list<decimal>", unit = "price", doc = "The ladder's prices, ascending." },
  { name = "value", type = "list<float>", doc = "The bar at each price: positive above the centre, negative below." },
]

[[ui.layers]]
id = "ladder.strikes"
label = "Ladder"
product = "ladder.strikes"
renderer = "taji.profile"
shader = "ui/ladder.wgsl"
slot = "dock"
style = [{ name = "opacity", type = "float", default = 0.8, min = 0, max = 1 }]
```

1. **`[[sources]]`** serves `ladder.strikes` for `equity` items at `history` and `live`. The window reads a layer's product over the chart's view and streams it where a source reads it `live` (its `GET /read/plugins` layer row's `streams`), so serve both; with `history` alone the layer draws what the view's read answers and no newer row.
2. **`[[products]]`** declares the product. Its `shape`, `profile`, says a row is a by-price distribution and requires the list columns `price` and `value`. `spot` is a word: the window puts each word of the product, at the binding's value or the default, on every read and stream of the layer.
3. **`[[ui.layers]]`** draws it. `product` is one of the plugin's own products that has a `shape`; `renderer` is the stock renderer of that shape; `slot = "dock"` puts it inside the plot at the price axis; `shader` recolours its bars; `style` rows declare what the user may change.

[Pick a renderer and a slot](#pick-a-renderer-and-a-slot) lists the choices for each of those.

## 2. Serve the rows

Write the program beside the manifest:

```python file="examples/layer/ladder/ladder.py" title="ladder.py"
import asyncio

import taji

p = taji.plugin()
HOUR = 3600


def row(ts, spot):
    steps = range(-10, 11)
    return {
        "ts_utc": ts,
        "price": [str(round(spot) + k) for k in steps],
        "value": [float(k * (11 - abs(k)) * 10) for k in steps],
    }


@p.read("ladder.strikes")
def read(ask):
    spot = float(ask["words"]["spot"])
    hi = min(ask["to"] or 2**62, int(taji.now()) + 1)
    lo = ask["from"] if ask["from"] is not None else hi - 24 * HOUR
    rows = [row(ts, spot) for ts in range((lo + HOUR - 1) // HOUR * HOUR, hi, HOUR)]
    return rows[: ask["limit"]] if ask["limit"] is not None else rows


@p.stream
async def stream(sub):
    spot = float(sub["words"]["spot"])
    while True:
        p.push(sub["sub"], [row(int(taji.now()), spot)])
        await asyncio.sleep(60)


p.run()
```

1. **`row`** is one row: 21 prices around `spot`, a decimal string each, and a bar at each, growing from nothing at `spot` to 300 five prices out, then shrinking; positive above `spot`, negative below.
2. **`@p.read("ladder.strikes")`** answers `history`. A word reaches `ask["words"]` as a string, so `spot` is converted. It answers one row an hour in `[from, to)`, none after now, and at most `limit`. A shaped product has one row an instant (a second row at one instant is dropped), so each row has its own `ts_utc`.
3. **`@p.stream`** runs once per sub, the window's stream of the layer, and pushes a row stamped now every 60 s. The SDK cancels it when the sub leaves the set.
4. **`p.run()`** says hello to the kernel and serves calls until the kernel closes stdin. It refuses to start when a product of `[[sources]]` has no `@p.read`, or a `live` read has no `@p.stream`.

`taji.profile` draws the newest row it holds, so a row an hour old is still the dock's.

## 3. Shade the layer

A shader recolours the rects a renderer already draws; picking and tooltips are unchanged. Write the shader as `ladder.wgsl` in the plugin's `ui` directory:

```wgsl file="examples/layer/ladder/ui/ladder.wgsl" title="ui/ladder.wgsl"
// A bar deepens with its size, from the muted ink at the smallest to the renderer's colour at the peak.
fn shade(in: ShadeIn) -> vec4f {
  let rgb = mix(in.tokens.muted.rgb, in.base.rgb, 0.3 + 0.7 * in.t);
  return vec4f(rgb, in.base.a);
}
```

1. **`fn shade(in: ShadeIn) -> vec4f`** is the one function the file must hold. It returns the rect's colour as straight alpha.
2. **`in.t`** is the bar's size, `abs(row.value)` over the layer's largest, from 0 to 1.
3. **`in.base`** is the colour the renderer would draw: green for a positive bar, pink for a negative one.
4. **`mix(in.tokens.muted.rgb, in.base.rgb, …)`** runs each bar from the muted ink at the smallest to its own colour at the peak.

Taji generates `ShadeIn`:

| Field | Holds |
|---|---|
| `row` | an `f32` for each non-nullable number or list column of the rect's row except `ts_utc` and `ts_ms`, named for it; a list column gives the element at the rect's `cell`, 0 where none. At most 31 columns, and at least one |
| `style` | `opacity` and each number or bool `style` word of the layer, as `f32`; a bool is 0 or 1 |
| `tokens` | the theme's `up`, `down`, `ink`, `accent` and `muted`, each a `vec4f` |
| `uv` | `uv.x` runs 0 at the rect's left edge on screen to 1 at its right, whichever of `x0` and `x1` is larger |
| `size_px` | the rect's size in device pixels |
| `t` | `abs(row.value)` over the largest `abs(value)` among the layer's drawn rects, 0 to 1; 0 where the product has no `value` column |
| `base` | the colour the renderer would draw |

The manifest refuses a shader on `taji.levels`, whose lines a shader does not recolour, and on `taji.heatmap`, `taji.bubbles`, `taji.footprint`, `taji.volume_profile` and `taji.stats`. A WGSL keyword or a `__` name is refused as a column or style word. The module takes no loop, module `var`, binding, entry point, `override`, directive, texture or atomic, and at most 16 functions, 2,000 expressions and 64 KiB; `plugin check`'s `shader` step prints each refusal's sentence, led by `line N:`. The shader runs on WebGPU only; on WebGL2, or once turned off, the layer draws the renderer's colours.

## 4. Load it and bind it to a chart

Copy the plugin into a plugins directory, then boot a headless kernel on throwaway state with `TAJI_PLUGINS` naming that directory, as [your first plugin](first-plugin.md#4-boot-a-kernel-with-your-plugin) does. A debug kernel runs Python plugins on the checkout's `.python`. Every command runs from the repository root, in one shell:

```sh
W=$(mktemp -d)
mkdir -p "$W/plugins" && cp -R docs/plugins/examples/layer/ladder "$W/plugins/"
boot() {
  mkdir -p "$W/state" "$W/store" "$W/home"
  export TAJI_NO_UPDATE_CHECK=1 TAJI_NO_REPORT=1 TAJI_STATE_DIR=$W/state TAJI_STORE_DIR=$W/store TAJI_HOME=$W/home
  TAJI_PLUGINS=$W/plugins TAJI_HEADLESS=1 TAJI_WIRE=0 target/debug/taji > "$W/boot.log" 2>&1 &
  until [ -s "$W/state/wire-token" ] && curl -sf -o /dev/null -H "x-taji-token: $(cat "$W/state/wire-token")" "localhost:$(cat "$W/state/wire-port")/"; do sleep 1; done
  PORT=$(cat "$W/state/wire-port"); TOKEN=$(cat "$W/state/wire-token")
}
get() { curl -s -H "x-taji-token: $TOKEN" "localhost:$PORT/$1"; echo; }
v() { curl -s -H "x-taji-token: $TOKEN" -H 'content-type: application/json' -X POST "localhost:$PORT/verb/$1" --data-binary "$2"; echo; }
boot
get read/plugins | jq '.[] | select(.id == "ladder") | {enabled, layers: [.layers[].id]}'
```

You see `enabled: true` and `layers: ["ladder.strikes"]`. A chart lists the layer as an indicator named for its id; `get read/catalog/layer/ladder.strikes` shows it, `indicator.category` `Plugins`.

Put chart 1 on SPY at 15 minutes, centre the ladder on SPY's last close and bind the layer. `spot` rides in the binding's `params`:

```sh
DESK=$(get "" | jq -r .active)
v desk/$DESK/chart/1/set_symbol '{"symbol":"equity:SPY"}'
v desk/$DESK/chart/1/set_timeframe '{"timeframe":"15m"}'
SPOT=$(curl -s -H "x-taji-token: $TOKEN" "localhost:$PORT/get/bars?symbols=equity:SPY&timeframe=15m&limit=1" \
  | .python/python -c "import sys, pyarrow as pa; print(round(pa.ipc.open_stream(sys.stdin.buffer).read_all().column('close')[0].as_py()))")
v desk/$DESK/chart/1/add_indicator "{\"pane_id\":1,\"definition\":\"ladder.strikes\",\"params\":{\"spot\":$SPOT}}"
```

You see the binding's node, whose last segment is its id, and `seq`:

```json file="examples/layer/bind.json"
{
  "node": "desk/01a241ad-34c0-75ea-b767-427c00000002/chart/1/indicators/01a241ad-34c0-7dfe-af99-50df00000004",
  "seq": 1796398200000035
}
```

A layer computes nothing in the kernel: its binding holds no rows, and the window reads the product and draws it. Read the same rows over the wire, the oldest hour of the last day (`limit=1`):

```sh
curl -s -H "x-taji-token: $TOKEN" "localhost:$PORT/get/ladder.strikes?symbols=equity:SPY&spot=$SPOT&limit=1" \
  | .python/python -c "import sys, pyarrow as pa; print(pa.ipc.open_stream(sys.stdin.buffer).read_all().to_pylist())"
```

The row is the plugin's, with the four columns the kernel adds to every plugin row ([the protocol](protocol.md)):

```json file="examples/layer/strikes.json"
[
  {
    "ts_utc": 1796313600,
    "price": [
      131,
      132,
      133,
      134,
      135,
      136,
      137,
      138,
      139,
      140,
      141,
      142,
      143,
      144,
      145,
      146,
      147,
      148,
      149,
      150,
      151
    ],
    "value": [
      -100.0,
      -180.0,
      -240.0,
      -280.0,
      -300.0,
      -300.0,
      -280.0,
      -240.0,
      -180.0,
      -100.0,
      0.0,
      100.0,
      180.0,
      240.0,
      280.0,
      300.0,
      300.0,
      280.0,
      240.0,
      180.0,
      100.0
    ],
    "knowable_utc": 1796398200,
    "recorded": false,
    "version": "0.1.0",
    "stated": false
  }
]
```

*Captured 2026-12-04 on a headless kernel reading made-up 15-minute bars for SPY.*

The window, were it open, now draws Ladder in the dock at the right edge of the chart:

![A 15-minute SPY chart with a Ladder profile in the dock at the price axis: green bars above 143 running off the top of the pane, pink bars below it running off the bottom, with a zero line down the dock's middle](examples/layer/shot.png)

*Captured 2026-12-04 on a headless kernel reading made-up 15-minute bars for SPY.*

- The legend names the layer and its plugin, `Ladder` and `ladder`.
- `taji.profile` draws one bar a price, green where `value` is positive and pink where it is negative, from the dock's middle line outward. The bars run off the pane's top and bottom: the price scale shows what the candles need.
- Where the window can run the shader, the smallest bars draw in the muted ink and the largest in the full colour; elsewhere all draw in the renderer's colours.

Stop the kernel:

```sh
v ui/quit '{}'
wait
rm -rf "$W"
```

## 5. Prove it with `plugin check`

`taji plugin check <dir>` holds a plugin to its manifest with no kernel state or key, and no network but PyPI, from which a `[process] python` plugin's `lock` that Taji's Python carries no environment of is laid into `<dir>/target/python/envs` on its first check, answering its `get` and `stream` from `<dir>/fixtures/<product>.jsonl`; `plugins/taji-gex/fixtures/` is a worked set. A layer is held in three steps:

- `shader` writes the validated text to `target/check/shader/<word>.wgsl`, `<word>` being the layer id after its last dot.
- `draw` draws each layer alone and writes its shot to `target/check/draw/<layer>.png` for you to look at; it compares no pixels, which differ by OS, Chrome build and GPU. A shaded layer must also draw on WebGPU, time its frames and differ from itself drawn with no shader. A heatmap must change at least 2% of the plot's pixels, bubbles must draw a circle, and a footprint must change at least 2% of the plot and draw a number; the fixture's first batches need a `spot`. A `main` layer is drawn over the fixture's bars alone, so its numbers have room at 960×600.
- `budget` redraws each shaded layer 100 times in a 2560×1440 page at scale 2, the largest chart the window draws, and fails over 2 ms a frame, naming that size; it skips without `timestamp-query`. A heatmap, bubbles, footprint or volume profile layer prints `pan p95` over 100 one-pixel pans at that size.

## Pick a renderer and a slot

The product's `shape` fixes the stock renderer:

| `shape` | `renderer` | One row is |
|---|---|---|
| `values` | `taji.levels`, `taji.columns`, `taji.stats`, `taji.marks` | an instant with price columns, drawn as horizontal levels; or a slice's sizes, drawn as a stacked column or a [statistics band](#draw-a-statistics-band) in the `foot` slot; or [marks](#draw-marks) at its columns |
| `profile` | `taji.profile` | the strikes of one snapshot, list columns `price` and `value` |
| `cells` | `taji.heatmap`, `taji.footprint`, `taji.volume_profile`, `taji.stats` | one time column of a price grid, [below](#draw-a-heatmap-and-bubbles), [the footprint](#draw-a-footprint), [the volume profile](#draw-a-volume-profile) and [its statistics band](#draw-a-statistics-band) |
| `marks` | `taji.bubbles`, `taji.marks` | one event, [below](#draw-a-heatmap-and-bubbles) or as [marks](#draw-marks) |

`taji-gex.walls` is a `taji.levels` layer and `taji-gex.profile` a `taji.profile` one. A stock renderer is a builder in `packages/plugin/layer/stock/`, listed in `STOCK` (`packages/plugin/layer/stock/index.ts`): a pure function from the served rows, the view and the colour tokens to `Shapes`. `build` runs when the rows, the style or the zoom change, never per frame.

`slot` says where the layer draws; every layer is clipped to the plot:

| `slot` | Draws |
|---|---|
| `behind` | under the candles |
| `above` | over them (the default) |
| `dock` | inside the plot at the price axis, a column of its own: no other layer draws under it (the best bid and ask lines, bubbles, footprint cells and statistics band end at its left edge), and its figures draw last, over the chart's top scene; [the volume profile](#draw-a-volume-profile) draws there |
| `main` | after the `behind` layers and under the candles, which narrow to a thin body; [the footprint](#draw-a-footprint) draws there |
| `foot` | in the volume band's strip (the price area's foot, or the band's own strip), the foot layers stacked bottom-up in binding order, each in its own band, `y` 0 to 1 up the layer's band; `height` is its band in CSS px (12 to 240) over the price area's foot, the whole foot held to 0.4 of the price area (every band scaled by one factor), and a proportion of the strip where the volume band has its own; the candles' volume columns and their value tag do not draw while it does; `taji.columns` and `taji.stats` draw there alone, the manifest refusing them in another slot |

Declare `style` rows for what the user may change. A stock renderer reads these keys, and ignores a key it does not read:

| Renderer | Keys |
|---|---|
| `taji.levels` | `columns` (which price columns draw; a `list<…>` price column draws only when named, one line an entry joined row to row, a fan), `lit` (an integer column: with its last row's k above 0, a fan's first k entries draw in `ink` at 2 px over the rest, faint; else every entry alike), `fill` (comma-separated `lo:hi` price-column pairs, each a faint `accent` band held to the next row; pairs over one another deepen), `inside` (an integer column, with `fill`: its last row's value in a box inside the last pair's band at the last row, ` of 34` after it under `count`; empty hides it, `labels` does not), `emphasis` (which is solid in the accent), `names` (comma-separated `column=Words` pairs, each a level's words in place of its column's, `call_wall=0DTE wall`; levels from any `taji.levels` layers at one price are one label and one price-axis tag, a pip a level, its card naming each level and its layer), `path` (`flat`, the default, a held line a column; `step`, every column a solid 1 px path in `up`, `down`, then `ink`, joined by a riser where the value changes, none emphasised), `tone` (`one`: every column in `ink` but the emphasised one, emphasised on a `step` path too, so no column reads as up or down), `move` (one `lo:hi` price-column pair: at the last row with both, a faint `ink` bracket from lo to hi 16 px past that row's time, in the room past the last bar (a chart with none draws it off the plot's right edge), capped, with a 3 px `ink` bar from its middle to the `spot` column's value ending in a dot; a box right of the top cap prints the `move` column's cell as served, `Expected move ±240`; one naming no served price column is refused), `used` (with `move`, a column's cell as served in a box right of the dot, `% used` after it, `69% used`), `count` (an integer column: its last row's value ends each label, ` · 64`, and is the legend's note, `n = 64`), `labels` (`false`: bare lines, no label at a line's end and no price-axis tag; the `inside` box stays), `up` and `down` (`#rrggbb`, replacing the theme's) |
| `taji.profile` | `buckets` (stack each strike by days to expiry), `opacity` (the bars' alpha), `anchor` (where the bars start: `center`, the default, the dock's middle, or `edge`, the dock's edge at the price axis with no zero line), `labels` (a served list column, printed in each price's row by the edge the bars start from; rows under 12 px print the largest levels in 13 px boxes, none beside a larger level left without one; `taji-orderflow.book` prints `size`) |
| `taji.heatmap` | `ramp`, `scale`, `lower_percentile`, `upper_percentile`, `lower`, `upper`, `opacity` |
| `taji.bubbles` | `min_size`, `size_ref`, `labels`, `span`, `up`, `down` |
| `taji.footprint` | `mode`, `poc`, `value_area`, `imbalances`, [below](#draw-a-footprint) |
| `taji.volume_profile` | `range`, `sides`, `labels`, `opacity`, [below](#draw-a-volume-profile) |
| `taji.columns` | `columns` (the float columns stacked, bottom-up, comma-separated, in `up`, `down`, then `ink`) |
| `taji.stats` | `columns`, `signed`, `names`, [below](#draw-a-statistics-band) |
| `taji.marks` | none; its `marks`, [below](#draw-marks) |

`taji.profile` draws the newest row; one older than the read's end by more than two of its own row intervals draws in `muted`, its note `as of <time>`. While a layer's first read has answered nothing for 100 ms, the legend says `Reading <what its readiness names>…`; its first streamed row draws before that read ends. The legend names a layer's delay (`15 min delayed`) while its stream says `delayed`, and `as of <time>` once a layer reading to now has had no row for 2 minutes or two of its product's own row gaps (the median of its last 8 rows', from the third row), whichever is longer, never on a `marks` product; a builder never draws a time. A `dock` layer draws nothing while its stream's feed is shut or lapsed, until its next row.

## Draw a heatmap and bubbles

`taji.heatmap` draws a `cells` product: a row is one time column, `ts_utc` (`ts_ms` where declared), `span_ms` its width, a scalar `step` its cells' height in price, and `price` and `value` lists of one length; without `step` the build fails. It returns one `raster`: a column a row from the first row in view, at most 4,000, a texel row a price step (past 1,000 steps, the max of `n` of them). The GPU colours every positive cell from a ramp: the floor colour at or under the lower cut-off, the first nine tenths of the ramp between the cut-offs, the last tenth from the upper cut-off to the largest size in view. The lower cut-off is the `lower_percentile` of the sizes and the empty cells in the book together, so a thin book, with most cells empty, has it at 0 and every resting size draws above the floor; the upper is the `upper_percentile` of the sizes alone. A cell that is not recorded or outside the book is no sample. At 5 or fewer distinct sizes there is no clip: the lower cut-off is 0 and the upper the largest size. Both are retaken when the view moves 20% of its width or height, its zoom bucket changes or 10 s of appends pass; the legend names the column span and both sizes with the ramp drawn between them, then a `note`: where rows carry `feed` (string, nullable), `venues` (string) and `levels` (int), `<feed> · <venues> · <levels> levels · since <first instant held>`, each part only where served, from the newest row stating it. The feed leads: `Feed behind`, `Stale` or `Feed lost` for the newest row's `behind`, `stale` or `lost`, and nothing while it is live. A column with no row inside the span the window has read is not recorded: 45° hatching, never a ramp colour, and its tooltip says "Not recorded". A column past the newest row is empty. A column's cells below the lowest or above the highest price its rows list are outside the book, never empty: nothing, never a ramp colour or a cut-off sample, a 1 px edge where they meet the book, and the tooltip "Outside the book's <levels> levels" (where the row states `levels`, else "Outside the book").

| Key | Holds |
|---|---|
| `ramp` | `thermal` (default), `slate` or `mono` |
| `scale` | `linear`, `sqrt` or `log` (default) |
| `lower_percentile` | the lower cut-off's percentile, default 15 |
| `upper_percentile` | the upper cut-off's percentile, default 96 |
| `lower`, `upper` | a size standing for a cut-off; 0 keeps the percentile |
| `opacity` | 0 to 1, default 1 |

`thermal` runs blue to red, and no entry is brighter than the candle inks. `slate` runs from a dark steel-blue floor through mid blues, cyan and white to yellow, orange and red: thin size recedes and a wall burns.

A cell whose ramp entry differs from the same price's one column earlier, that column recorded and the price in its book, draws the entry stepped by that change again: brighter where the size grew, darker where it shrank, and the next unchanged column draws its own. Where rows carry `bid` and `ask` (price, nullable), a build whose texel rows are under 15 px smooths each side of the newest row's spread alone with a Gaussian along price of 5 px, never across it, and leaves a side whose figure is null; where they do not, nothing is smoothed.

`taji.bubbles` draws a `marks` product: `ts_ms`, `price`, `size` and `side` (an int: 1 a buyer-initiated print, -1 a seller's, 0 or absent unknown). Prints in one 8 px cell of time and price are one disc at their size-weighted time and price, its area in proportion to size, `size_ref` at full radius, 6% of the plot's height (14 to 24 px), and never under 4 px. Groups whose centres are within a third of the smaller radius are one disc, their sizes summed, at their size-weighted centre; its row, which the tooltip states, is the largest print. Discs further apart overlap. A disc is a pie at 0.85 alpha, lit as a sphere, the buyers' share a wedge centred on 12 o'clock in `up`, the rest in `down`; a group with no sided size is `muted`, whole. Style `up` and `down` (`#rrggbb`) replace the theme's colours. `min_size` hides groups under it, 0 none; without it, those under the view's 60th percentile; `size_ref` is the size drawn at full radius, 0 the largest disc drawn. With `labels`, each disc's size prints above it from its left edge, after the layer's `label` (`Absorption 634`), so a mark at a level keeps its figure off that level's line. `span` names a price column a 2 px segment runs from to the disc's centre, where the row states it.

The tooltip lists the product's declared columns in manifest order, never its times. A `cells` product's `span_ms`, `step`, `levels` and `venues` are not listed and its `value` reads "Size"; a `marks` product's `side` reads Buy, Sell or Unknown. A column with no unit prints with its trailing zeros trimmed.

## Draw a footprint

`taji.footprint` draws a `cells` product of one bar's traded size at each price, by side: a row is one bar, `ts_utc`, `span_ms` its width, and the list columns `price`, `sell`, `buy` and `value` (their sum, unknown side included) of one length. It sits in the `main` slot and reads the chart's own intraday bars ([What a layer reads](#what-a-layer-reads)), so each row is one bar of the chart. It takes no shader.

Where the product declares `figures = "footprint"` ([the manifest reference](manifest.md#figures)), the kernel serves each bar's figures beside its sizes: each `price` is its row's low edge and the row is `row` high, and the bar carries its POC, value area, imbalances, stacks and delta. Each part below draws only where its own column holds a value for that bar, so a product without figures draws its cells alone, a row's height then the smallest gap between two consecutive prices of any bar served (14 px where no bar lists two prices). While the binding's `row` is 0 the builder asks the least of 1, 2 or 5 × 10ⁿ that keeps a row 12 px tall, so the rows follow the zoom; a `row` the user sets is read as set.

`mode` says what a cell shows:

| `mode` | Draws |
|---|---|
| `split` (default) | a sell cell on the left, 4% to 46% of the bar's width, and a buy cell on the right, 54% to 96%, a thin candle between them; `sell` in `down`, `buy` in `up` |
| `delta` | one cell, 4% to 96%, of `delta_at`, `buy - sell`, in `up` above 0 and `down` below; nothing for a bar without `delta_at` |
| `total` | one cell of `value`, in `muted` |
| `profile` | a bar a row from the bar's left edge, sell in `down` then buy in `up`, each its size against the bar's largest `value`, with `value` printed |

A cell is drawn only where its size is not 0. Its alpha steps with its share of the bar's largest on the same side: under 25%, 8%; under 50%, 14%; under 75%, 22%; else 30%. A `profile` bar is 56%.

The other keys are bools, each default `true`:

| Key | Draws |
|---|---|
| `poc` | a 1 px outline in `accent` round the `poc` row |
| `value_area` | a 2 px line in `ink`, 2 px inside the sell cells' left edge, from `val`'s row to `vah`'s |
| `imbalances` | in `split`, each flagged cell (`imbalance_sell`, `imbalance_buy`) at full strength, 100%; in every mode, a 2 px line through each stack's rows (`stack_sell` at the cells' left edge in `down`, `stack_buy` at their right in `up`) |

While a `main` layer draws, the candle body narrows to 8% of its bar's slot and the wick stays. Off an intraday timeframe (D, W, M) the layer reads nothing, the candles keep their width and the legend's note reads "Draws on intraday charts".

Each cell carries a box label whose text is its size, the mode's column at the row and cell (`sell` or `buy`, `delta_at`, `value`), a zero printed as `0`. The numbers print at one size for the whole layer: the largest whole size from 12 CSS px down to 9 at which every number fits its cell's width less 2 px each side, capped at 0.75 of the least row height, rounded down. A number of 1,000 or more takes the longest of `1.07K`, `1.1K` and `1K` that fits at that size, and any other text has one form. Where some number fits no form at 9 px, or a row is under 12 px, the layer prints no number at all and its fills still draw; zoomed out the colours alone draw. Keep boxes of unlike size in separate layers: one text that fits nowhere blanks the layer's numbers. `plugin check`'s `draw` counts the numbers drawn.

Past 500,000 instances the builder keeps the newest bars that fit, with the `note` `Newest <n> bars`.

## Draw a volume profile

`taji.volume_profile` draws, in the `dock` slot, a footprint's sizes folded over the session or the view: the traded size at each price by side, with its POC and value area. It reads only a product declaring `figures = "footprint"` (the manifest refuses it on any other) and takes no shader. The builder shapes its read ([What a layer reads](#fold-over-a-session-or-a-range)): `range` `session` reads `grid=session` under the chart's `session`, the session at the view's right edge, and `view` reads `grid=range` over the view; while the binding's `row` is 0 it asks the least of 1, 2 or 5 × 10ⁿ that keeps a row 12 px tall, 4 px with `labels` off.

It draws the newest row. Each price's bar runs from the price axis into the dock, its length the row's `value` against the largest `value`, `row` high from the price (12 px where no `row` is served): `sell` in `down`, then `buy` in `up`, then `unknown` in `muted`. The `poc` row's parts draw in `accent`, and a row outside `val` to `vah` at 40% of the opacity.

| Key | Holds |
|---|---|
| `range` | `session` (default) or `view` |
| `sides` | `true` (default): each bar split by side; `false`: one bar of `value` in `muted` |
| `labels` | `true` (default): each traded row's `value` printed by the price axis, over its own bar, at the one size the layer's numbers share, or none where one does not fit (shortened as a footprint's are) |
| `opacity` | 0 to 1, default 0.8, the bars' alpha inside the value area |

## Draw stacked columns

`taji.columns` draws a `values` product in the `foot` slot: a row is one column over `[ts, ts + span_ms)` (`ts_ms` where declared, else `ts_utc`), the sizes its `columns` style names stacked bottom-up from the strip's foot, a NaN or a size of 0 or less adding nothing. The tallest stack whose column is in view reaches the strip's top. Declare `span_ms` and the sizes `fold = "sum"` so each column is its slice's whole ([What a layer reads](#what-a-layer-reads)); with no `span_ms` column nothing draws and the `note` says `needs span_ms`, a row without one draws nothing, no `columns` style says `names no columns`, and a named column the product does not serve fails the build.

## Draw a statistics band

`taji.stats` draws a `values` or `cells` product's per-bar figures in the `foot` slot as fixed rows of numbers, its read folded onto the chart's bars as a `main` layer's is, one row per scalar column its `columns` style names, top row first: in the price area the band is 16 px a row, so a row's text is 12 px, unless the manifest row sets `height` (a custom foot builder answers no row names, so its band sets `height`). A row (a bar of a footprint) whose `[ts, ts + span_ms)` is in view (`ts_ms` where declared, else `ts_utc`) prints each figure centred in its box, in the window's compact form (`1.66K`, shortened as a footprint's numbers are), all at one size or none where one does not fit. Every row's box is filled by its figure's size, from 15% alpha to 45% at the row's largest figure in the build (the view and a view's width either side): `up` above 0 and `down` below in a `signed` column, `muted` in any other; 0 and null are unfilled. A fill runs from 0.04 to 0.96 of the bar's span, the footprint's outer cell edges, so neighbouring bars show a gap and the band lines up under the cells. In the price area each row's name stands in the price axis's gutter at the row's middle, and no price tick is drawn beside the band (a volume band in its own strip fills it, names in the legend alone); the legend row names them too, top first (`Delta · Volume`). A band is held only while it draws or its first build is pending: a layer whose read drew nothing, one in error, or a `bars` layer on a daily chart gives its room back, and the candles' own volume returns.

| Key | Holds |
|---|---|
| `columns` | the scalar columns printed, comma-separated, top row first |
| `signed` | of those, the ones whose box is filled in `up` above 0 and `down` below; any other column fills in `muted` |
| `names` | the rows' names in the gutter and the legend, comma-separated, top first; a row past them is named by its column |

With no `columns` nothing draws and the `note` says `names no columns`; with no `span_ms` column it says `needs span_ms`. A named column the product does not serve, or a `names` list of another length, fails the build. [`taji-orderflow.stats`](../../plugins/taji-orderflow/README.md) prints a footprint's `delta` and `volume` under its bars, and its `max_delta` and `min_delta` where `columns` names them.

## Draw marks

`taji.marks` draws a `values` or `marks` product as shapes you declare in the manifest, with no builder of your own: boxes, bands, lines, dots and figures. Every position a mark takes is a column the product serves, never a literal or an expression, so a level no row holds cannot be drawn; a figure a mark needs, a midpoint or a range's end, is a column your backend computes. The layer row's `marks` lists 1 to 8 marks, inline or as `[[ui.layers.marks]]` tables, and its `slot` is `behind` or `above`. This product serves one row an hour, and its layer boxes each hour's range, coloured by which way it closed, with a dot at its midpoint and its width printed over it:

```diff
+[[products]]
+name = "zones"
+description = "Each hour's range and which way it closed."
+shape = "values"
+columns = [
+  { name = "ts_utc", type = "int" },
+  { name = "until_utc", type = "int", nullable = true },
+  { name = "low", type = "decimal", unit = "price" },
+  { name = "high", type = "decimal", unit = "price" },
+  { name = "mid", type = "decimal", unit = "price" },
+  { name = "bias", type = "int" },
+  { name = "width", type = "decimal", unit = "price" },
+]
+
+[[ui.layers]]
+id = "mine.zones"
+label = "Zones"
+product = "mine.zones"
+renderer = "taji.marks"
+slot = "behind"
+marks = [
+  { mark = "rect", x2 = "until_utc", y = "low", y2 = "high", side = "bias" },
+  { mark = "circle", y = "mid", tone = "ink", r = 3 },
+  { mark = "label", y = "high", text = "width" },
+]
```

`engine/crates/taji/scripts/marks_shot.sh` writes this layer as a [written plugin](written.md) and photographs it on a chart.

A mark's fields:

| Field | Holds | The column it names |
|---|---|---|
| `mark` | `rect`, `band`, `segment`, `circle` or `label` | |
| `y`, `y2` | a price | an `int`, `float` or `decimal` column with `unit = "price"` |
| `x`, `x2` | a time, epoch seconds | an `int` column named `<word>_utc` (`until_utc`) |
| `text` | what a label prints | a `string`, `int`, `float` or `decimal` column |
| `side` | a column whose sign colours the mark | an `int` or `float` column |
| `tone` | `up`, `down`, `ink`, `accent` or `muted`, a theme colour | |
| `width` | a segment's width, 1 to 3 px; 1 when absent | |
| `dash` | a segment dashed, 6 px on and 4 off; false when absent | |
| `r` | a circle's radius, 2 to 12 px; 4 when absent | |

A column it names is one of the product's declared `columns`; the kernel's own (`knowable_utc`, `recorded`, `version`, `stated`) are not. Each mark draws one instance a row. A row's instant `t` is its `ts_ms` where the product declares one, else its `ts_utc`; a null in a field marked † draws no instance of that mark for the row:

| `mark` | Takes | Draws |
|---|---|---|
| `rect` | `y`†, `y2`†; optional `x`†, `x2`, `tone` or `side` | a box from `y` to `y2`, from `x` (`t` when absent) to `x2`, or to the view's right edge where `x2` is absent or null: a zone still open |
| `band` | `y`†, `y2`†; optional `tone` or `side` | a box from `y` to `y2`, from `t` to the next row's `t`, the last row's to the view's right edge; a skipped row leaves a gap |
| `segment` | `y`†; optional `x`†, `x2`, `y2`, `tone` or `side`, `width`, `dash` | a flat line at `y` from `x` (`t` when absent) to `x2`, or to the view's right edge; with `y2`, which needs `x2`, both †, a line from (`x`, `y`) to (`x2`, `y2`) |
| `circle` | `y`†; optional `x`†, `tone` or `side`, `r` | a dot at (`x`, `y`), `x` `t` when absent |
| `label` | `y`†, `text`†; optional `x`† | the `text` cell as served, printed by its column's unit, in a box whose lower-left corner is (`x`, `y`), `x` `t` when absent; a label whose box overlaps a newer label's of the same layer is dropped, and zooming in restores it |

A mark takes no other field: the manifest refuses one, naming the mark by its place and kind.

A mark is coloured by `tone` or by `side`, never both. With `side`, a cell above 0 draws in `up`, below 0 in `down`, and 0 or null in `muted`; with neither, the mark draws in `accent`. A `rect` and a `band` fill faintly, so boxes over one another deepen; a `segment` and a `circle` draw the colour as it is. Colours are the theme's alone, so marks follow the theme: `taji.marks` reads no `style` key, and a binding's `style` changes nothing.

A mark draws where its row is read: the window reads the rows whose `ts_utc` is in view, so stamp a row at its mark's start, and a `rect` whose `x` is in view while its `ts_utc` is not draws nothing. The read is folded to the zoom's step ([What a layer reads](#what-a-layer-reads)): a `values` read keeps a slice's last row, and a `marks` read merges a slice's events per price. So event rows, one a signal, belong in a `marks` product, and a `band` in a `values` one.

## What a layer reads

The window asks every layer's product over its view, a `history` read, so a layer's product is read at `history` for each class it is read `live`, or stored (`store = true`); `check` fails the manifest otherwise. The ask has the word `every`, in seconds, as wide as the zoom needs, 1 s to an hour (finer where the product declares `span_ms`, below), and holds the row before the view's left edge (the as-of row), so a level drawn at the left edge is the one in force there. You never send `every` and your backend never hears it. A `cells` product that declares an int word `span_ms` (the width its rows are computed at) lets the window go finer: while the step the zoom needs is under the word's `default`, the window also reads `span_ms=<min>&every=<step>`, the smallest of 0.1, 0.2 and 0.5 s at or over both the need and the word's `min`, beside the default read. It draws that read once its first row is at or before the view's left edge and the default one until then, never a mix, and drops it when the step returns to the default or over. Rows at another `span_ms` are a record of their own, so a read of the fine word over rows computed at the default is `400`. [`taji-orderflow.depth`](../../plugins/taji-orderflow/README.md) declares `span_ms` from 100 to 3,600,000, default 1000, `piece_s` 300 and `row`. A product that also declares `piece_s` is read in pieces of that many columns at the default `span_ms`, so a coarser step asks a longer piece. A product that declares a float word `row` is asked `row=<price>`, the least price a row spans: the smallest of 1, 2 and 5 × 10^k at or over two pixels of the price axis (0, the default, is one tick), and its fine read inherits it. The kernel folds each slice of that step on the UTC grid into one row, stamped at the slice start, by the product's shape. A `cells` product that is not stored and declares `span_ms`, read with `every` and no `span_ms`, is asked at `span_ms=<step>` where the word's `min` to `max` admits the step, so your backend computes one row a slice in place of many at its default; a stored product, a read naming `span_ms` (the window's fine read), and every stream are asked the words as sent. A `main` layer's ask, and a `future` layer's (whose rows lie past now: its ask runs to the widened view's right edge, not to now), has `timeframe` (and the pane's `session`) in place of `every`: the slices are then the chart's own intraday bars, [below](#fold-onto-a-charts-bars). `bars = true` folds the read onto the chart's bars in any slot, as a `main` layer's; `taji.stats` always does. A stock builder's `ask` may put `grid` in place of both, a slice a session or one over the view ([below](#fold-over-a-session-or-a-range)).

| Shape | A slice's row |
|---|---|
| `cells` | the max per price of every list column, the last row's scalars, `span_ms` the step; a column declaring `fold = "sum"` is summed instead, a list per price and a scalar over the slice, a null adding nothing and a price or scalar no row states staying null |
| `values` | the slice's last row; an `int` or `float` column declaring `fold = "sum"` is summed over the slice, a null adding nothing and a column no row states staying null |
| `profile` | the slice's last row |
| `marks` | `size` summed per price and side (per price where there is no `side`), every other column the group's last row's |

A folded row's kernel columns cover every row whose values it holds (a `values` or `profile` slice's last row alone, unless it sums): `knowable_utc` the newest, `recorded` only if every one was, `stated` if any was. A slice with no row yields none. A folded row's `span_ms`, where the product declares one, is the step, whatever the shape. A folded `values` or `profile` read starts with the slice of the newest row before `from`. The newest `cells`, `values` or `profile` slice is `forming` until a row at or past its end is recorded or its end is at or before now; the window replaces a `forming` row by its final one, never the reverse. A `marks` slice is served once closed, a row past its end or its end at or before now, never `forming`; the stream sends the same, a `marks` slice once, when closed. A read with `at` serves the slices ended by `at` and leaves out the slice holding it. A script's `d.product` reads base rows. A read or stream takes one of `every`, `timeframe` and `grid`: two are `400 bad_ask` naming the pair. `every` or `grid` is `400 bad_ask` on a product with no `shape`, and `every` on a `cells` product under a row's `span_ms`; a read of more than 10,000 slices is `422`. The manifest refuses `every` and `grid` as words and `forming` as a column.

### Fold onto a chart's bars

`GET /get/<product>` and a stream of a shaped feature product take `timeframe` and `session` in place of `every`. The kernel folds onto the bars the chart draws for that item: a row falls in the bar holding its instant, and a row the chart's bars leave out (outside `session`, which defaults to the item's bars default) is in none. The step is the bar's period, so `span_ms` of a framed row is that period. `timeframe` is intraday (`1m` up to `4h` and their multiples): `D`, `W` and `M` are `400 bad_ask`. A read widens `from` back to its bar's start and `to` on to the end of the bar holding its last second, never past `at`, so no bar is read in part; the newest bar is `forming` until a row at or past its end is recorded or its end is at or before now.

A `get` with `running=1` beside `every` or `timeframe` serves each `int` or `float` column the shape sums as its running total down the frames from the slice holding `from`, a null adding nothing, the newest slice's total its partial sum; a frame before that slice (a `values` read's seed) keeps its own. `running` without a fold step, on a `marks` product, or on a summed list is `400 bad_ask`. A `get` with `min_size=<n>` on a product with a `size` column keeps the rows whose `size` is at least `n` before `limit`, so a tail of 20 is the newest 20 such rows; on a product without `size` it is `400 bad_ask`.

A per-second product folds onto a bar this way: [`taji-orderflow.footprint`](../../plugins/taji-orderflow/README.md) pushes a row a second and declares its sizes `fold = "sum"`, so `GET /get/taji-orderflow.footprint?symbols=future:ESZ26&timeframe=5m&from=<start>` answers each 5-minute bar's size at every price.

### Fold over a session or a range

`grid` folds a shaped feature product over slices of uneven length, in place of `every` and `timeframe`. It is a typed word, `session` or `range`; any other value is `400 bad_ask`.

- `grid=session`: one slice a chart session of the item, under `session` as a chart's bars take it, so a slice is the session the chart counts its intraday bars from; a row no session holds is in none. A read widens `from` back to its session's open and `to` on to its close, never past `at`. A read or a stream.
- `grid=range`: one slice over the read's `[from, to)`, `from` required. A read alone: a stream is `400 bad_ask`. A span over 7 days is `422`.

A slice's row is the shape's fold above, `span_ms` its length. On a `figures` product it carries the figures of the whole slice, so `GET /get/taji-orderflow.footprint?symbols=future:ESZ26&grid=session&from=<start>` answers each session's volume profile by side, with its POC and value area. `taji.volume_profile` reads this way: a session read is streamed, its `to` the view's right edge up to the hour and its `from` a day before; a range read's edges snap out to a twentieth of the view's width, and while it reaches now it is re-read once a step of the `every` the zoom would ask, never streamed.

## Say what it needs

Declare the data your sources read to compute the product as its `needs` ([the manifest reference](manifest.md#needs)): `taji-darkpool`'s prints need `trades` live with `off_exchange` and `size`, which not every provider fills. The kernel checks them against your user's linked providers and serves `readiness` on each layer of `GET /read/plugins`: one entry per class your sources read the product on, each need no linked provider serves there with the providers that would. The window's Indicators list and legend show it, so a user sees "needs a link" and a Link act, not a refused read. A class with no entry is not one the layer draws on. You compute none of it.

## What a builder returns

`Shapes` (`packages/plugin/layer/contract.ts`) holds data-space marks: `x` is UTC milliseconds (a dock's `x` runs 0 to 1 across the dock), `y` a price (a `foot` layer's `y` runs 0 to 1 up its strip).

| Mark | Fields |
|---|---|
| `rects` | `x0`, `x1`, `y0`, `y1`, `rgba`, `row`, optional `cell` |
| `circles` | `x`, `y`, `rPx`, `rgba`, `row`, optional `cell`; `share` and `rgba2` together or neither |
| `segments` | a list of sets, each `x0`, `y0`, `x1`, `y1`, `rgba`, `row`, optional `cell`, one `widthPx` of 1 to 3, optional `dash` |
| `labels` | a list of sets: `x`, `y`, `row`, `column`, optional `x1` and `y1` together, optional `cell`, optional `align` (`"start"` or `"end"`), optional `suffix` (one line appended to a level label's or a box's text); the text is that column's served cell, `rows[column][row]`, or `rows[column][row][cell]` where `column` is a list column. With `x1` and `y1` a label is a box, `x` to `x1` by `y` to `y1`, its text centred inside (from the left edge with `"start"`, to the right edge with `"end"`); a layer's box texts print at one size or not at all, so one that fits nowhere blanks them all: keep boxes of unlike size in separate layers |
| `raster` | `x0`, `x1`, `y0`, `y1`, `w`, `h`, `value`, `row` |
| `note` | one line of text, the legend row's quiet words after the layer's name |

A circle fills as a pie: a wedge of `share` of it (0 to 1) centred on 12 o'clock in `rgba`, the rest in `rgba2`, each at its own alpha, both lit as a sphere (a highlight up and left, a darker rim). A raster's `value` is row-major from `y0` (`value[r * w + c]`): 0 or more a size, `NOT_RECORDED` (-1) hatched, `OUT_OF_BOOK` (-2) outside the book; `raster.row[c]` is the served row column `c` draws, or `NO_ROW`; the host colours it as above.

`row` is the index of the served row a mark stands for; the tooltip and the legend read their figures from it, so a builder never draws a number. `cell` is the index within that row's list columns: the strike a `taji.profile` bar is, set in `packages/plugin/layer/stock/profile.ts`, and the price a `taji.footprint` cell and its label are, in `packages/plugin/layer/stock/footprint.ts`.

The host names and refuses what `checkShapes` finds wrong: more than 500,000 instances a layer, a raster over 4,000,000 cells, arrays of one set that differ in length, a `row` past the rows served, a `cell` past its row's lists, a `widthPx` outside 1 to 3, a `share` outside 0 to 1 or without `rgba2`, a raster side over 8,192 or `row` not `w` long, a label `column` the product does not serve, a label of a list column without `cell` or of a scalar column with one, or a `note` that is not one line.

## Write a custom builder

A [written plugin](written.md) draws with a stock renderer alone, and `taji.marks` is the one it shapes: [Draw marks](#draw-marks).

When no stock renderer draws what you need, set `renderer = "ui/<name>.js"` and write `ui/<name>.ts`, whose default export is `defineLayer({ build })` from `@taji/plugin/layer`. `build` gets what a stock renderer gets (`Input`, `packages/plugin/layer/contract.ts`): the served `rows` as columns, `units`, the `view`, the level of detail `lod`, the layer's `style`, the colour `tokens`, `zone`, `read` and `name`, the layer's `label`; it returns the same `Shapes`. Rows hold a scalar `string` column as a `string[]` (`""` where null), and `zone` is the display time zone, an IANA name, for a `note` that states a time.

A stock builder may add `append(was, input, from)`: `was` is its build on the first `from` rows, and `append` writes rows `from` on in place, returning the raster columns written (`{ first, last }`) or null where a whole build is due. The host calls it while the read, style, view and zoom bucket hold and only rows arrived or the last was rewritten, then uploads those columns, not the layer. `taji.heatmap` has one. A stock builder may also add `ask({ style, lod, words })`, `words` the binding's query words, returning an `Ask` that shapes its read: its `words` replace the binding's values, and its `grid`, `session` or `range`, is read as `grid=` in place of `every` and the bars ([Fold over a session or a range](#fold-over-a-session-or-a-range)). `taji.footprint`'s sets the automatic `row`; `taji.volume_profile`'s also sets `grid` from `range`. A custom builder takes `build` alone.

Pack it with `bun run ui/pack.ts <dir>`: you get `ui/<name>.js`, one script without React, which the kernel serves; never commit it.

`ui/walk/frame/outsider/ui/heavy.ts` is the one builder in the tree. It is a test fixture for a shader's budget, not a chart: it returns eight opaque rects over the whole view on the newest row (none when there are no rows), so a shader runs eight times on every plot pixel, and `ui/walk/frame/outsider/ui/heavy.wgsl` is a deliberately costly shader that `engine/crates/taji/scripts/frame_gate.sh` binds in Taji's window to see it time the shader and turn it off over budget. The gate appends `ui/walk/frame/outsider/ui.toml` to a copy of `plugins/outsider`'s manifest, this layer in it:

```diff
+[[ui.layers]]
+id = "outsider.heavy"
+label = "Heavy"
+product = "outsider.levels"
+renderer = "ui/heavy.js"
+shader = "ui/heavy.wgsl"
+slot = "behind"
```

It shows the wiring a builder needs: the `.ts` source under `ui/`, `renderer` naming the packed `.js`, and `defineLayer({ build })` returning `Shapes`.

Your builder runs in a hidden sandboxed frame with no token and no network; the port the window hands it is its only line out, and it sees only what the window already holds. The window checks every answer as above and refuses one that fails, or a throw from `build`, with its message. `build` cannot fetch, store anything or reach the window's page.

## What the window does with them

- Levels at one price draw one label naming each (`Call wall · Magnet 6,000`) and one axis tag with the price alone.
- The default frame keeps the newest bar's whole slot clear of the dock layers; a pan may move bars under them.

## If it fails

The legend shows `!` beside a layer the window cannot draw as declared, with the reason on hover, in that window alone:

- **The kernel's words, for a refused stream or read.**
- **`shader off: over budget (3.4ms/2ms)`:** the median of 30 shaded frames, then the budget; three windows over it turn the shader off, and the layer draws the renderer's colours.
- **`shader off: <sentence>`:** the module was refused or failed to compile; cut to 120 characters.
- **`shader off: device lost`:** the GPU device was lost.
- **`shader off: at most 4 shader layers a chart`:** the fifth onward, in binding order.
- **`shader off: it recolours rects and this layer drew none`:** the build drew circles, segments or a raster and no rects.

## Next

- [Build a feature plugin](feature.md): a product from Taji's option chains, a layer and a script, from the scaffold to a clean `check`.
- [The manifest reference](manifest.md): every field of `[[products]]` and `[[ui.layers]]`.
- [GEX](../../plugins/taji-gex/README.md): three layers, one shaded, from a Rust plugin.
- [Write a pane](pane.md): a plugin's own pane, drawn in the window.
