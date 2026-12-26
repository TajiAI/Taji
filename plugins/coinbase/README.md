# Coinbase

Coinbase's public market data, with no account: a coin's order book and its trades, live off Coinbase Advanced Trade.

## What you get

A crypto pair's live `depth`, the best 1,000 levels a side, and its `trades`, live and over a past span, each print stating its aggressor, through the keyless source `coinbase`. What it serves, cell by cell: [Coinbase coverage](../../docs/reference/coverage/coinbase.md).

## Behaviour and limits

Measured 2026-12-10 (M) by `tests/live.rs` against `wss://advanced-trade-ws.coinbase.com`, except where an entry names a vendor page (P).

### Socket

- **No auth.** Public channels take no JWT (P, websocket-endpoints).
- **Limits.** "WebSocket connections and unauthenticated messages are each limited to 8 per second per IP" (P, websocket-rate-limits). Taji opens one socket per streamed pair and product and sends two messages on it (its channel, `heartbeats`), plus two on each book resubscribe.
- **Book.** `level2` sent BTC-USD's whole book: 38,830 levels in the last frame of a 10 s run (M). The source keeps the whole book and sends its best 1,000 levels a side as one `depth` frame at most every 100 ms, only when the book changed: 85 frames in 10 s (M).
- **Prints.** `market_trades` sent 101 BTC-USD prints in 10 s (M). Its `snapshot` event, the prints before the subscribe, is not streamed.
- **Sequence.** `sequence_num` counted one per message across `level2`, `market_trades` and `heartbeats` on one socket: no skip in three 60 s runs (M), so it is the connection's, as the schema says, not per product, as the overview's prose says (P).

### Aggressor

The docs call `market_trades.side` "the maker's side of the trade" (P, market-trades, 2026-12-10). The probe holds `level2`, `market_trades` and `heartbeats` on one socket for 60 s of BTC-USD and places each print against the book's mid as it stood when the print arrived; a taker buy lifts the ask, so it prints above the mid:

```sh
cargo test -p taji-coinbase --test live -- --ignored --test-threads=1 --nocapture side_probe
```

| Run, 2026-12-10 | `side` `BUY` above / below mid | `side` `SELL` above / below mid |
|---|---|---|
| 1 | 55 / 205 | 282 / 96 |
| 2 | 21 / 259 | 375 / 104 |
| 3 | 110 / 403 | 173 / 121 |

No print sat at the mid. `BUY` prints below the mid and `SELL` above it, so `side` is the maker's: a print's aggressor is the side opposite it (`BUY` is a taker sell). The minority in each row is, by inference and not measured, the book moving between the print and its message, which batches 250 ms of prints (P).

### Trade order

The socket's `market_trades` lists a message's trades newest first, as the REST prints are: on 2026-12-25, 49 of 49 BTC-USD messages with more than one trade did, and in 30 of them the last one listed was not at the newest price. The source sends a message's trades oldest first, by `trade_id`, so the last one sent is the last price.

### Trade history reach

The source reads a pair's past `trades` over a span off these REST prints, oldest first: at most 10,000 prints a read, answered `clamped` past that so the hub asks the rest; at most 6 requests a second, a 429 waited out 1 s; and a span ending within 6 s of now waits until 6 s past its end, at most 7 s, since the answer is cached 5 s. What the prints give, measured 2026-12-15 about 02:45 UTC for BTC-USD, so 2 h 45 min after 00:00 UTC, where the `session` anchor of a spot coin starts:

```sh
cargo test -p taji-coinbase --test live trade_history_reach -- --ignored --exact --nocapture
```

`GET https://api.exchange.coinbase.com/products/BTC-USD/trades?limit=1000&after=<trade_id>`, newest first:

| Measure | Result |
|---|---|
| Oldest reachable | trade id 1, 2014-12-01 |
| Rows a page | 1,000 at most |
| Cursor | `after` a trade id; ids run consecutively (no break in 159,000 rows), so pages can be asked at once |
| To 00:00 UTC, one page at a time | 148 to 159 pages, 19 MB, 42 to 303 s (0.5 to 3.8 pages/s, four runs) |
| To 00:00 UTC, 8 asks a second at once | 154 to 159 pages, 28 to 35 s, 356 to 449 refusals retried after 1 s |
| Last hour, one page at a time | 49 to 52 pages, 6 MB, 13 to 116 s |
| Previous UTC day | 1,358,789 trades, 1,359 pages: about 4 min at 6 pages/s (derived, not walked) |
| Rate, 15 s each | 6 pages/s: no 429; 8 pages/s: 26 of 120 answered 429 |
| Server errors | HTTP 500 now and then, up to 12 in a walk; a retry served the page |
| Against the socket | `trade_id`, price, size and `side` (the maker's) equal on every print found on both |
| Behind the socket | `cache-control: max-age=5`: 3 s after the last socket print, the newest page lacked up to 21 of them |
| Stamps | microseconds |

Advanced Trade's `GET https://api.coinbase.com/api/v3/brokerage/market/products/BTC-USD/ticker?limit=&start=&end=` also answers with no key: 1,000 rows at most (1,001 answers 500), the newest of the span, which covered 56 s of 00:00 to 01:00.

## Open

- How many sockets one IP may hold open at once: the docs state a rate of opens, not a ceiling.
- The `error` message's shape on this host is undocumented; the source reads its `message` and refuses a stream that errs before it served a row.

## References

- [How it works](ARCHITECTURE.md): the vendor, the code and why it is built this way.
