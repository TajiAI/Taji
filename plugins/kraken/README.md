# Kraken

Kraken's free public crypto feed, with no account: the live order book to 1,000 levels a side and every trade with the side that took it.

## What you get

A live `depth` and `trades` of a crypto pair (`BTC/USD`), and its past `trades` over a span, keyless, through the `kraken` source. What it serves, cell by cell: [Kraken coverage](../../docs/reference/coverage/kraken.md). It serves no bars or quotes.

## Use

1. Nothing to link: the source needs no account or key.
2. Stream a pair's book or prints as any live read: `crypto:BTC/USD`'s `depth` or `trades`.
3. To stop Taji reading Kraken's feed, turn the source off in Connections.

## Behaviour and limits

Measured 2026-12-10 (M), except where an entry names a vendor's page (P) read the same day.

`wss://ws.kraken.com/v2`. **No auth.** One socket per ask, redialled with a 1 s to 30 s backoff when it drops or is silent 30 s (Kraken's `heartbeat` beats about once a second). No rate limit was read or measured; each ask opens its own socket, so a pair's `depth` and `trades` are two.

**`depth`** (P: [book](https://docs.kraken.com/api/docs/websocket-v2/book), [book checksum](https://docs.kraken.com/api/docs/guides/spot-ws-book-v2)). Subscribed at `depth` 1000, the vendor's largest. A snapshot resets the book; an update sets each level's size, a zero size removing it; the book is cut to 1,000 levels a side. Each update's CRC32 `checksum`, over the top 10 asks then bids as the guide defines it, is checked: a mismatch drops the book and resubscribes for a fresh snapshot. The guide's worked example hashes to its stated `3310070434` (a unit test). The book is emitted whole as `depth` rows, level 0 the best, every 100 ms and only if it changed. Kraken states no order count per level and no venue code. M: `BTC/USD` filled 2,000 rows (1,000 a side) and sent 90 to 92 books in 10 s.

**`trades`** (P: [trade](https://docs.kraken.com/api/docs/websocket-v2/trade)). Kraken's `side` is "the side of the taker order"; it fills the aggressor. A subscription takes no snapshot, so no past print is replayed as live. Several trades may share one message.

**The aggressor probe.** Kraken's page states the taker; this checks it against the book. For 60 s of `BTC/USD`, each print is set against the latest book emitted before it: a taker buy should print at or above the book's mid, a taker sell at or below it.

```sh
cargo test -p taji-kraken --test live trade_side_is_the_taker -- --ignored --test-threads=1 --nocapture
```

| Run (2026-12-10) | Trades | Buys | Buys at or above mid | At or above the ask | Sells | Sells at or below mid | At or below the bid |
|---|---|---|---|---|---|---|---|
| 1 | 51 | 40 | 35 | 35 | 11 | 9 | 9 |
| 2 | 50 | 39 | 35 | 34 | 11 | 6 | 6 |
| 3 | 189 | 140 | 115 | 84 | 49 | 49 | 49 |
| 4 | 97 | 46 | 46 | 46 | 51 | 45 | 45 |

A maker's side would put those shares near zero; they are 82 %, 87 % and 94 % of all trades in runs 2 to 4, and the aggressor is set on that evidence. A print short of the book is the book already holding its fill (a book is emitted up to 100 ms late). Runs 1 and 2 failed the test's first bar, nine in ten per side, which was too strict for that lag; the bar is now three in four of all trades, and runs 3 and 4 ran under it.

**Past `trades`.** A span is read off the REST below, oldest first, at most 10,000 prints a read, past which the answer is `clamped` and the hub pages on. One ask a second for the process; an `EGeneral:Too many requests` is asked again after 2 s, three times. No wait for the REST to catch up with the socket: its lag is unmeasured.

**Live test.** `cargo test -p taji-kraken --test live -- --ignored --test-threads=1` streams `BTC/USD` for 10 s (books at most one per 100 ms, uncrossed, at most 2,000 rows), runs the probe above and the reach probe below, and reads a 5-minute span an hour ago against the endpoint's own rows (`trade_history_read`). Without `ws.kraken.com` it prints SKIP.

### Trade history reach

What the keyless REST prints give, measured 2026-12-15 about 02:40 UTC for XBT/USD, so 2 h 40 min after 00:00 UTC, where the `session` anchor of a spot coin starts:

```sh
cargo test -p taji-kraken --test live trade_history_reach -- --ignored --exact --nocapture
```

`GET https://api.kraken.com/0/public/Trades?pair=XBTUSD&since=<seconds or nanoseconds>`, oldest first, with no end word:

| Measure | Result |
|---|---|
| Oldest reachable | trade id 1, 2013-10-06 |
| Rows a page | 1,000 at most |
| Cursor | the answer's `last` as the next `since`; each page repeats the row before it (no id skipped), so drop repeats by `trade_id` |
| To 00:00 UTC, one page at a time | 19 pages, 18,032 rows, 1.2 MB, 3.9 s |
| Last hour | 7 pages, 6,202 rows, 0.4 MB, 1.6 s |
| Previous UTC day | 169 pages, 11.6 MB, 174 s |
| Rate | the first `EGeneral:Too many requests` (HTTP 200, no 429) after 35 pages of the day's walk in 7.9 s, some 60 requests in all; one a second then drew none; 2 to 16 a second for 3 s drew none |
| Against the socket | `trade_id`, price, size and side (the taker's) equal on 48 of 48 prints |
| Stamps | seconds as a float, to under a microsecond |

## Open

- Each ask holds its own socket; one socket for every held pair would spend fewer connections, and Kraken's connection limits were not read.
- The probe's sells are few in a minute of `BTC/USD`; a longer or busier run would tighten it.
- `ticker`, `ohlc` (candles) and `instrument` are offered and unbuilt; so is a `quotes` read off the book's top.

## References

- [How it works](ARCHITECTURE.md): the vendor, the code and why it is built this way.
