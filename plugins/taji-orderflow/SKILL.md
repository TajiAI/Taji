---
name: taji-orderflow
description: "Order flow from a symbol's live book and tape: the liquidity heatmap, largest order, resting time, icebergs, prints, per-second delta, footprint, best bid and offer, the resting book, book imbalance, outside liquidity, liquidity walls, large lots, level strength, a book summed across crypto venues, and cumulative delta."
---

## taji-orderflow

Order flow from a symbol's live book and tape, stored once a binding streams it: `read get/taji-orderflow.<product>?symbols=future:ESZ26`. `depth` and `delta` rows are stamped at the start of the second they sum, `bbo` and `book` at the close they state.

- `depth`: the liquidity heatmap, one column a second: `price` and `value` (the second's peak resting size, both sides) with `step`, and `levels` and `venues` where the book states them. Add `&composite=1` (crypto alone) for every linked venue's book summed: `venues` names those in the column and `missing` those joined but not in it, so say so when `missing` is not null. Its `bid` and `ask` can cross, and no order is priced off it: the Ladder and every trading surface read one venue's book.
- `prints`: one row a print with `price`, `size` and `side` (1 buyer, -1 seller, 0 unknown), the kernel's side of the print (`trades.side`): the venue's where it states one, else the quote standing at it, else the tick rule; 0 where none decides.
- `delta`: one row a second with prints: `buy`, `sell`, `unknown` sizes, `delta` (`buy - sell`) and `gap`, the rows the feed dropped that second.
- `delta` and `footprint` also carry `tape`, the provider whose prints the row counts, and `sampled`, true where that tape is a conflated sample, not every print: say so when it is. A read reaching before the stream fills `prints`, `delta` and `footprint` from that tape's history, up to a day back.
- `largest`: the largest single order resting at each price, `price` and `value` per second as in `depth`.
- `resting`: seconds the oldest order at each price has rested, at the second's close, as in `depth`.
- `icebergs`: one row a second and price where an order was shown again after fills exhausted it, `price` and `size` (the size refilled).
- `bbo`: `bid` and `ask` at each close.
- `book`: the resting book at each close, `price` and `value`, bids positive and asks negative, and `size` each level's unsigned.
- `footprint`: one row a second with prints: per `price`, `value` and its `buy`, `sell` and `unknown` parts, and `gap`; add `&timeframe=5m` (intraday), `&every=<seconds>`, `&grid=session` or `&grid=range&from=…&to=…` for the sums per slice, with the kernel's figures: `row`, `poc`, `val`, `vah`, `volume`, `delta`, `max_delta`, `min_delta`, `delta_at`, `imbalance_buy`/`_sell`, `stack_buy`/`_sell`, `stacks_buy`/`_sell`. Words `row` (price step, 0 the tick), `imbalance` (3), `imbalance_min` (0, the mean cell) and `stack` (3) tune them.

Five studies of the resting book, one provider's, a row a second stamped at its start; every figure is null while the book is stale or lost:

- `book_imbalance`: `bid` and `ask` summed over the best `band` (10) levels a side, and `imbalance` = (bid - ask) / (bid + ask).
- `book_outside`: `bid_outside` and `ask_outside`, the size past `range_pct` (1) percent from the mid, and `bid_reach` and `ask_reach`, how far the read went (rows of `row_ticks` ticks).
- `book_walls`: each side's wall `bid`/`ask` with `bid_size`/`ask_size`, and `*_added`, `*_pulled` sizes at `*_added_at`, `*_pulled_at` against `window_s` (5) seconds back; 0 and null where no event. A pull is a cancel or a fill: do not call it a cancel.
- `book_lots`: each side's largest jump in one level's size still resting, `bid`/`ask`, `*_lot`, `*_age_s`, and `*_lots` tracked. Orders inside 100 ms at one price are one lot, and one spread over prices or frames is none.
- `book_strength`: each side's price where most traded past the fall of the shown size, `*_traded` and `*_refilled`, a second behind. Refill or new orders, not told apart, and wrong unmarked where book and tape are different venues'.

`min_volume` above 0 sets the outlier size (`book_walls`, `book_lots`) or the threshold (`book_strength`); at 0 it is computed, and under 10 levels a side walls and lots find none. Each number column is an alert operand with no script: `commit {route: "verb/desk/<id>/watches/add", body: {symbol: "crypto:BTC/USD", when: "above", of: {product: {name: "taji-orderflow.book_imbalance", column: "imbalance"}}, price: 0.5, interval: "1m"}}`.

`largest`, `resting` and `icebergs` ask for a book stated order by order, which Taji routes to a provider that builds one (Bitstamp for crypto; a future's, Databento's, is built but not routed until measured): with none they are refused, and the Largest order, Resting time and Icebergs layers draw nothing. `taji plugin dev` plays the fixture's order events as a by-order book, so they answer there. `resting` counts from when Taji first saw the order, so a snapshot's orders start at the snapshot.

The `cvd` script is the running sum of `delta`, reset at each session's first bar: `commit {route: "verb/desk/<id>/watches/add", body: {symbol: "future:ESZ26", when: "crosses", of: {indicator: {name: "cvd", params: {}, plot: "cvd"}}, price: 0}}`.
