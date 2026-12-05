# taji-darkpool

A Taji feature plugin serving `taji-darkpool.prints`, `.levels` and `.share` over `taji-plugin/1` via `taji-sdk`; [README.md](README.md) says what they are.

## Files

- `taji-plugin.toml`: manifest, grant `trades`, three products, layers `taji-darkpool.prints` (bubbles) and `taji-darkpool.levels` (profile in the dock).
- `src/main.rs`: `block` (the filter), `print`, `Session` (levels), `Minute` (share) and the three `live` streams; `src/tests.rs` its tests.
- `fixtures/trades.jsonl`: `check`'s replay, a day of `equity:DARK` trades, written by `python3 fixtures/gen.py` (seeded, byte for byte); `golden/`: the blessed layer images.
- `SKILL.md`: agent instructions for reads.

## Build and check

Until `taji-sdk` is on crates.io, add `--config 'patch.crates-io.taji-sdk.path="<repo>/packages/taji-rs"'` to every `cargo`.

```sh
cargo build
cargo test
taji plugin check .
taji plugin check . --bless   # when a layer change is meant
```

`check` does not build: rebuild after a change to `src/` or the manifest.

## Rules

- No clock, no randomness: each row comes from the batches streamed so far; a minute's row is pushed when a later minute's print arrives.
- A print that states no `off_exchange` counts on neither side of `share` and in no profile.
- The New York day is `ny_day`, jiff's `America/New_York`, tested at both daylight transitions.
- Never edit `golden/` by hand; `--bless` regenerates it.

## Run headless

```sh
taji plugin dev . --headless &
```

A kernel plays `fixtures/trades.jsonl` live, in an equity's session only. Wait for `target/dev/dev.json` and read its `error` first; `log` is `target/dev/state/taji.log`. `target/dev/rows.json` holds `{"taji-darkpool.prints": [rows], ...}` like `check`'s, every 5 s. After a change: Ctrl-C, build, rerun.
