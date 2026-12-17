---
name: taji-darkpool
description: "Off-exchange prints reported to a FINRA facility: large prints, their notional by price, and the off-exchange share of volume."
---

## taji-darkpool

Trades reported off-exchange to a FINRA facility. Not every such print is a dark-pool execution.

- `read get/taji-darkpool.prints?symbols=equity:AAPL&min_usd=1000000`: each off-exchange print of at least `min_usd` (default 1,000,000), with `price`, `size`, `notional` and `side` (1 buy, -1 sell, 0 not stated).
- `read get/taji-darkpool.levels?symbols=equity:AAPL`: the notional of those prints by price for the New York session, as `price` and `value` lists.
- `read get/taji-darkpool.share?symbols=equity:AAPL`: the off-exchange share of traded volume, a row a minute; prints that state no `off_exchange` count on neither side.
