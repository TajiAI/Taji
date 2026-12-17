# Bitstamp: how it works

Bitstamp publishes every resting order's life on a public WebSocket channel, and the whole book with order ids on a public REST endpoint. Taji takes a crypto pair's orders as order events, so the kernel builds the book (`docs/plugins/provider.md` § "Send a by-order book"), and its trades as `trades`. The plugin is one crate, `plugins/bitstamp` (`taji-bitstamp`). What Taji reads, down to each field it fills, is [`docs/reference/coverage/bitstamp.md`](../../docs/reference/coverage/bitstamp.md).

## The vendor

**Host.** `wss://ws.bitstamp.net` ([WebSocket API v2](https://www.bitstamp.net/websocket/v2/), fetched 2026-12-10); REST `https://www.bitstamp.net/api/v2/` ([HTTP API](https://www.bitstamp.net/api/), fetched 2026-12-10). The WebSocket page serves its text only to a browser that runs its script.

**Auth.** None for public channels and the order book.

**Protocol** (websocket/v2, fetched 2026-12-10):

- Subscribe: `{"event": "bts:subscribe", "data": {"channel": "<channel>"}}`; the server answers `bts:subscription_succeeded` with the channel. A market is the pair lowercased without its slash (`btcusd`).
- `live_orders_<market>`: events `order_created`, `order_changed`, `order_deleted`; `data` holds `id`, `amount`, `amount_str`, `amount_at_create`, `amount_traded`, `price`, `price_str`, `order_type` (0 buy, 1 sell), `order_subtype`, `datetime`, `microtimestamp` ("order action timestamp represented in microseconds"), `is_liquidation`. Top-level `event_id` and `pre_event_id` chain the events; a `pre_event_id` other than the last `event_id` is a gap, a null one a server restart.
- `live_trades_<market>`: event `trade`; `data` holds `id`, `amount`, `amount_str`, `price`, `price_str`, `type` ("0 - buy; 1 - sell"), `timestamp`, `microtimestamp`, `buy_order_id`, `sell_order_id`.
- `bts:heartbeat` is answered in kind; `bts:request_reconnect` asks a reconnect within seconds; a connection lives at most 90 days and holds at most 1024 channels.
- `POST /api/v2/order_data/` returns up to 1000 missed `live_orders` events from an `event_id`, kept 30 days.

**Order book** (api, `#tag/Order-book`, fetched 2026-12-10): `GET /api/v2/order_book/{market_symbol}/?group=2`, "orders with their order ids are not grouped at same price": `timestamp`, `microtimestamp`, `bids` and `asks`, each entry `[price, amount, order_id]`, all text, best first. Order ids fit `u64`, so none is interned.

**Stated limits** (api, `#section/Request-limits`, fetched 2026-12-10): 400 requests a second, 10,000 per 10 minutes.

### Offered, not read

| Offered | Channel | Source, fetched |
|---|---|---|
| The top 100 levels, by price or by order | `order_book_<market>`, `detail_order_book_<market>` | websocket/v2, 2026-12-10 |
| Changed price levels, full depth | `diff_order_book_<market>` | websocket/v2, 2026-12-10: `live_orders` gives the same book by order |
| Missed order events | `POST /api/v2/order_data/` | websocket/v2, 2026-12-10: a gap redials into a fresh snapshot instead |
| Funding rates, announcements, private channels | other channels | websocket/v2, 2026-12-10: keyless and data-only |
| A print's `id` | `live_trades` | websocket/v2, 2026-12-10: `trades` has no id column |
| The event chain | `event_id`, `pre_event_id` on `live_orders` | websocket/v2, 2026-12-10: not checked (README § Open) |

## Code map

- `plugins/bitstamp/src/source.rs`: `Bitstamp`, the `Source`, and `FACTS`; `open_ticks` is the entry point, refusing any ask but a crypto pair's `depth` or `trades`; the hub refuses a `from` first, since `FACTS` declares none.
- `plugins/bitstamp/src/stream.rs`: `run`, one socket's life per stream: the by-order session (`orders`, its `Book`), the prints (`prints`), the heartbeat, the redial.
- `plugins/bitstamp/src/decode.rs`: `order` (`live_orders` to `Add`, `Modify`, `Remove`), `snapshot` (the order book to `Clear` and an `Add` per order, `last` on the final one), `trade` (a print with its aggressor and both order ids).
- `plugins/bitstamp/src/offer.rs`: `OFFER`.
- `plugins/bitstamp/src/lib.rs`: `Plugin::build`, `ID`, `HOST`, `URL`, `REST`, `order_book_url`, `market` (`BTC/USD` to `btcusd`).
- `plugins/bitstamp/tests/session.rs`: both streams against a loopback socket and order book.
- `plugins/bitstamp/tests/live.rs`: the book check and the probe.

## How it plugs into Taji

**Composition.** `engine/crates/taji-open/src/lib.rs` adds `taji_bitstamp::Plugin` after `kraken`; the `Ties` place `bitstamp` after `kraken` in the keyless tail of each order and rank its streams 5. `FACTS.seat` is `Seat::Keyless`, so the kernel seats it at boot with no link form.

**Traits.** `Source` alone. `seat` answers `Seated { history: None, live: None, kept: true }`; `probe` answers `None`; `read` refuses with `NoSource`; `open_ticks` spawns `stream::run` on the hub's runtime.

**`FACTS`** (`plugins/bitstamp/src/source.rs`):

| Field | Value | What the hub does with it |
|---|---|---|
| `reads` | `(Crypto, Depth, Live)`, `(Crypto, Trades, Live)` | routes those live asks here |
| `fills` | depth `side`, `price`, `size`; trades `size`, `delayed`, `aggressor` | `count` and the book's other columns are the kernel's |
| `book` | crypto, `levels: None`, `venues: None` | every resting order |
| `by_order` | crypto | a `depth` ask gets a `TickTx` with a book attached; the kernel builds `depth` from the order events |
| `bars_cap` | `CAP`, no classes | no bars |
| `offer` | `OFFER` | `data/coverage` |

| Taji surface | Vendor call | File |
|---|---|---|
| `/ws/live` `depth` of `crypto:BTC/USD` | subscribe `live_orders_btcusd` and `live_trades_btcusd`; `GET /api/v2/order_book/btcusd/?group=2` | `stream.rs` |
| `/ws/live` `trades` of `crypto:BTC/USD` | subscribe `live_trades_btcusd` | `stream.rs` |
| any other class or product | none: `NoSource` | `source.rs` |

**One session's path.** A `depth` stream of `crypto:BTC/USD`: the hub attaches a book to the `TickTx` and calls `open_ticks`, which spawns `run`. `orders` dials the socket and subscribes both channels; `Book` holds every order event and trade from then. Once both subscriptions are acknowledged it fetches the order book; a book older than every held event is fetched again. It sends `Clear` and an `Add` per order, the last with `last`, then each held event newer than the book's `microtimestamp`, then each live one, every one with `last`. A trade becomes a `Fill` of whichever of its two order ids rests in the session's book, none where both or neither do.

## Why it is built this way

- **Figures from their text.** `price_str`, `amount_str` and the order book's entries keep the vendor's scale; the JSON numbers beside them are floats.
- **`ts_event` is `microtimestamp`.** A snapshot's events all carry the snapshot's; the probe found it the book at that instant (README § The snapshot).
- **`type` is the taker's side,** as the probe measured (README § Aggressor).
- **`order_changed` is a `Modify` to `amount_str`.** The event states the order's price and amount now, not what left it.
- **A `Fill` as the trade arrives.** The trade comes before its maker's own event, at the same `microtimestamp` (README § A trade against its maker's order event), so the `Fill` precedes the `Modify` or `Remove` it explains, as the kernel's iceberg rule needs.
- **Held until a snapshot no older than the held events.** The order book holds exactly the orders at its `microtimestamp` (README § The snapshot against `live_orders`), but it lags the socket by up to half a second (README § The order book's lag): one older than every held event may miss the events before them.
- **A dropped socket sends `Gap`, then redials into a fresh snapshot,** 1 s doubling to 30 s, starting over once a session served. Missed events are not fetched from `order_data`: a fresh snapshot heals every case. A socket quiet 2 s is sent a heartbeat, and one quiet another 2 s is taken as dropped; `bts:request_reconnect` redials.
- **Liveness: each message while the book is whole is heard** (`TickTx::hear`), a heartbeat's answer included, so a quiet pair is heard every 2 s, under the hub's 5 s stale line, and a silent socket goes stale, then redials.
- **A `bts:error` or the order book's 404 before the book is whole refuses the stream** (`Refused`, 404), since a redial would ask the same; after, it is a drop.
- **One socket per stream.** `depth` and `trades` of one pair are two sockets: the book's session is a function of its own socket.

## Testing

- **Offline:** `cargo test -p taji-bitstamp` decodes frames shaped as the docs' examples, figures made up, and runs both streams against a loopback socket and order book: `Clear` first, the snapshot's adds ending in `last`, a held event at the snapshot's instant dropped and a newer one sent, a trade's `Fill` before its maker's change, a stale snapshot fetched again, a dropped socket's `Gap` then a fresh `Clear`, a quiet book heard by its heartbeat and a silent one unheard until it redials, a print's aggressor, a pair whose order book answers 404 refused.
- **Against Bitstamp, keyless:** `cargo test -p taji-bitstamp --test live -- --ignored --test-threads=1 --nocapture` runs the book check and the probe (README § Behaviour and limits); SKIP when the host is unreachable.

## References

- [WebSocket API v2](https://www.bitstamp.net/websocket/v2/), fetched 2026-12-10.
- [HTTP API](https://www.bitstamp.net/api/), fetched 2026-12-10.
- [Measured behaviour](README.md#behaviour-and-limits).
- [Write a compiled-in provider](../../docs/plugins/provider.md).
