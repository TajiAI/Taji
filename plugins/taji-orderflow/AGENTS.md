# taji-orderflow

A Taji feature plugin serving seventeen products (`depth`, `largest`, `resting`, `prints`, `icebergs`, `delta`, `footprint`, `bbo`, `book`, `absorption`, `sweeps`, `large`, `book_imbalance`, `book_outside`, `book_walls`, `book_lots`, `book_strength`) from a symbol's live `depth` and `trades` over `taji-plugin/1` via `taji-sdk`.

## Files

- `taji-plugin.toml`: manifest, grants `depth` and `trades`, the seventeen products, nineteen layers, scripts `cvd`, `absorption`, `sweeps`, `large_trades`, `volume_imbalance`, `vpoc`, `bar_delta`.
- `src/lib.rs`: the rows, each a function of a batch (`heat`, `largest`, `resting`, `icebergs`, `bbo`, `book`, `prints`, and `seconds` for `delta` and `footprint`); `src/main.rs`: the `live` streams.
- `indicators/*.rs`: the scripts, one file each; an alert reads a plot of each.
- `fixtures/gen.py` writes `fixtures/depth.jsonl` (each batch's `orders`, the order events, and the `rows` they build) and `fixtures/trades.jsonl`; `tests/flow.rs` holds the rows to them, and `the_orderflow_fixtures_rows_are_this_books_frames` (`engine/crates/taji-trading/src/order_book.rs`) holds `rows` to the kernel's `OrderBook` of `orders`.
- `examples/absorb.rs`: `studies::Absorption` over a JSON tape on stdin, printing its `absorption` rows; `ui/mock/app/site/absorption.ts` writes the film's marks with it.
- `SKILL.md`: agent instructions for reads and alerts.

## Build and check

```sh
cargo build
taji plugin check .
```

## Rules

- No clock, no randomness, nothing kept across runs: compute each row from its batches alone. The one clock is `main.rs`'s `delta` timer, which closes a quiet second from the stream's own `knowable_ms` plus the time since it came.
- A row is one instant (`ts_utc`), knowable at its batch's `knowable_utc`.
- `depth`'s word `span_ms` (100 to 1000) is the column width `heat` folds at, a record of its own in the store; `largest` and `resting` stay 1 s. Every heatmap row carries the worst `feed` of its batch's frames (behind, then stale, then lost), null while live.
- `footprint` serves each second's sums alone: its figures (`figures = "footprint"`: `row`, POC, value area, imbalances, stacks, delta) are the kernel's, computed on a folded read, so the manifest declares none of their words or columns and the plugin never hears them.
- The `depth` stream asks `.extended()`, or `.composite()` under the word `composite` (one book summed across venues, its rows stating `venues` and `missing`): a level that left the provider's window arrives at its last size with an older `confirmed`, so a row's levels are the book's live ones and the kept ones; `taji-orderflow` computes nothing from that age.

## Run headless

```sh
taji plugin dev . --headless &
```

A kernel plays `fixtures/` live. Wait for `target/dev/dev.json` and read its `error` first; `log` is `target/dev/state/taji.log`. `target/dev/rows.json` holds `{"taji-orderflow.<product>": [rows]}` like `check`'s (`recorded: true`), every 5 s; a refused product reads `{"refused": "<status> <error>: <reason>"}`. Fixtures loop on the wall clock: a row can take one `period` (`dev.json`). After a change: Ctrl-C, build, rerun.

`trades.jsonl` and `depth.jsonl` play with no `scope` and no gap, so `levels` and `venues` read null and `delta.gap` 0 there; `check` and `tests/flow.rs` hold the rest.
