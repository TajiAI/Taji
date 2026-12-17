# Dark pool

A stock's large off-exchange prints as bubbles on the chart, their notional by price, and the off-exchange share of volume each minute. An off-exchange print is one reported to a FINRA facility; not every such print is a dark-pool execution.

## What it needs

Live stock trades that say whether each was reported off-exchange: Alpaca or Massive.

Databento says so in history only, and TradeStation's trades do not say. Every provider's cells: [data coverage](../../docs/reference/coverage/data.md).

Dark pool ships with Taji and loads by default; to change it, build it in its own directory (`cargo build --locked` there) and stage it, with its `taji-plugin.toml` and `SKILL.md`, in a directory `TAJI_PLUGINS` names for a kernel built from a source checkout, the way [the GEX recipe](../../docs/cookbook/gex-profile.md) stages GEX. The app's package reserves the id, so the app refuses such a copy. Add its layers from the chart's Indicators list, under the Plugins category. The catalog marks each "needs a link" until a linked provider serves stock trades that state `off_exchange`.

## Use

It reads the `trades` stream of one equity and serves three products, each from the prints whose `off_exchange` is true:

| Product | Shape | Holds |
|---|---|---|
| `taji-darkpool.prints` | `marks` | each print whose notional (price times size) is at least the word `min_usd` (default 1,000,000): `price`, `size`, `notional`, `side` (the aggressor: 1 buy, -1 sell, 0 not stated) |
| `taji-darkpool.levels` | `profile` | the notional of those prints by price, for the current New York day, since the stream opened |
| `taji-darkpool.share` | `values` | off-exchange volume over traded volume, a row a minute; a print that states no `off_exchange` counts on neither side, and a minute of only such prints has no row |

Layers: `taji-darkpool.prints` draws the prints as bubbles above the candles; `taji-darkpool.levels` draws the profile docked at the price axis.

Build and check: [AGENTS.md](AGENTS.md).

## Open

- `taji-darkpool.levels` pushes a row at its newest block's second, so two blocks in one second from two batches keep the first push and its profile until the next block.
- `levels` sums only since the stream opened, and a late off-exchange print lands in the wrong minute.
- It sides a block by its stated `aggressor` alone (`plugins/taji-darkpool/src/main.rs`, `print`), so equity blocks are 0; reading the kernel's `trades.side` instead would change what its rows mean.
- Nothing says what grey prints mean (side 0, not stated).
