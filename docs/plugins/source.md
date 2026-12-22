# Add a data source

You build `toyfeed`, a keyless data source in Python that serves its own product, `toyfeed.levels`, and read it from the wire as any other product. You need a checkout [built from source](../guide/install.md), whose `make setup` lays Taji's Python in `.python`: it runs the plugin and, holding `pyarrow`, decodes the answer.

A data source is a process plugin whose manifest has a `[[sources]]` row: each read it lists is a product, an instrument class and a span (`history`, `live` or `now`) it answers. Python is the SDK that serves one (`packages/taji-py/src/taji/__init__.py`); `taji plugin new` scaffolds a Rust [feature](feature.md), which computes its product from Taji's own data instead.

## 1. Declare the source and its product

Make a directory named for the plugin's id and write its manifest:

```toml file="examples/source/toyfeed/taji-plugin.toml" title="taji-plugin.toml"
id = "toyfeed"
name = "Toy feed"
version = "0.1.0"
taji = ">=0.4, <0.5"

[process]
run = ["toyfeed.py"]
python = {}

[[sources]]
id = "toyfeed"
reads = [{ class = "index", product = "toyfeed.levels", span = "history" }]

[[products]]
name = "levels"
description = "Levels."
columns = [
  { name = "ts_utc", type = "int" },
  { name = "price", type = "decimal" },
  { name = "size", type = "float", nullable = true },
]
```

1. **`[process]`** runs `toyfeed.py` on Taji's own interpreter; `python = {}` gives it the standard library and the `taji` SDK, nothing else.
2. **`[[sources]]`** says what it answers: `toyfeed.levels` of the class `index`, at `history`. Its `id` is the provider id a read pins with `provider=toyfeed`.
3. **`[[products]]`** declares `levels`, the product `toyfeed.levels`, and its columns. A product a source reads at `history` declares `ts_utc`, a non-nullable `int` of epoch seconds.

A source may serve a core product instead (`index_daily`, `bars`, `quotes`, `depth`, `chains`, `trades`, `earnings`, each at the spans [the plugins overview](README.md#what-can-a-process-plugin-not-do-and-why) lists); `plugins/pyfeed/pyfeed.py` serves them. Every field: [the manifest reference](manifest.md).

A source reading `bars` declares a `bars` table: `bars = { timeframes = ["1m", "D"] }`. Where its history bars publish later than its trades, add `clip_s`, that lateness in seconds (`clip_s = 660`): the hub stops each history read that far short of now, as it does for a compiled-in provider.

Taji keeps the bars it has read, so after changing the handler raise `version`, and after changing the data read once with `&refresh=1`.

A read of a core product also lists `fills`, the product's optional columns its rows hold a value of: `{ class = "future", product = "trades", span = "live", delay_s = 0, fills = ["size", "aggressor"] }` says each print carries its size and the side that initiated it. Readiness reads it: a feature whose [need](manifest.md#needs) names `fields`, as order flow's prints need `trades` with `size`, is served by your source only where it lists each one, so a source that lists none serves no such need. `taji plugin dev` holds every source it runs to its list: once its fixtures have played one loop, a listed column that no served row of the product holds fails the run, its `error` naming the source, product and column.

## 2. Answer the read

Write the program beside it:

```python file="examples/source/toyfeed/toyfeed.py" title="toyfeed.py"
import taji

p = taji.plugin()
ROWS = [{"ts_utc": 1704153600, "price": "20.25", "size": 100.0}]


@p.read("toyfeed.levels")
def read(ask):
    if ask["asked"] != "$TOY":
        raise taji.Refused(404, "not_listed", f"no {ask['asked']}")
    lo, hi = ask["from"], ask["to"]
    rows = [r for r in ROWS if (lo is None or r["ts_utc"] >= lo) and (hi is None or r["ts_utc"] < hi)]
    return rows[: ask["limit"]] if ask["limit"] is not None else rows


p.run()
```

1. **`p = taji.plugin()`** reads `taji-plugin.toml` beside the script.
2. **`@p.read("toyfeed.levels")`** registers the handler for each read of the product. `ask` is a `ReadAsk`: `asked` is the item's canonical key (`$TOY`, for `index:TOY`), `from` and `to` are UTC seconds, `[from, to)`, and `limit` is the most rows asked; each is `null` when the reader leaves it open ([the protocol reference](protocol.md)). The rows it returns are the answer.
3. **`raise taji.Refused(404, "not_listed", …)`** refuses an item the source does not carry. An unpinned read then falls past this source to the next one serving the product.
4. **`p.run()`** says hello to the kernel and serves calls until the kernel closes stdin. It refuses to start when a product of `[[sources]]` has no `@p.read`.

For a `live` read, add `@p.stream`: `async def stream(sub)` runs once per sub, the SDK cancels it when the sub leaves the set, and one that raises ends only its own sub. For a source that signs in, add `@p.check`. Both are in `plugins/pyfeed/pyfeed.py` and the SDK's docstring.

## 3. Load it

Put `toyfeed/` in a directory of plugins and, at the checkout's root, boot a headless kernel on new state with `TAJI_PLUGINS` naming that directory. A debug kernel runs Python plugins on the checkout's `.python`; `TAJI_PYTHON` names another.

```sh
mkdir -p my-plugins && cp -R toyfeed my-plugins/
export TAJI_STATE_DIR=$(mktemp -d) TAJI_STORE_DIR=$(mktemp -d) TAJI_HOME=$(mktemp -d) TAJI_WIRE=0
TAJI_PLUGINS=$PWD/my-plugins TAJI_HEADLESS=1 target/debug/taji &
```

The kernel writes its port to `$TAJI_STATE_DIR/wire-port` and its token to `$TAJI_STATE_DIR/wire-token` ([the wire reference](../reference/wire.md)). To publish the plugin instead, [pack it into a signed registry](publish.md).

## 4. Read it

Ask the wire for `toyfeed.levels` like any product. The answer is Arrow IPC, so decode it with `pyarrow`:

```sh
PORT=$(cat $TAJI_STATE_DIR/wire-port) TOKEN=$(cat $TAJI_STATE_DIR/wire-token)
curl -sf -H "x-taji-token: $TOKEN" "localhost:$PORT/get/toyfeed.levels?symbols=index:TOY&from=2024-01-01&to=2024-02-01" \
  | .python/python -c "import sys, pyarrow as pa; t = pa.ipc.open_stream(sys.stdin.buffer).read_all(); print(t.schema.metadata, t.to_pylist())"
target/debug/taji quit
```

The rows, with the schema's metadata beside them:

```json file="examples/source/levels.json" title="levels.json"
{
  "metadata": {
    "computed_by": "{\"plugin\":\"toyfeed\",\"version\":\"0.1.0\"}",
    "provider": "{\"index:$TOY\":\"toyfeed\"}",
    "source": "{\"index:$TOY\":\"vendor\"}"
  },
  "rows": [
    {
      "ts_utc": 1704153600,
      "price": 20.25,
      "size": 100.0,
      "knowable_utc": 1796398200,
      "recorded": false,
      "version": "0.1.0",
      "stated": false
    }
  ]
}
```

The row is the plugin's, its `price` a decimal on the wire (`Decimal128(38, 10)`). The kernel adds four columns to every row of a plugin's product: `knowable_utc`, the second the row became known (here the moment of the read, since the plugin read no input), `recorded`, false for a row the source answered rather than Taji's store, `version`, the plugin's, and `stated`, described below. In the metadata, `provider` maps each item to the source that answered it and `computed_by` names the plugin. Any symbol but `index:TOY` answers `404 not_listed`.

*Captured 2026-12-04 on a keyless headless kernel with `toyfeed` in its `TAJI_PLUGINS`.*

A row's time is observed or stated. Taji observes a pushed row at its receipt, and a `history` row of a plugin that reaches no host, as `toyfeed`, at the answer's receipt or the newest hub row it read: either way `stated: false`, and an `at=` read before then does not see it. A plugin holding `net.hosts` or `[sign_in]` answers `history` from its vendor, so a backfill dates its rows itself: each is knowable at the instant it states, never later than the answer's receipt and never earlier than the hub rows it read, and reads `stated: true`. An `at=` read of last month then sees a row dated last year, on the source's own times, which Taji cannot check. A pushed row is never stated, even from such a plugin, and where it shares its instant with a stated row, the pushed row is the one served.

## If it fails

- **The plugin exits at once, and its log, `$TAJI_STATE_DIR/plugins/toyfeed/log`, says `taji-plugin: its taji-plugin.toml needs a handler it does not register`:** a product of `[[sources]]` has no `@p.read`. Register one handler per declared product before `p.run()`.
- **`GET /read/plugins` shows the plugin `enabled: false` with a `reason` starting `no sandbox:`:** the OS sandbox is not available here, and the reason names what it needs. On a debug kernel, `TAJI_UNSANDBOXED=1` runs plugins unconfined; a release kernel ignores it.

## Next

- [Your CSV as a data source](../cookbook/python-csv-source.md): the same shape, reading a file of your own.
- [The process protocol](protocol.md): every call and row shape a source answers.
- [Pack and install from a signed registry](publish.md).
- [A provider](provider.md): a compiled-in source or brokerage.
