# Kraken: how it works

Kraken is a crypto exchange whose public WebSocket v2 needs no key. Taji reads two of its socket's channels and serves them as the hub products `depth` and `trades` of a crypto pair, and reads its REST trades as a span of past `trades`. The plugin is one crate, `plugins/kraken`, with one keyless data source and no venue, link form or bars.

## The vendor

**Host.** `wss://ws.kraken.com/v2` and `https://api.kraken.com`, one environment, no sandbox.

**Auth.** None: the public channels take no key or token.

**API family.** WebSocket v2, JSON text frames; REST `GET /0/public/Trades` for past prints. A subscribe is `{"method":"subscribe","params":{"channel":…,"symbol":[…]}}`; each symbol gets its own acknowledgement, and a refusal is `success: false` with an `error`. A `heartbeat` frame arrives about once a second.

**`book`** ([page](https://docs.kraken.com/api/docs/websocket-v2/book), fetched 2026-12-10). `depth` is one of 10, 25, 100, 500, 1000. A `snapshot` then `update`s, each level `{price, qty}`, `qty` 0 removing it. Each frame carries a CRC32 `checksum`, over the top 10 levels whatever the depth ([guide](https://docs.kraken.com/api/docs/guides/spot-ws-book-v2), fetched 2026-12-10): the top 10 asks low to high then the top 10 bids high to low, each price then quantity written as the server sent it with the point and leading zeros removed and the trailing zeros kept. After each update the book is cut to the subscribed depth, since a level pushed out of scope is not sent a `qty` 0.

**`trade`** ([page](https://docs.kraken.com/api/docs/websocket-v2/trade), fetched 2026-12-10). Each trade is `{symbol, side, price, qty, ord_type, trade_id, timestamp}`; `side` is "the side of the taker order". A subscription takes an optional `snapshot` of the last 50 trades, which Taji does not ask.

**`GET /0/public/Trades`** (measured 2026-12-15, README § Trade history reach). `pair`, `since` (seconds or ns, inclusive) and `count` (at most 1,000); oldest first, each row `[price, volume, time, "b"|"s", "m"|"l", misc, trade_id]` with `time` in float seconds, and `last` (ns) the next `since`. A page's first row repeats the last of the page before. Too many asks is HTTP 200 with `EGeneral:Too many requests`; an unknown pair `EQuery:Unknown asset pair`.

**Stated limits.** None was read for connections or messages; the REST refuses after about 60 fast asks and never at one a second (measured).

### Offered, not read

| Offered | Channel | Source, fetched |
|---|---|---|
| Ticker | `ticker` | the channel list beside [the book page](https://docs.kraken.com/api/docs/websocket-v2/book), 2026-12-10 |
| Candles (OHLC) | `ohlc` | same list |
| Pair facts: precisions, tick and lot sizes | `instrument` | same list |
| Orders (Level 3) | `level3` | same list |
| Trading and account channels | `add_order`, `executions`, … | same list |

## Code map

- `plugins/kraken/src/source.rs`: `FACTS` and the `Source` impl `Kraken`. `open_ticks` is the entry: it spawns one `stream::run` per ask.
- `plugins/kraken/src/stream.rs`: the socket. One session subscribes, folds frames, emits the book every 100 ms when changed, resubscribes on a checksum mismatch; `run` redials with backoff.
- `plugins/kraken/src/rest.rs`: the REST prints. `Rest::trades` pages a span by `since`, drops each page's repeated row by `trade_id`, stops at `CAP` (10,000) as clamped, paces one ask a second and retries a busy answer; `shared` is the process's one client. Its unit tests run against a loopback fake under a paused clock.
- `plugins/kraken/src/decode.rs`: pure frame handling: `fold` (a `book` frame into a `PriceBook` and its checksum check), `checksum`, `trades`, and `print`, the one print builder the socket and the REST share. Its unit tests run on the guide's example and made-up trades.
- `plugins/kraken/src/offer.rs`: `OFFER`.
- `plugins/kraken/src/lib.rs`: `Plugin::build`, `ID`, `URL`, `LEVELS`, `provider`.
- `plugins/kraken/tests/live.rs`: the live suite, the trade history reach probe and `trade_history_read`.
- `engine/crates/taji-plugin/src/vendor/book.rs`: the shared `PriceBook`, which Alpaca's crypto book also folds into.

## How it plugs into Taji

**Composition.** `engine/crates/taji-open/src/lib.rs` adds `taji_kraken::Plugin` after `ssga::Plugin`; `Ties.seat`, `listed` and `board` place `kraken` after `ssga`. `FACTS.seat` is `Seat::Keyless`, so the kernel lists it as linked everywhere and the harness switches it off by default.

**Traits.** `Source` alone: `seat` answers `Seated { history: None, live: None, kept: true }`, `probe` answers `None`, `read` answers a crypto `trades` span through the provider's gate (any other ask refused), and `open_ticks` is the stream.

**`FACTS`** (`plugins/kraken/src/source.rs`):

| Field | Value | What the hub does with it |
|---|---|---|
| `reads` | `(Crypto, Depth, Live)`, `(Crypto, Trades, Live)`, `(Crypto, Trades, History)` | the live reads and the `trades` span routed here |
| `fills` | depth `side`, `price`, `size`; trades `size`, `aggressor` | the optional columns the decoders fill (held by `decode`'s tests) |
| `book` | `(Crypto, levels 1000, no venues)` | the depth scope coverage states |
| `bars_cap` | `CAP`, no classes | the bars walk asks only a source with a bars row, so none is asked; coverage says it serves no bars |
| `offer` | `OFFER` | what `data/coverage` says Kraken offers |

| Taji surface | Vendor message | File |
|---|---|---|
| a live `depth` of `crypto:BTC/USD` | subscribe `book`, depth 1000 | `plugins/kraken/src/stream.rs` |
| a live `trades` of `crypto:BTC/USD` | subscribe `trade` | `plugins/kraken/src/stream.rs` |
| a `trades` span of `crypto:BTC/USD` | `GET /0/public/Trades?pair=BTC/USD&since=…&count=1000`, page after page | `plugins/kraken/src/rest.rs` |

**One book message, from the wire to the client.** The hub calls `Kraken::open_ticks` with a `TickAsk`; it spawns `stream::run`, which dials, subscribes and waits for the `snapshot`. `decode::fold` folds each frame into the `PriceBook` and checks the checksum; a match marks the book changed. On each 100 ms tick with a changed book, `PriceBook::rows` builds the whole book as `depth` rows, `reference::depth::to_batch` makes one frame, and `TickTx::send` sends it as `TickEvent::Batch`. A trade message is decoded to `TickEvent::Trade`s at once, `side` as the aggressor.

## Why it is built this way

- **The book is emitted on a clock, not per message.** A 1,000-level book per frame is 2,000 rows to build; a busy pair sends hundreds of messages a second. Emitting at most every 100 ms, and only if it changed, bounds the work and still sends a whole book each time.
- **A checksum mismatch resubscribes.** A wrong book is worse than a late one. The book is cleared and not emitted until the fresh snapshot arrives; updates in between are ignored.
- **Numbers are read as text.** The checksum hashes the trailing zeros the server wrote (`0.10000000`), which a float loses. `RawValue` keeps the text and `Decimal` keeps its scale; Rust's `Decimal` display writes it back with no exponent.
- **The aggressor is Kraken's `side`.** The page states the taker and the keyless probe in the plugin README agrees with it against the book.
- **A `PriceBook` accessor pair, `top` and `trim`.** `rows()` builds every level and cannot serve a 10-level hash per message, and a depth-1000 book needs cutting after each update. Both live on the shared book, with tests.
- **One socket per ask.** Simplest; it spends connections (README Open).
- **A span stops at 10,000 prints, `clamped`.** The hub drops a clamped answer's last second and asks again from it; an unbounded read would fetch the rest of the span from Kraken on every such page.
- **One ask a second, a process.** Kraken refuses some 60 fast asks and never one a second; the pace is the REST client's, shared by every read.
- **No lag wait.** Kraken's REST lag behind its socket is unmeasured, so a span ending now is answered as the REST has it.
- **A product, not a route.** Clients see `depth` and `trades`, never a Kraken path ([ADR 0004](../../docs/decisions/0004-capabilities-through-the-hub.md)).

## Constraints and limits

- **Symbology.** A pair is spelled `BTC/USD`, as Kraken's v2 does; a symbol Kraken does not list is refused `404` (`Refused`), any other failed subscribe is a `Lapsed`.
- **Class.** Crypto only; any other class or product is `VendorError::NoSource`.
- **A dropped socket** redials with a 1 s to 30 s backoff, the first book after it a new snapshot.
- **Silence.** No frame in 30 s redials.
- The measured numbers are in the [plugin page](README.md#behaviour-and-limits).

## Examples

The documented frames the decode tests read are Kraken's own examples (the guide's `BTC/USD` snapshot and its checksum); no live capture of a message is kept, since no vendor value enters the tree. The probe's output is in the [plugin page](README.md#behaviour-and-limits).

## Testing

- `cargo test -p taji-kraken`: decode, checksum, fills and the REST paging, clamp, pace and retry, offline.
- `cargo test -p taji-plugin --features vendor book`: the `PriceBook` accessors.
- `cargo test -p taji-kraken --test live -- --ignored --test-threads=1`: 10 s of `BTC/USD`, the aggressor probe, the trade history reach probe (some minutes, a few hundred requests) and `trade_history_read`, a 5-minute span an hour ago equal to the endpoint's rows; no key.

## References

- [Book (Level 2)](https://docs.kraken.com/api/docs/websocket-v2/book), fetched 2026-12-10.
- [Book checksum (WebSocket v2)](https://docs.kraken.com/api/docs/guides/spot-ws-book-v2), fetched 2026-12-10.
- [Trades](https://docs.kraken.com/api/docs/websocket-v2/trade), fetched 2026-12-10.
- REST `GET /0/public/Trades`: its shape and limits as measured 2026-12-15 (README § Trade history reach).
