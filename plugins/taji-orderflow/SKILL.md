---
name: taji-orderflow
description: "Order flow from a symbol's live book and tape: the liquidity heatmap, prints, per-second delta, best bid and offer, the resting book, and cumulative delta."
---

## taji-orderflow

Order flow from a symbol's live book and tape, stored once a binding streams it: `read get/taji-orderflow.<product>?symbols=future:ESZ26`. `depth` and `delta` rows are stamped at the start of the second they sum, `bbo` and `book` at the close they state.

- `depth`: the liquidity heatmap, one column a second: `price` and `value` (the second's peak resting size, both sides) with `step`, and `levels` and `venues` where the book states them.
- `prints`: one row a print with `price`, `size` and `side` (1 buyer, -1 seller, 0 unknown), the kernel's side of the print (`trades.side`): the venue's where it states one, else the quote standing at it, else the tick rule; 0 where none decides.
- `delta`: one row a second with prints: `buy`, `sell`, `unknown` sizes, `delta` (`buy - sell`) and `gap`, the rows the feed dropped that second.
- `bbo`: `bid` and `ask` at each close.
- `book`: the resting book at each close, `price` and `value`, bids positive and asks negative.
- `footprint`: one row a second with prints: per `price`, `value` and its `buy`, `sell` and `unknown` parts, and `gap`; add `&timeframe=5m` (intraday) for the sums per chart bar.

The `cvd` script is the running sum of `delta`, reset at each session's first bar: `commit {route: "verb/desk/<id>/watches/add", body: {symbol: "future:ESZ26", when: "crosses", of: {indicator: {name: "cvd", params: {}, plot: "cvd"}}, price: 0}}`.
