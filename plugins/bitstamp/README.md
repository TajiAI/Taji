# Bitstamp

Bitstamp's public market data, with no account: a coin's orders one by one and its trades, off Bitstamp's WebSocket v2 and its REST order book.

## What you get

A crypto pair's live `depth`, built by the kernel from every resting order, and live `trades`, each print stating its aggressor, through the keyless source `bitstamp`. What it serves, cell by cell: [Bitstamp coverage](../../docs/reference/coverage/bitstamp.md). It serves no history: it declares no `from`, so the hub refuses an ask that carries one. A pair whose order book Bitstamp answers 404 is refused (404).

## Behaviour and limits

### The book against the order book

Measured 2026-12-10 by `depth_folds_to_the_order_book` in `tests/live.rs`: 20 s of BTC/USD through the source's own `depth` and `trades` streams, then a fresh REST order book; the session's order events, folded by id up to that book's `microtimestamp`, against it. In three runs, 15,107 to 16,494 order events: 40 of 40 of the top 20 levels a side matched, and the two books held as many orders (7,647 to 7,656); 15 to 17 prints, each with its aggressor.

### The order book's lag

When the REST book arrived, the socket had already sent events 37 to 462 ms past its `microtimestamp` (three runs; one earlier run 136 ms). A snapshot fetched as the subscriptions stand can predate them, losing the events between, so the session takes a snapshot only once some held event is at or before its `microtimestamp`, and fetches another until one is.

### The probe

Measured 2026-12-10 by the probe in `tests/live.rs`: one socket holding `live_orders_btcusd` and `live_trades_btcusd` for 60 s, and one REST `order_book/btcusd/?group=2` fetched once both subscriptions stood. Keyless:

```sh
cargo test -p taji-bitstamp --test live -- --ignored --test-threads=1 --nocapture
```

It runs the book check above too.

In the run: 28,873 order events (14,402 `order_created`), 76 trades, a snapshot of 7,696 orders.

### A trade against its maker's order event

The maker is the trade's order id resting in the book when the trade arrived (in the snapshot, or created earlier on the socket); its event is that id's `order_changed` or `order_deleted` nearest the trade's `microtimestamp`.

- 55 trades named one resting order: its `order_changed` (46) or `order_deleted` (9) arrived **after** the trade every time, 0 before. Arrival gap: min 0.6 ms, p50 6.6 ms, p90 13.7 ms, max 32.8 ms. The two carry the same `microtimestamp` (difference 0 in all 55).
- 21 trades named no single resting order (both or neither seen resting), not classified.

So the `depth` session sends a `Fill` of the trade's resting maker, at the trade's price and size, as the trade arrives, ahead of the order's own event. A trade naming no single resting order sends none.

### Aggressor

The docs give `type` as "0 - buy; 1 - sell" and do not say whose side. A taker buy lifts a resting sell above the mid:

| `type` | above / at / below mid | resting sell / resting buy |
|---|---|---|
| 0 | 45 / 0 / 0 | 45 / 0 |
| 1 | 0 / 0 / 10 | 0 / 10 |

`type` is the taker's side: 0 is a buy aggressor.

### The snapshot against `live_orders`

- Of the events received before the snapshot's reply, 17 were at or older than its `microtimestamp` and 208 newer; none arriving after the reply was at or older.
- Every order created at or before the snapshot's `microtimestamp` and not deleted by then was in it (9 of 9); none created after it (0 of 14,392), none deleted at or before it.

The snapshot is the book at its `microtimestamp`: buffered events newer than it apply on top, the rest are already in it, as the docs' `diff_order_book` recipe states for `group=1`.

### `order_changed` amounts

`amount_str` equalled `amount_at_create - amount_traded` in 48 of 75 `order_changed` events, not in 27. The decoder reads `amount_str` as the order's size now; why the other 27 differ was not measured.

## Open

- Whether `live_orders` ever skips an event: `pre_event_id` is not checked; a skip shows only as a book that differs from the order book.
- A pair with no event between the subscribe and the snapshot takes that snapshot as is.
- What the 27 `order_changed` events whose `amount_str` is not `amount_at_create - amount_traded` are (an amend is one guess).
- The 21 trades with no single resting order: whether a taker's limit order shows on `live_orders` before its trade.
- How many sockets one IP may hold: the docs state 1024 channels per connection, no connection ceiling.

## References

- [How it works](ARCHITECTURE.md): the vendor, the code and why it is built this way.
