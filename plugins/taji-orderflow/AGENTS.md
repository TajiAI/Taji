# taji-orderflow

A Taji feature plugin serving `depth`, `prints`, `delta`, `footprint`, `bbo` and `book` from a symbol's live `depth` and `trades` over `taji-plugin/1` via `taji-sdk`.

## Files

- `taji-plugin.toml`: manifest, grants `depth` and `trades`, the five products, four layers, script `cvd`.
- `src/lib.rs`: the rows, each a function of a batch (`heat`, `bbo`, `book`, `prints`, and `seconds` for `delta` and `footprint`); `src/main.rs`: the `live` streams.
- `indicators/cvd.ts`, `indicators/cvd.test.ts`: cumulative delta and its test.
- `fixtures/gen.py` writes `fixtures/depth.jsonl` and `fixtures/trades.jsonl`; `tests/flow.rs` holds the rows to them.
- `SKILL.md`: agent instructions for reads and alerts.

## Build and check

```sh
cargo build
taji plugin check .
taji plugin check . --bless   # when a layer change is meant
```

## Rules

- No clock, no randomness, nothing kept across runs: compute each row from its batches alone. The one clock is `main.rs`'s `delta` timer, which closes a quiet second from the stream's own `knowable_ms` plus the time since it came.
- A row is one instant (`ts_utc`), knowable at its batch's `knowable_utc`.
- Never edit `golden/` by hand; regenerate it with `taji plugin check . --bless`.

## Run headless

```sh
taji plugin dev . --headless &
```

A kernel plays `fixtures/` live. Wait for `target/dev/dev.json` and read its `error` first; `log` is `target/dev/state/taji.log`. `target/dev/rows.json` holds `{"taji-orderflow.<product>": [rows]}` like `check`'s (`recorded: true`), every 5 s; a refused product reads `{"refused": "<status> <error>: <reason>"}`. Fixtures loop on the wall clock: a row can take one `period` (`dev.json`). After a change: Ctrl-C, build, rerun.

`trades.jsonl` and `depth.jsonl` play with no `scope` and no gap, so `levels` and `venues` read null and `delta.gap` 0 there; `check` and `tests/flow.rs` hold the rest.
