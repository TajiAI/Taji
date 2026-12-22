# Coinbase: how it works

Coinbase Advanced Trade publishes market data on a public WebSocket, and Coinbase Exchange the same prints on a public REST endpoint. Taji takes two socket channels for crypto pairs: `level2`, folded into the whole book, whose best 1,000 levels a side are served as the hub product `depth`, and `market_trades`, served as live `trades`; and the REST prints, served as `trades` history. The plugin is one crate, `plugins/coinbase` (`taji-coinbase`), with one keyless data source and no venue or link form.

## The vendor

**Hosts.** `wss://advanced-trade-ws.coinbase.com`, the public market-data socket; one environment, no sandbox ([websocket-endpoints](https://docs.cdp.coinbase.com/coinbase-app/advanced-trade-apis/websocket/websocket-endpoints.md), fetched 2026-12-10). `https://api.exchange.coinbase.com`, the Exchange REST host, for `GET /products/<id>/trades` (README § Trade history reach).

**Auth.** None: "A JWT is not required" on the public host; the schemas call a JWT "optional here; recommended for connection reliability" (level2, market-trades, fetched 2026-12-10). Taji sends none. The REST prints need none either, but answer 400 "User-Agent header is required." to a request without one.

**Protocol.** JSON text frames ([websocket-overview](https://docs.cdp.coinbase.com/coinbase-app/advanced-trade-apis/websocket/websocket-overview.md), fetched 2026-12-10):

- A subscribe is `{"type": "subscribe", "product_ids": [...], "channel": "..."}`, one channel per message; an unsubscribe the same with `"type": "unsubscribe"`. A socket with no subscribe within 5 s is closed.
- "Most channels close within 60-90 seconds when no updates arrive. Subscribe to heartbeats to keep the connection open" (websocket-endpoints); `heartbeats` takes no `product_ids` and sends once a second.
- [`level2`](https://docs.cdp.coinbase.com/api-reference/advanced-trade-api/websocket/level2.md) arrives as channel `l2_data`: events of `type` `snapshot` then `update`, each with `product_id` and `updates[]` of `side` (`bid` or `offer`), `event_time`, `price_level` and `new_quantity`, "the updated size at a price level (not a delta); a value of "0" means the level can be removed".
- [`market_trades`](https://docs.cdp.coinbase.com/api-reference/advanced-trade-api/websocket/market-trades.md): events of `type` `snapshot` or `update`, `trades[]` of `trade_id`, `product_id`, `price`, `size`, `side` (`BUY` or `SELL`, "the maker's side of the trade") and `time`, batched over 250 ms.
- Every message carries `sequence_num`, "per-connection message sequence number; use it to detect dropped or out-of-order messages"; the overview's prose says per product, and the README's § Socket measured it per connection.

**REST prints.** Newest first, 1,000 rows a page, `after=<trade_id>` the rows below that id; each row `trade_id` (a number), `price`, `size`, `side` (lower case, the maker's, as the socket's) and `time`. Ids run consecutively from 1. The answer is cached 5 s (`cache-control: max-age=5`), so it trails the socket (README § Trade history reach, measured 2026-12-15).

**Stated limits.** 8 connection opens and 8 unauthenticated messages a second per IP ([websocket-rate-limits](https://docs.cdp.coinbase.com/coinbase-app/advanced-trade-apis/websocket/websocket-rate-limits.md), fetched 2026-12-10). No limit on products per socket or on book depth is stated.

### Offered, not read

What Taji reads, down to each field it fills, is [`docs/reference/coverage/coinbase.md`](../../docs/reference/coverage/coinbase.md).

| Offered | Channel | Source, fetched |
|---|---|---|
| A product's price as it changes; every 5 s with no best bid or ask | `ticker`; `ticker_batch` | websocket-endpoints, 2026-12-10 |
| Bars | `candles` | websocket-endpoints, 2026-12-10 |
| Product status | `status` | websocket-endpoints, 2026-12-10 |
| A print's `trade_id` | `market_trades` | market-trades, 2026-12-10: `trades` has no id column |
| The REST market-data APIs but trades, the order APIs, and the authenticated `user` channel | other hosts | websocket-overview, 2026-12-10: this plugin is keyless and data-only |

## Code map

- `plugins/coinbase/src/source.rs`: `Coinbase`, the `Source`, and `FACTS`; `open_ticks` is the entry point, refusing any ask but a crypto pair's `depth` or `trades`.
- `plugins/coinbase/src/stream.rs`: `run`, one socket's life: subscribe, relay, flush the book every 100 ms, redial.
- `plugins/coinbase/src/feed.rs`: `Feed`, one socket's messages decoded: the sequence check, the book fold, the prints and their aggressor.
- `plugins/coinbase/src/rest.rs`: `Rest`, the REST prints of a span: the cache wait, the id locate, the pages and their pace.
- `plugins/coinbase/src/offer.rs`: `OFFER`.
- `plugins/coinbase/src/lib.rs`: `Plugin::build`, `ID`, `HOST`, `product_id` (`BTC/USD` to `BTC-USD`).
- `plugins/coinbase/tests/live.rs`: the live suite, the aggressor probe, the trade history reach probe and the history read.

## How it plugs into Taji

**Composition.** `engine/crates/taji-open/src/lib.rs` adds `taji_coinbase::Plugin` after `ssga`; the `Ties` place `coinbase` in the keyless tail of each order and rank its streams 5, beside Alpaca's. `FACTS.seat` is `Seat::Keyless`, so the kernel seats it at boot with no link form.

**Traits.** `Source` alone. `seat` answers `Seated { history: None, live: None, kept: true }`; `probe` answers `None`; `read` answers a crypto pair's `trades` over `[from, to)` through `Rest::trades`, refusing anything else with `NoSource`; `open_ticks` spawns `stream::run` on the hub's runtime.

**`FACTS`** (`plugins/coinbase/src/source.rs`):

| Field | Value | What the hub does with it |
|---|---|---|
| `reads` | `(Crypto, Depth, Live)`, `(Crypto, Trades, Live)`, `(Crypto, Trades, History)` | routes those asks here |
| `fills` | depth `side`, `price`, `size`; trades `size`, `delayed`, `aggressor` | held by `feed.rs`'s decode tests through `assert_fills` |
| `book` | crypto, `levels: 1000`, `venues: None` | `LEVELS`, as deep as Kraken's book; Coinbase has no ISO 10383 MIC in the docs read |
| `bars_cap` | `CAP`, no classes | no bars: the walk never asks it |
| `offer` | `OFFER` | `data/coverage` |

| Taji surface | Vendor call | File |
|---|---|---|
| `/ws/live` `depth` of `crypto:BTC/USD` | subscribe `level2` of `BTC-USD`, and `heartbeats` | `stream.rs`, `feed.rs` |
| `/ws/live` `trades` of `crypto:BTC/USD` | subscribe `market_trades` of `BTC-USD`, and `heartbeats` | `stream.rs`, `feed.rs` |
| `get/trades` of `crypto:BTC/USD` over a span | `GET /products/BTC-USD/trades?limit=1000&after=<id>`, each page of the span | `source.rs`, `rest.rs` |
| any other class or product | none: `NoSource` | `source.rs` |

**One message's path.** A `depth` stream of `crypto:BTC/USD`: the hub calls `open_ticks`, which builds a `Feed` on `level2` and spawns `run`. `session` dials the host, subscribes `level2` of `BTC-USD` and `heartbeats`, and reads. Each text frame goes to `Feed::take`: an `l2_data` snapshot clears and fills the `PriceBook` (`taji_plugin::vendor::book`), each update sets a level, a zero removes one. Every 100 ms `Feed::flush` sends the best 1,000 levels of each side as one `TickEvent::Batch` of `depth` rows, best level first, stamped with the last message's `timestamp`, if it changed since the last flush.

## Why it is built this way

- **A frame per 100 ms, not per message.** A frame per `level2` message at Coinbase's message rate is too many rows to build. A changed book is sent at most every 100 ms, an unchanged one not at all.
- **The best 1,000 levels a side, not the whole book.** BTC-USD's book held 38,830 levels (README § Socket), too many rows to send ten times a second. The `PriceBook` keeps them all, so the next level is there when a better one goes.
- **A gap resubscribes the book.** A dropped `level2` message leaves the book wrong at an unknown level, so a `sequence_num` past the last + 1 clears it, sends nothing until a new snapshot, and resubscribes. A lower number is dropped, as the overview allows. A gap on `market_trades` loses its prints, which nothing re-sends; it is logged.
- **The aggressor is the side opposite `side`.** The docs call `side` the maker's, and the probe measured it so (README § Aggressor).
- **A snapshot's prints are not streamed.** They traded before the stream opened; `trades` live is what happens next.
- **One socket per stream.** Coinbase advises separate sockets for busy products (websocket guide, 2026-12-10), and it keeps the session a function of one `Feed`. The cost is one open per stream under the 8-a-second limit.
- **A dropped socket redials,** 1 s doubling to 30 s, starting over once a session served; the new session takes a new snapshot. A socket silent for 10 s, ten missed heartbeats, is taken as dropped.
- **An error before any row refuses the stream** (`Refused`, 404), since redialing would ask the same again; after rows it is a drop.
- **A span is two ids, then its pages at once.** The endpoint pages by id, not time, so `Rest::locate` finds the first id at `from` and at `to`: a page centred on the secant between the nearest ids known on either side, until the two are adjacent. The ids located and each page's first and last are kept per pair, so the next piece of a walk back ends on an id already known and asks one probe for its start. The pages between are then asked together: ids run consecutively, so each page's `after` is known.
- **A read answers at most 10,000 rows,** ascending from `from`, and says `clamped`: the hub drops the last second and pages on from it. Unbounded, each hub page after a clamp would fetch the rest of the span again.
- **One limiter a process: 6 requests a second.** 6 drew no 429 and 8 did (README). A 429 or a 5xx is asked again after 1 s, three times; the 5xx because the reach probe met HTTP 500 now and then, which a retry served.
- **A span ending within 6 s of now waits until 6 s past its end,** at most 7 s: the REST answer is cached 5 s, so before then it lacks the socket's last prints, and the walk records what it reads.
- **REST rows are decoded by the socket's decode.** A REST row carries the socket trade's `price`, `size`, `time` and maker's `side` (lower case), so both become prints through `feed::print`; a REST print is taken at its own instant.

## Constraints and limits

- **Symbology.** Class `crypto` alone; Taji's `BTC/USD` is Coinbase's `BTC-USD`.
- **Rate.** Each stream opens one socket and sends two messages; numbers in README § Socket.
- **Delay.** None: every print is `delayed: false`, the public feed being real time.
- **History.** `trades` alone; `depth` is live only. A read is as fast as the vendor's pages: a 5-minute BTC-USD span an hour back, 3,000 to 4,600 prints, read in 12 to 24 s on 2026-12-15, the vendor answering a page in 0.2 to 6 s.

## Examples

`tests/live.rs` on 2026-12-10 (README § Socket and § Aggressor):

```text
CELL coinbase crypto depth PASS 85 frames, 38830 levels 2026-12-10T21:42:08Z
CELL coinbase crypto trades PASS 101 prints 2026-12-10T21:42:18Z
coinbase side probe, 60 s of BTC-USD: BUY: 21 above mid, 0 at mid, 259 below mid; SELL: 375 above mid, 0 at mid, 104 below mid; sequence skips 0
```

## Testing

- **Offline:** `cargo test -p taji-coinbase` decodes frames shaped as the level2 and market-trades schemas, figures made up: the snapshot and updates as one frame per change, a deep book cut to its best levels and refilled as one goes, an update before a snapshot dropped, a sequence gap resubscribing, prints with their aggressor, a snapshot's and another pair's prints dropped, the fills held to `FACTS`. Against a local server paging a made-up tape: a span answered ascending and whole in six requests, the next piece back in four, a span past 10,000 rows answered `clamped`, a span ending within 6 s waiting for the cache, a 429 retried.
- **Against Coinbase, keyless:** `cargo test -p taji-coinbase --test live -- --ignored --test-threads=1` streams BTC-USD's `depth` and `trades` for 10 s each through `stream::run`, `side_probe` measures the aggressor, `trade_history_reach` how far and fast the REST prints page (README § Trade history reach; some minutes and several hundred requests), and `trade_history_read` reads a 5-minute span an hour ago through `Rest` and holds it equal to the endpoint walked page by page (`cargo test -p taji-coinbase --test live trade_history_read -- --ignored --exact`); SKIP when the host is unreachable.

## References

Fetched 2026-12-10.

- [WebSocket overview](https://docs.cdp.coinbase.com/coinbase-app/advanced-trade-apis/websocket/websocket-overview.md)
- [WebSocket endpoints](https://docs.cdp.coinbase.com/coinbase-app/advanced-trade-apis/websocket/websocket-endpoints.md)
- [WebSocket rate limits](https://docs.cdp.coinbase.com/coinbase-app/advanced-trade-apis/websocket/websocket-rate-limits.md)
- [WebSocket best practices](https://docs.cdp.coinbase.com/coinbase-app/advanced-trade-apis/guides/websocket.md)
- [level2](https://docs.cdp.coinbase.com/api-reference/advanced-trade-api/websocket/level2.md), [market_trades](https://docs.cdp.coinbase.com/api-reference/advanced-trade-api/websocket/market-trades.md), [heartbeats](https://docs.cdp.coinbase.com/api-reference/advanced-trade-api/websocket/heartbeats.md)
- [Measured behaviour](README.md#behaviour-and-limits) and [what is unmeasured](README.md#open).
- [Write a compiled-in provider](../../docs/plugins/provider.md).
