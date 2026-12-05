# toy

A Taji feature plugin serving `toy.levels` over `taji-plugin/1` via `taji-sdk`.

## Files

- `taji-plugin.toml`: manifest, grant `chains`, product `toy.levels`, layer `toy.peaks`, script `toy_ratio`.
- `src/main.rs`: `row(words, batch)` and `live` stream.
- `indicators/toy_ratio.ts`, `indicators/toy_ratio.test.ts`: put/call indicator and test.
- `fixtures/chains.jsonl`: `check`'s replay; delete it if `[grants] reads` drops `chains`.
- `SKILL.md`: agent instructions for reads and alerts.

## Build and check

```sh
cargo build
taji plugin check .
taji plugin check . --bless   # when a layer change is meant
```

## Rules

- No clock, no randomness, nothing kept across runs: compute each row from its batches alone.
- A row is one instant (`ts_utc`), knowable at its batch's `knowable_utc`.
- Never edit `golden/` by hand; `--bless` regenerates it.

## Run headless

```sh
taji plugin dev . --headless &
```

A kernel plays `fixtures/` live. Wait for `target/dev/dev.json` and read its `error` first; `log` is `target/dev/state/taji.log`. `target/dev/rows.json` holds `{"toy.levels": [rows]}` like `check`'s (`recorded: true`), every 5 s; a refused product reads `{"refused": "<status> <error>: <reason>"}`. Fixtures loop on the wall clock: a row can take one `period` (`dev.json`). After a change: Ctrl-C, build, rerun.

| Fixture | Live |
|---|---|
| `chains.jsonl` | expiries re-dated to today |
| `trades.jsonl`, `depth.jsonl` | no `scope`, no `lost` |
| other | not played |

One item for all. An `index` or `equity` plays live trades and candles in its session only: a fixture that must play at any hour names a future or a coin (`crypto:`).
