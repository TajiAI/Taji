# Chart dealer gamma exposure

The GEX plugin estimates dealer gamma exposure from an option chain; you draw its levels and its profile by strike on a chart, then read the same figures over the wire.

You need Taji [installed](../guide/app.md) or [built from source](../guide/install.md), and `git`. `taji plugin dev` plays the plugin's own recording, `plugins/taji-gex/fixtures/`, as if it were live; the example's `dev` file has the capture do the same:

```sh tab={"label":"macOS"}
# macOS, the installed app
git clone --depth 1 https://github.com/TajiAI/Taji.git taji-src
cp -R /Applications/Taji.app/Contents/Resources/plugins/taji-gex taji-gex
cp -R taji-src/plugins/taji-gex/fixtures taji-gex/
/Applications/Taji.app/Contents/Resources/bin/taji plugin dev taji-gex
```

```sh tab={"label":"Linux"}
# Linux, the installed app
git clone --depth 1 https://github.com/TajiAI/Taji.git taji-src
cp -R /opt/Taji/resources/plugins/taji-gex taji-gex
cp -R taji-src/plugins/taji-gex/fixtures taji-gex/
taji plugin dev taji-gex
```

```sh tab={"label":"Windows"}
# Windows (Git Bash), the installed app
git clone --depth 1 https://github.com/TajiAI/Taji.git taji-src
cp -R "$LOCALAPPDATA/Programs/Taji/resources/plugins/taji-gex" taji-gex
cp -R taji-src/plugins/taji-gex/fixtures taji-gex/
"$LOCALAPPDATA/Programs/Taji/resources/bin/taji.exe" plugin dev taji-gex
```

```sh tab={"label":"Source build"}
# A source build, at the repository root
(cd plugins/taji-gex && cargo build)
target/debug/taji plugin dev plugins/taji-gex
```

The app ships the plugin with its program built, so `plugin dev` runs that copy as it stands; the recording comes from the clone, since the app does not ship it. `plugin dev` writes its throwaway kernel under the copy's `target/dev/`.

> [!IMPORTANT]
> Everything below is that recording: made-up option chains for `index:$SPX` around 6,000, round strikes, open interest and implied volatility, played in a loop. The chart says so with its **Taji replay** tag. It is not live data, and its figures are not the market's. On your own Taji, GEX ships with Taji and loads by default: bind its layers to any chart whose symbol a linked provider serves a chain for. To change the plugin, build it from a source checkout and stage your copy under `TAJI_PLUGINS` ([Install a plugin](../plugins/README.md)), which wins over the shipped one in that checkout's kernel; the app's package reserves the id, so the app refuses the copy.

`plugin dev` opens a desk with chart 1 on `index:$SPX`'s 1-minute candles and binds the plugin's three chart layers and its two scripts, the same ones the indicator catalog lists under Plugins. `calls.json` then opens the product's stream and reads the levels and the profile by strike:

```json file="examples/gex-profile/calls.json" title="calls.json"
[
  {"name": "stream", "stream": "/ws/market", "body": {"type": "stream", "id": "gex", "product": "taji-gex.levels", "symbols": ["index:$SPX"], "lens": "gamma"}, "take": 3},
  {"name": "levels", "method": "GET", "route": "/get/taji-gex.levels?symbols=index:$SPX&lens=gamma", "until": "length >= 1"},
  {"name": "strikes", "method": "GET", "route": "/get/taji-gex.strikes?symbols=index:$SPX&lens=gamma", "until": "length >= 1", "shot": true, "clean": true}
]
```

![A 1-minute chart of the replayed S&P 500 tagged Taji replay, with the GEX levels drawn at the right: a gold flip line at 6,109.74, the put wall and magnet at 6,150 and max pain at 6,050, each tagged on the price axis; at the right edge two docks, the curve's net exposure by hypothetical spot and the profile's bars by strike, a long pink one at 6,150 and a green one at 5,950; below, the two script panes](examples/gex-profile/shot.png)

1. **The layers** are the three `[[ui.layers]]` rows of `plugins/taji-gex/taji-plugin.toml`, bound with `params: {}`, every word at its default: `lens` `gamma`, `expiries` `all`, `units` `usd`, and a window of 15% around spot. A layer computes nothing in the kernel: the window reads its product and draws it. `GEX levels` draws a row of `taji-gex.levels` as horizontal lines, the flip solid. `GEX profile` and `GEX curve` draw `taji-gex.strikes` and `taji-gex.curve` in docks at the right edge, green where the net is positive and pink where it is negative.
2. **`stream`** opens `/ws/market` and asks for `taji-gex.levels` on `index:$SPX`. The plugin's history is the snapshots Taji has held; where it has held none, a read to now has the plugin read the chain and answers it as the first. The window streams each layer it draws; with no window open, your client streams the product itself.
3. **`levels`** is `GET /get/taji-gex.levels`, repeated a second apart until it answers a row (`until`).
4. **`strikes`** is `GET /get/taji-gex.strikes`, the strikes within the default 15% of spot. `shot` photographs the chart once the calls are done.

The stream's first three frames: the socket's hello, the stream's status as it opens, and the first row the plugin priced:

```json file="examples/gex-profile/stream.json"
[
  {
    "header": {
      "type": "hello",
      "seq": 0
    }
  },
  {
    "header": {
      "type": "status",
      "id": "gex",
      "symbol": "index:$SPX",
      "provider": "taji-gex",
      "liveness": "live",
      "delay_s": null,
      "last_tick_utc": null,
      "session": null,
      "adjusted": null,
      "prev_close": null,
      "error": null,
      "code": null,
      "seq": 1
    }
  },
  {
    "header": {
      "type": "rows",
      "id": "gex",
      "history": false,
      "seq": 2
    },
    "rows": [
      {
        "ts_utc": 1796398200,
        "spot": 6200,
        "net": -65041581.26987319,
        "calls": 30574369.215315327,
        "puts": -95615950.48518851,
        "same_day": 58.86465575852352,
        "above_spot": 0.0,
        "below_spot": -65041581.26987318,
        "flip": 6109.7435302734,
        "call_wall": null,
        "put_wall": 6150,
        "magnet": 6150,
        "max_pain": 6050,
        "oi_date": null,
        "move_low": null,
        "move_high": null,
        "move": null,
        "move_used": null,
        "delayed": null,
        "delay_s": null,
        "knowable_utc": 1796398200,
        "recorded": false,
        "version": "0.1.0",
        "stated": false
      }
    ]
  }
]
```

The levels, one row per chain snapshot:

```json file="examples/gex-profile/levels.json"
[
  {
    "ts_utc": 1796398200,
    "spot": 6200,
    "net": -65041581.26987319,
    "calls": 30574369.215315327,
    "puts": -95615950.48518851,
    "same_day": 58.86465575852352,
    "above_spot": 0.0,
    "below_spot": -65041581.26987318,
    "flip": 6109.7435302734,
    "call_wall": null,
    "put_wall": 6150,
    "magnet": 6150,
    "max_pain": 6050,
    "oi_date": null,
    "move_low": null,
    "move_high": null,
    "move": null,
    "move_used": null,
    "delayed": null,
    "delay_s": null,
    "knowable_utc": 1796398200,
    "recorded": false,
    "version": "0.1.0",
    "stated": false
  }
]
```

- `spot` is the recording's price when the chain was priced, 6,200, at `ts_utc`. Every figure but `spot`, `max_pain` and `oi_date` is an estimate.
- With the `gamma` lens and `usd` units, each exposure is in dollars per 1% move in the index, as the product's `model` states. `net` is about −$65 million, the sum of `calls` (+$31 million) and `puts` (−$96 million), dealers assumed long calls and short puts. `same_day` is the part from the expiries ending today, `above_spot` and `below_spot` the parts from the strikes on each side.
- `flip`, about 6,110, is the price where net exposure crosses zero, found by repricing the chain at hypothetical spots: the zero of the curve dock. In this made-up chain net exposure is negative above it; on a usual chain, dealers long calls and short puts, it is positive above the flip.
- `call_wall` is `null`: the recording has no strike at or above spot, so `above_spot` is 0 and the whole net sits below it. `put_wall`, 6,150, is the strike at or below spot with the most negative net. `magnet` is the strike of the largest absolute net, also 6,150. `max_pain`, 6,050, is the front expiry's strike of least payout to option holders.
- `oi_date`, the date of the open interest, is `null`: the recording states none.
- The kernel adds `knowable_utc`, `recorded`, `version` and `stated` to every plugin row ([the protocol](../plugins/protocol.md)); `version` names the plugin version that computed it, and `stated` is false: Taji observed when the row became known.

The profile by strike, net and its parts:

```json file="examples/gex-profile/strikes.json"
[
  {
    "ts_utc": 1796398200,
    "price": [
      5900,
      5950,
      6050,
      6150
    ],
    "value": [
      -1.555505596174342e-09,
      30574310.350659568,
      -33651799.84864388,
      -61964091.77188887
    ],
    "calls": [
      0.0,
      30574310.350659568,
      58.864655760079025,
      0.0
    ],
    "puts": [
      -1.555505596174342e-09,
      0.0,
      -33651858.71329964,
      -61964091.77188887
    ],
    "d0": [
      -1.555505596174342e-09,
      0.0,
      58.864655760079025,
      0.0
    ],
    "d1_7": [
      0.0,
      0.0,
      0.0,
      0.0
    ],
    "d8_30": [
      0.0,
      30574310.350659568,
      -33651858.71329964,
      -61964091.77188887
    ],
    "d31_60": [
      0.0,
      0.0,
      0.0,
      0.0
    ],
    "d61_120": [
      0.0,
      0.0,
      0.0,
      0.0
    ],
    "d121": [
      0.0,
      0.0,
      0.0,
      0.0
    ],
    "delayed": null,
    "delay_s": null,
    "knowable_utc": 1796398200,
    "recorded": false,
    "version": "0.1.0",
    "stated": false
  }
]
```

*Captured 2026-12-04 on `taji plugin dev plugins/taji-gex --headless`, playing the plugin's made-up `fixtures/`.*

- `price` holds the recording's strikes, 5,900, 5,950, 6,050 and 6,150, and each other list holds one value per strike, in the same order. `value` is the net, `calls` and `puts` its two sides, and `d0` to `d121` the net split by days to expiry.
- The most negative net, about −$62 million, is at 6,150, the magnet and the put wall: the long pink bar in the profile dock. The one positive net, about $31 million, is at 5,950, below spot, and no strike lies above spot, so there is no call wall.
- `d0` is the part from the contracts expiring today: only 6,050 carries any, about $59.

## Change it

Count only the contracts that expire today:

```diff
-  {"name": "levels", "method": "GET", "route": "/get/taji-gex.levels?symbols=index:$SPX&lens=gamma", "until": "length >= 1"},
+  {"name": "levels", "method": "GET", "route": "/get/taji-gex.levels?symbols=index:$SPX&lens=gamma&expiries=0dte", "until": "length >= 1"},
```

Read vanna instead of gamma; `lens` also takes `delta`, `charm`, `vega`, `iv_oi` and `oi`:

```diff
-  {"name": "levels", "method": "GET", "route": "/get/taji-gex.levels?symbols=index:$SPX&lens=gamma", "until": "length >= 1"},
+  {"name": "levels", "method": "GET", "route": "/get/taji-gex.levels?symbols=index:$SPX&lens=vanna", "until": "length >= 1"},
```

Read only the strikes within 1% of spot:

```diff
-  {"name": "strikes", "method": "GET", "route": "/get/taji-gex.strikes?symbols=index:$SPX&lens=gamma", "until": "length >= 1", "shot": true, "clean": true}
+  {"name": "strikes", "method": "GET", "route": "/get/taji-gex.strikes?symbols=index:$SPX&lens=gamma&window_pct=1", "until": "length >= 1", "shot": true, "clean": true}
```

## Next

- [GEX](../../plugins/taji-gex/README.md): the four products, their words, the two script indicators and how history is kept.
- [Draw a chart layer](../plugins/layer.md): the stock renderers these layers use, and the profile's shader.
- [Build a feature plugin](../plugins/feature.md): a product, a layer and a script of your own.
