//! Alpaca `trade_updates` WebSocket consumer -- acceleration only.
//!
//! This module pushes [`taji_plugin::vendor::brokerage::OrderStateUpdate`] on a
//! `tokio::sync::broadcast::Sender`. REST via `order_status`/`orders_since`
//! stays authoritative for fill price/qty/executions
//! (`taji_plugin::vendor::brokerage::execution::OrderSnapshot.legs[].executions`); this module is a
//! discovery ACCELERATOR only -- "WS drop -> reconnect with backoff, REST
//! reconciles," same posture as every other adapter in this workspace.
//!
//! **Wired as a reconcile WAKE.** `ExecutionOps` carries no push verb;
//! `run_trade_updates` is spawned per Alpaca account by
//! `plugins/alpaca/src/venue.rs::trade_updates`, and the only subscriber is
//! that account's reconcile driver (`root.rs::spawn_reconcile_driver`). A frame journals nothing -- it makes the account's
//! next REST reconcile pass due sooner than the periodic mark, which is why the wire
//! shape below is pinned by CAPTURED fixtures rather than hand-authored ones.
//!
//! **Wire shape (a captured paper frame's, inlined below with generated values as `FILL_FIXTURE`):**
//! - URL `wss://paper-api.alpaca.markets/stream`, live `wss://api.alpaca.markets/stream`
//!   (parameterized here as `ws_url`).
//! - Frames arrive as WebSocket **`Message::Binary` carrying UTF-8 JSON**, NOT
//!   `Message::Text` -- a consumer matching only `Text` receives nothing. This
//!   module matches `Binary` first and tolerates `Text` too.
//! - Auth (send on connect): `{"action":"auth","key":KEY,"secret":SECRET}`. Ack:
//!   `{"stream":"authorization","data":{"status":"authorized",...}}`.
//! - Subscribe: `{"action":"listen","data":{"streams":["trade_updates"]}}`. Ack:
//!   `{"stream":"listening","data":{"streams":[...]}}`.
//! - Trade-update envelope: `{"stream":"trade_updates","data":{...}}`. `data.order`
//!   decodes directly into `crate::exec::models::AlpacaOrder` (same shape as the
//!   REST `GET /v2/orders` response).
//!
//! **What this module does NOT capture from the frame.** The top-level
//! `data.execution_id`/`data.price`/`data.qty` (the PER-EXECUTION delta) are
//! deliberately not decoded: `OrderStateUpdate.filled_qty`/`avg_fill_price` are
//! order-level CUMULATIVE fields (see `taji_plugin::vendor::brokerage::order_stream`'s doc
//! comment), and
//! `data.order.filled_qty`/`data.order.filled_avg_price` already carry the
//! cumulative-as-of-this-event view (the embedded `order` object is the SAME shape
//! as `GET /v2/orders/{id}`, always reflecting current state) -- so the per-fill
//! delta fields are redundant for this module's job. No `deny_unknown_fields` is
//! applied (Alpaca may add wire fields; unread top-level keys decode-and-ignore
//! cleanly), so dropping them from the struct loses no coverage. A future consumer
//! wanting per-execution granularity reads `OrderSnapshot.legs[].executions` via the
//! authoritative REST path instead.
//!
//! **Never a silent fallback.** A `trade_updates` frame missing a CRITICAL field
//! (`order.id`; `order.symbol` on a non-mleg order) or carrying an unmapped
//! `order.status` is
//! `log::error!`/`log::warn!`-ed and DROPPED -- never emitted as a zero/default
//! update (no silent default for wire data). An mleg
//! PARENT carries `symbol: ""` on the wire, so it translates with
//! `instrument_id: None` instead of being dropped. Alpaca
//! never redelivers a WS frame, but the periodic REST reconcile will still
//! pick up the underlying change on its next pass, so dropping a malformed WS frame
//! does not silently lose it forever.
//!
//! **Reconnect** per `taji_plugin::vendor::brokerage::order_stream`'s push contract: every
//! (re)connect re-auths, re-listens and sends one `()` on `wake`; a read
//! deadline catches a silent socket (a client ping every third of it draws the
//! server's pong, so an idle account stays connected). `run_trade_updates`
//! returns only when Alpaca refuses the key.

use std::str::FromStr;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt, stream::SplitStream};
use jiff::Timestamp;
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::json;
use taji_plugin::vendor::brokerage::egress::{Frame, Login, Ws};
use taji_plugin::vendor::brokerage::{BrokerageError, OrderState, OrderStateUpdate};
use tokio::sync::broadcast;
use tokio_tungstenite::tungstenite::Message;

use super::models::AlpacaOrder;
use crate::{KEY, SECRET};

const BACKOFF_MIN: Duration = Duration::from_secs(1);
const BACKOFF_MAX: Duration = Duration::from_secs(60);
/// No frame (a pong counts) in this long and the socket is redialled.
const READ_DEADLINE: Duration = Duration::from_secs(30);
/// How long to wait for the `authorization` ack before treating the connect attempt
/// as failed (bad creds, dead endpoint, etc.).
const AUTH_ACK_TIMEOUT_SECS: u64 = 10;

type WsRead = SplitStream<Ws>;

/// One `{"stream": "...", "data": {...}}` WS envelope. `data` is decoded further
/// per `stream` (authorization ack / listening ack / trade update), since the three
/// shapes differ.
#[derive(Debug, Deserialize)]
struct WsEnvelope {
    stream: String,
    data: serde_json::Value,
}

/// The `authorization` stream's ack payload.
#[derive(Debug, Deserialize)]
struct AuthorizationData {
    status: String,
}

/// The `trade_updates` stream's event payload -- see the module doc comment for
/// which top-level fields are deliberately NOT captured.
#[derive(Debug, Deserialize)]
struct TradeUpdateData {
    event: String,
    timestamp: Option<String>,
    order: AlpacaOrder,
}

/// Runs the `trade_updates` WS consumer: connect -> auth -> listen -> read loop,
/// redialled with exponential backoff (reset by a connect that listened) until
/// Alpaca refuses the key. Decoded updates are broadcast on `updates_tx`, one
/// `()` on `wake` per listening connect; `account_id` is stamped onto every
/// `OrderStateUpdate.account` (Alpaca's stream is single-account-scoped, so
/// this is a connection-level parameter, not a wire field).
pub async fn run_trade_updates(
    ws_url: String,
    login: Login,
    account_id: String,
    updates_tx: broadcast::Sender<OrderStateUpdate>,
    wake: broadcast::Sender<()>,
) {
    run(
        &ws_url,
        &login,
        &account_id,
        &updates_tx,
        &wake,
        READ_DEADLINE,
    )
    .await;
}

async fn run(
    ws_url: &str,
    login: &Login,
    account_id: &str,
    updates_tx: &broadcast::Sender<OrderStateUpdate>,
    wake: &broadcast::Sender<()>,
    deadline: Duration,
) {
    let mut backoff = BACKOFF_MIN;
    loop {
        let mut listening = false;
        let end = run_once(
            ws_url,
            login,
            account_id,
            updates_tx,
            wake,
            deadline,
            &mut listening,
        )
        .await;
        if listening {
            backoff = BACKOFF_MIN;
        }
        match end {
            Err(BrokerageError::Auth(why)) => {
                log::error!("Alpaca trade_updates WS: {why}; stopped, reconcile keeps its cadence");
                return;
            }
            Err(e) => log::warn!("Alpaca trade_updates WS: {e}, redial in {backoff:?}"),
            Ok(()) => log::warn!("Alpaca trade_updates WS: closed, redial in {backoff:?}"),
        }
        tokio::time::sleep(backoff).await;
        backoff = (backoff * 2).min(BACKOFF_MAX);
    }
}

/// One connect-authenticate-listen-readloop cycle. `Ok(())` on a clean
/// server-initiated close, `Err` on any connect/auth/transport failure or a
/// silent `deadline`; `listening` is set once the listen frame is sent.
#[allow(clippy::too_many_arguments)]
async fn run_once(
    ws_url: &str,
    login: &Login,
    account_id: &str,
    updates_tx: &broadcast::Sender<OrderStateUpdate>,
    wake: &broadcast::Sender<()>,
    deadline: Duration,
    listening: &mut bool,
) -> Result<(), BrokerageError> {
    log::info!("Alpaca trade_updates WS: connecting");
    let mut socket = login
        .dial(ws_url, None)
        .await
        .map_err(|e| BrokerageError::Network(format!("trade_updates WS connect failed: {e}")))?;
    socket
        .authenticate(Frame::Json(
            json!({"action": "auth", "key": login.secret(KEY), "secret": login.secret(SECRET)})
                .to_string(),
        ))
        .await
        .map_err(|e| BrokerageError::Network(format!("send auth frame failed: {e}")))?;
    let (mut sink, mut stream) = socket.into_ws().split();

    let authorized = wait_for_authorization(&mut stream).await?;
    if !authorized {
        return Err(BrokerageError::Auth(
            "authorization NOT confirmed (status != authorized) -- bad credentials?".to_string(),
        ));
    }
    log::info!("Alpaca trade_updates WS: authorized");

    sink.send(Message::Text(
        json!({"action": "listen", "data": {"streams": ["trade_updates"]}})
            .to_string()
            .into(),
    ))
    .await
    .map_err(|e| BrokerageError::Network(format!("send listen frame failed: {e}")))?;
    log::info!("Alpaca trade_updates WS: subscribed to trade_updates");
    *listening = true;
    let _ = wake.send(());

    let beat = deadline / 3;
    let mut ping = tokio::time::interval_at(tokio::time::Instant::now() + beat, beat);
    let mut heard = tokio::time::Instant::now();
    loop {
        let next = tokio::select! {
            _ = ping.tick() => {
                sink.send(Message::Ping(Vec::new().into()))
                    .await
                    .map_err(|e| BrokerageError::Network(format!("send ping failed: {e}")))?;
                continue;
            }
            next = tokio::time::timeout_at(heard + deadline, stream.next()) => next,
        };
        let Ok(next) = next else {
            return Err(BrokerageError::Network(format!("no frame in {deadline:?}")));
        };
        heard = tokio::time::Instant::now();
        let Some(item) = next else {
            log::warn!("Alpaca trade_updates WS: stream closed by server (end of stream)");
            return Ok(());
        };
        let msg =
            item.map_err(|e| BrokerageError::Network(format!("trade_updates WS read error: {e}")))?;
        if matches!(msg, Message::Close(_)) {
            log::warn!("Alpaca trade_updates WS: received Close frame");
            return Ok(());
        }
        let Some(payload) = frame_payload(&msg) else {
            continue; // Ping/Pong/Frame -- nothing to decode.
        };
        handle_frame(payload, account_id, updates_tx);
    }
}

/// Blocks (with a timeout) until the `authorization` ack arrives, returning whether
/// `data.status == "authorized"`.
async fn wait_for_authorization(stream: &mut WsRead) -> Result<bool, BrokerageError> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(AUTH_ACK_TIMEOUT_SECS);
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err(BrokerageError::Network(
                "timed out waiting for the authorization ack".to_string(),
            ));
        }
        let next = tokio::time::timeout(remaining, stream.next())
            .await
            .map_err(|_| {
                BrokerageError::Network("timed out waiting for the authorization ack".to_string())
            })?;
        let Some(item) = next else {
            return Err(BrokerageError::Network(
                "stream closed before the authorization ack arrived".to_string(),
            ));
        };
        let msg = item.map_err(|e| {
            BrokerageError::Network(format!("read error while awaiting auth ack: {e}"))
        })?;
        if matches!(msg, Message::Close(_)) {
            return Err(BrokerageError::Network(
                "server closed the connection before the authorization ack arrived".to_string(),
            ));
        }
        let Some(payload) = frame_payload(&msg) else {
            continue;
        };
        let Ok(env) = serde_json::from_slice::<WsEnvelope>(payload) else {
            continue; // Not JSON we understand yet -- keep waiting for the real ack.
        };
        if env.stream == "authorization" {
            let auth: AuthorizationData = serde_json::from_value(env.data).map_err(|e| {
                BrokerageError::Network(format!("malformed authorization ack: {e}"))
            })?;
            return Ok(auth.status == "authorized");
        }
        // Some other frame arrived first -- ignore and keep waiting for the ack.
    }
}

/// Extracts the JSON payload bytes from a `Binary` frame (the real wire shape) or a
/// `Text` frame (tolerated). `None` for control frames (Ping/Pong/Close/Frame).
fn frame_payload(msg: &Message) -> Option<&[u8]> {
    match msg {
        Message::Binary(b) => Some(b.as_ref()),
        Message::Text(t) => Some(t.as_bytes()),
        _ => None,
    }
}

/// Decodes one payload as a `WsEnvelope` and dispatches on `stream`. Never panics;
/// an undecodable frame or an unrecognized stream is `log::warn!`-ed and dropped
/// (does not tear down the connection).
fn handle_frame(
    payload: &[u8],
    account_id: &str,
    updates_tx: &broadcast::Sender<OrderStateUpdate>,
) {
    let env: WsEnvelope = match serde_json::from_slice(payload) {
        Ok(e) => e,
        Err(e) => {
            log::warn!("Alpaca trade_updates WS: undecodable frame ({e}), skipping");
            return;
        }
    };
    match env.stream.as_str() {
        "trade_updates" => handle_trade_update(env.data, account_id, updates_tx),
        "authorization" => {
            log::debug!("Alpaca trade_updates WS: late authorization frame, ignoring")
        }
        "listening" => log::info!("Alpaca trade_updates WS: listening ack received"),
        other => log::warn!("Alpaca trade_updates WS: unrecognized stream '{other}', skipping"),
    }
}

/// Dispatches one `trade_updates` event: decode -> translate -> broadcast. A
/// translation failure is already logged inside `trade_update_to_order_update`;
/// this function just drops it (never crashes the stream). `broadcast::send`
/// returning `Err` means there are no active receivers (the consumer dropped its
/// handle) -- not an error worth logging, since REST reconciliation stays
/// authoritative regardless.
fn handle_trade_update(
    data: serde_json::Value,
    account_id: &str,
    updates_tx: &broadcast::Sender<OrderStateUpdate>,
) {
    let d: TradeUpdateData = match serde_json::from_value(data) {
        Ok(d) => d,
        Err(e) => {
            log::error!("Alpaca trade_updates WS: malformed trade_updates frame ({e}), skipping");
            return;
        }
    };
    let received_at = taji_plugin::clock::now();
    if let Some(update) = trade_update_to_order_update(account_id, &d, received_at) {
        let _ = updates_tx.send(update);
    }
}

/// Pure translation: one Alpaca `trade_updates` event -> the neutral
/// [`OrderStateUpdate`].
/// Loud-drops (`log::error!`/`log::warn!` + `None`, never a zero/default value) when
/// a CRITICAL field is missing/unmapped: empty `order.id`, empty `order.symbol` on a
/// non-mleg order, an unrecognized `order.status`, or an unparseable
/// `filled_qty`/`filled_avg_price`. An mleg parent's empty `symbol` is not a defect:
/// it translates with `instrument_id: None`.
/// `timestamp` is NOT critical -- a missing/unparseable one falls back to
/// `received_at` with a `log::warn!` (mirrors the source's own `ts_event`
/// fallback), since the fields that matter (id/symbol/status/qty) are still sound.
///
/// The Alpaca wire carries no cancelled-quantity field and the neutral payload
/// has no slot for one; a cancel's residual quantity is read from the
/// authoritative REST snapshot, not inferred here.
fn trade_update_to_order_update(
    account_id: &str,
    d: &TradeUpdateData,
    received_at: Timestamp,
) -> Option<OrderStateUpdate> {
    if d.order.id.is_empty() {
        log::error!(
            "Alpaca trade_updates WS: {} frame has empty order.id, skipping (never emitting a \
             zero-default update)",
            d.event,
        );
        return None;
    }
    // An mleg parent's `symbol` is `""` on the wire and its instruments are on
    // `order.legs` (`super::broker::snapshot_from_mleg_parent` states the same fact on
    // the REST side); its `filled_qty` is combo contracts and its `filled_avg_price` is
    // the signed net, negative for a credit. Any other order with no symbol is still a
    // zero-default frame.
    let is_mleg_parent = d.order.order_class.as_deref() == Some("mleg");
    if d.order.symbol.is_empty() && !is_mleg_parent {
        log::error!(
            "Alpaca trade_updates WS: {} frame has empty order.symbol for order {}, skipping",
            d.event,
            d.order.id,
        );
        return None;
    }
    let state = map_alpaca_status(&d.order.status)?;
    if d.order.status == "replaced" {
        log::info!("order {} replaced by {:?}", d.order.id, d.order.replaced_by);
    }
    let Ok(filled_qty) = Decimal::from_str(&d.order.filled_qty) else {
        log::error!(
            "Alpaca trade_updates WS: {} frame unparseable filled_qty {:?} for order {}, skipping",
            d.event,
            d.order.filled_qty,
            d.order.id,
        );
        return None;
    };
    let avg_fill_price = match d
        .order
        .filled_avg_price
        .as_deref()
        .filter(|s| !s.is_empty())
    {
        Some(s) => match Decimal::from_str(s) {
            Ok(px) => Some(px),
            Err(_) => {
                log::error!(
                    "Alpaca trade_updates WS: {} frame unparseable filled_avg_price {s:?} for \
                     order {}, skipping",
                    d.event,
                    d.order.id,
                );
                return None;
            }
        },
        None => None,
    };
    let ts = d
        .timestamp
        .as_deref()
        .and_then(parse_timestamp)
        .unwrap_or_else(|| {
            log::warn!(
                "Alpaca trade_updates WS: missing/unparseable timestamp for order {} event '{}' \
             (raw={:?}), using receipt time as ts",
                d.order.id,
                d.event,
                d.timestamp,
            );
            received_at
        });

    Some(OrderStateUpdate {
        broker_order_id: d.order.id.clone(),
        // The dedupe key this adapter stakes and Alpaca echoes verbatim -- the
        // same value `ExecutionOps::expected_ref` predicts, which is how a
        // supervisor matches this frame back to its intent. Empty means the
        // venue echoed nothing; `None` says so rather than staking "".
        ref_id: Some(d.order.client_order_id.clone()).filter(|c| !c.is_empty()),
        account: account_id.to_string(),
        state,
        filled_qty,
        avg_fill_price,
        instrument_id: Some(d.order.symbol.clone()).filter(|s| !s.is_empty()),
        ts,
    })
}

/// Alpaca order `status` -> the neutral [`OrderState`]. `new`/`accepted`/`pending_new`/`accepted_for_bidding` map to `Acked`
/// (venue-acked, still pre-fill), and so does `held`: a bracket or OCO child resting
/// until its sibling resolves, non-terminal like `new` on the REST side
/// (`super::broker::normalize_alpaca_status`).
/// `replaced` (the old order's status once a PATCH lands, measured 2026-10-06) maps
/// to `Unknown`: the reconciler owes the lineage a resolution, tying the
/// replacement to its intent (`stadium::reconcile`'s synthetic `OrderReplaced`).
/// So do the documented states this enum has no word for (`done_for_day`, a pause
/// until the next session; `pending_cancel`, `pending_replace`, `stopped`,
/// `calculated`, `suspended`): the frame still wakes reconcile, and REST decides.
/// An unrecognized status is a possible Alpaca wording drift -- `log::warn!` +
/// drop (never a silent default state, and never `Unknown`, which says a
/// resolution is owed, not that a parser gave up).
fn map_alpaca_status(status: &str) -> Option<OrderState> {
    match status {
        "new" | "accepted" | "pending_new" | "accepted_for_bidding" | "held" => {
            Some(OrderState::Acked)
        }
        // The REST path had to
        // learn to say "terminal, and only partly executed" and this match was
        // checked for the same hole. It has none, on two independent grounds.
        // (1) `OrderState` already carries `PartiallyFilled`, and every
        // `OrderStateUpdate` this module emits carries the order-level CUMULATIVE
        // `filled_qty` alongside the status, so a terminal frame on a partly
        // executed order is not lossy here the way a bare `TerminalState` was.
        // (2) Nothing journals from this seam: the one caller
        // feeds the account's reconcile WAKE, and stadium's money path writes `LegFilled` only from
        // `OrderSnapshot.legs[].executions` (the REST `ExecutionOps` path). This
        // module is a discovery ACCELERATOR, as its own doc says. If a consumer
        // that journals from it is ever added, the REST derivation
        // (`super::broker::terminal_partial_state`) is the shape to mirror.
        "partially_filled" => Some(OrderState::PartiallyFilled),
        "filled" => Some(OrderState::Filled),
        "canceled" => Some(OrderState::Canceled),
        "expired" => Some(OrderState::Expired),
        "rejected" => Some(OrderState::Rejected),
        "replaced" | "done_for_day" | "pending_cancel" | "pending_replace" | "stopped"
        | "calculated" | "suspended" => Some(OrderState::Unknown),
        other => {
            log::warn!(
                "Alpaca trade_updates WS: unmapped order status '{other}', dropping this update"
            );
            None
        }
    }
}

/// Parses an Alpaca RFC3339-with-nanoseconds timestamp (e.g.
/// `"2026-01-02T15:00:01.000000000Z"`). `None` on a malformed string.
fn parse_timestamp(s: &str) -> Option<Timestamp> {
    s.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use taji_plugin::vendor::brokerage::egress::harness::fixed;
    use tokio::net::{TcpListener, TcpStream};
    use tokio_tungstenite::WebSocketStream;

    type Served = WebSocketStream<TcpStream>;

    /// Accepts one connection and answers the auth frame with `status`.
    async fn accept(listener: &TcpListener, status: &str) -> Served {
        let (tcp, _) = listener.accept().await.unwrap();
        let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
        ws.next().await.unwrap().unwrap();
        let ack = json!({"stream": "authorization", "data": {"status": status}});
        ws.send(Message::Binary(ack.to_string().into_bytes().into()))
            .await
            .unwrap();
        ws
    }

    fn spawn_run(
        url: String,
        deadline: Duration,
    ) -> (broadcast::Receiver<()>, tokio::task::JoinHandle<()>) {
        let (updates, _) = broadcast::channel(8);
        let (wake, woke) = broadcast::channel(8);
        let login = fixed("alpaca", &["key"], &[("key", "k"), ("secret", "s")]).1;
        let run = tokio::spawn(async move {
            run(&url, &login, "acct", &updates, &wake, deadline).await;
        });
        (woke, run)
    }

    /// A failed connect redials, a silent socket is dropped at the deadline,
    /// and each connect that listens wakes once.
    #[tokio::test]
    async fn a_dropped_or_silent_socket_redials_and_each_connect_wakes() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/stream", listener.local_addr().unwrap());
        let (mut woke, _run) = spawn_run(url, Duration::from_millis(300));
        let hang = Duration::from_secs(60);

        drop(listener.accept().await.unwrap());
        let silent = accept(&listener, "authorized").await;
        let first = tokio::time::timeout(hang, woke.recv()).await;
        first.expect("the first listen wakes").unwrap();
        let _again = accept(&listener, "authorized").await;
        let second = tokio::time::timeout(hang, woke.recv()).await;
        second.expect("the redial wakes").unwrap();
        drop(silent);
    }

    /// Refused credentials stop the reader rather than redialling.
    #[tokio::test]
    async fn a_refused_key_stops() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/stream", listener.local_addr().unwrap());
        let (mut woke, run) = spawn_run(url, Duration::from_secs(30));
        let _ws = accept(&listener, "unauthorized").await;
        tokio::time::timeout(Duration::from_secs(60), run)
            .await
            .expect("it stops")
            .unwrap();
        assert!(woke.try_recv().is_err(), "a refused connect wakes nothing");
    }

    /// A paper fill frame's shape, values generated.
    const FILL_FIXTURE: &str = r#"{
  "data": {
    "at": "2026-01-02T15:00:01.000100Z",
    "event": "fill",
    "event_id": "01KDZKJ0B80000000000000000",
    "execution_id": "00000000-0000-0000-0000-000000000124",
    "order": {
      "asset_class": "us_equity",
      "asset_id": "00000000-0000-0000-0000-000000000036",
      "cancel_requested_at": null,
      "canceled_at": null,
      "client_order_id": "paper-fill-buy",
      "created_at": "2026-01-02T15:00:00.000000000Z",
      "expired_at": null,
      "expires_at": "2026-01-02T21:00:00Z",
      "extended_hours": false,
      "failed_at": null,
      "filled_at": "2026-01-02T15:00:01.000000000Z",
      "filled_avg_price": "10.50",
      "filled_qty": "1",
      "hwm": null,
      "id": "00000000-0000-0000-0000-000000000404",
      "legs": null,
      "limit_price": null,
      "notional": null,
      "order_class": "",
      "order_type": "market",
      "position_intent": "buy_to_open",
      "qty": "1",
      "replaced_at": null,
      "replaced_by": null,
      "replaces": null,
      "side": "buy",
      "status": "filled",
      "stop_price": null,
      "submitted_at": "2026-01-02T15:00:00.000200000Z",
      "symbol": "F",
      "time_in_force": "day",
      "trail_percent": null,
      "trail_price": null,
      "type": "market",
      "updated_at": "2026-01-02T15:00:01.000050000Z"
    },
    "position_qty": "1",
    "price": "10.50",
    "qty": "1",
    "settle_date": "2026-01-05",
    "timestamp": "2026-01-02T15:00:01.000000000Z"
  },
  "stream": "trade_updates"
}"#;

    const ACCOUNT_ID: &str = "ALPACA-001";

    fn fixture_trade_update() -> TradeUpdateData {
        let env: WsEnvelope = serde_json::from_str(FILL_FIXTURE).unwrap();
        serde_json::from_value(env.data).unwrap()
    }

    #[test]
    fn envelope_and_trade_update_decode_the_real_fixture() {
        // A paper frame's shape: top level is {stream, data}; data.order is
        // the full Alpaca order object (decodes directly into AlpacaOrder).
        let env: WsEnvelope = serde_json::from_str(FILL_FIXTURE).expect("envelope must decode");
        assert_eq!(env.stream, "trade_updates");
        let d: TradeUpdateData =
            serde_json::from_value(env.data).expect("trade_updates data must decode");
        assert_eq!(d.event, "fill");
        assert_eq!(d.order.id, "00000000-0000-0000-0000-000000000404");
        assert_eq!(d.order.symbol, "F");
        assert_eq!(d.order.side, "buy");
        assert_eq!(d.order.status, "filled");
        assert_eq!(d.order.filled_qty, "1");
        assert_eq!(d.order.filled_avg_price.as_deref(), Some("10.50"));
    }

    #[test]
    fn fixture_fill_frame_produces_the_correct_order_update() {
        let d = fixture_trade_update();
        let received_at = taji_plugin::clock::now();
        let update = trade_update_to_order_update(ACCOUNT_ID, &d, received_at)
            .expect("the real fill fixture must produce an OrderStateUpdate");

        assert_eq!(
            update.broker_order_id,
            "00000000-0000-0000-0000-000000000404"
        );
        assert_eq!(update.ref_id.as_deref(), Some("paper-fill-buy"));
        assert_eq!(update.account, ACCOUNT_ID);
        assert_eq!(update.state, OrderState::Filled);
        assert!(update.state.is_terminal());
        assert_eq!(update.filled_qty, Decimal::ONE);
        assert_eq!(update.avg_fill_price, Some(Decimal::new(1050, 2)));
        assert_eq!(update.instrument_id.as_deref(), Some("F"));
    }

    #[test]
    fn fill_frame_empty_order_id_is_loud_dropped_not_defaulted() {
        let mut d = fixture_trade_update();
        d.order.id = String::new();
        assert!(
            trade_update_to_order_update(ACCOUNT_ID, &d, taji_plugin::clock::now()).is_none(),
            "an update with an empty order.id must never be emitted"
        );
    }

    /// The `F` fixture is `order_class: ""`, so this is the non-mleg half of the
    /// guard: no symbol and no mleg class is still a zero-default frame.
    #[test]
    fn fill_frame_empty_symbol_is_loud_dropped() {
        let mut d = fixture_trade_update();
        d.order.symbol = String::new();
        assert!(trade_update_to_order_update(ACCOUNT_ID, &d, taji_plugin::clock::now()).is_none());
    }

    #[test]
    fn fill_frame_unparseable_filled_qty_is_loud_dropped_not_zeroed() {
        let mut d = fixture_trade_update();
        d.order.filled_qty = "not-a-number".to_string();
        assert!(trade_update_to_order_update(ACCOUNT_ID, &d, taji_plugin::clock::now()).is_none());
    }

    #[test]
    fn fill_frame_unparseable_avg_price_is_loud_dropped_not_zeroed() {
        let mut d = fixture_trade_update();
        d.order.filled_avg_price = Some("not-a-number".to_string());
        assert!(trade_update_to_order_update(ACCOUNT_ID, &d, taji_plugin::clock::now()).is_none());
    }

    #[test]
    fn missing_avg_price_is_none_not_a_phantom_zero() {
        let mut d = fixture_trade_update();
        d.order.filled_avg_price = None;
        let update =
            trade_update_to_order_update(ACCOUNT_ID, &d, taji_plugin::clock::now()).unwrap();
        assert!(
            update.avg_fill_price.is_none(),
            "must be None, never a phantom $0 fill"
        );
    }

    #[test]
    fn unmapped_status_is_loud_dropped() {
        let mut d = fixture_trade_update();
        d.order.status = "some_future_alpaca_status".to_string();
        assert!(trade_update_to_order_update(ACCOUNT_ID, &d, taji_plugin::clock::now()).is_none());
    }

    /// An OCO's stop child rests `held` until its sibling resolves (measured on paper
    /// 2026-10-06, a WARN per arm); no raw frame was captured, so this mutates the fill
    /// fixture to the child's REST shape (`broker.rs`'s `OCO_NESTED_FIXTURE`).
    #[test]
    fn held_child_frame_translates_as_acked() {
        let mut d = fixture_trade_update();
        d.order.status = "held".to_string();
        d.order.filled_qty = "0".to_string();
        d.order.filled_avg_price = None;
        let u = trade_update_to_order_update(ACCOUNT_ID, &d, taji_plugin::clock::now())
            .expect("a held child frame must translate, not drop");
        assert_eq!(u.state, OrderState::Acked);
        assert_eq!(u.filled_qty, Decimal::ZERO);
    }

    #[test]
    fn missing_timestamp_falls_back_to_receipt_time_with_a_warn_not_a_hard_drop() {
        let mut d = fixture_trade_update();
        d.timestamp = None;
        let received_at = taji_plugin::clock::now();
        let update = trade_update_to_order_update(ACCOUNT_ID, &d, received_at)
            .expect("a missing timestamp is NOT critical -- must still produce an update");
        assert_eq!(update.ts, received_at);
    }

    #[test]
    fn map_alpaca_status_table() {
        for (raw, want) in [
            ("new", OrderState::Acked),
            ("accepted", OrderState::Acked),
            ("pending_new", OrderState::Acked),
            ("accepted_for_bidding", OrderState::Acked),
            ("held", OrderState::Acked),
            ("partially_filled", OrderState::PartiallyFilled),
            ("filled", OrderState::Filled),
            ("canceled", OrderState::Canceled),
            ("expired", OrderState::Expired),
            ("rejected", OrderState::Rejected),
            ("replaced", OrderState::Unknown),
            ("done_for_day", OrderState::Unknown),
            ("pending_cancel", OrderState::Unknown),
            ("pending_replace", OrderState::Unknown),
            ("stopped", OrderState::Unknown),
            ("calculated", OrderState::Unknown),
            ("suspended", OrderState::Unknown),
        ] {
            assert_eq!(map_alpaca_status(raw), Some(want), "status={raw}");
        }
        assert_eq!(map_alpaca_status("SomeBrandNewStatus"), None);
    }

    #[test]
    fn unknown_stream_and_malformed_frame_do_not_panic_the_dispatcher() {
        let (tx, _rx) = broadcast::channel(8);
        // Malformed JSON -- must log + return, not panic.
        handle_frame(b"not json", ACCOUNT_ID, &tx);
        // Well-formed envelope, unrecognized stream -- must log + return.
        handle_frame(br#"{"stream":"something_else","data":{}}"#, ACCOUNT_ID, &tx);
        // Well-formed trade_updates envelope, malformed data -- must log + return.
        handle_frame(
            br#"{"stream":"trade_updates","data":{"bogus":true}}"#,
            ACCOUNT_ID,
            &tx,
        );
    }

    #[test]
    fn frame_payload_extracts_binary_and_text_ignores_control_frames() {
        let bin = Message::Binary(b"{}".to_vec().into());
        assert_eq!(frame_payload(&bin), Some(b"{}".as_ref()));
        let txt = Message::Text("{}".to_string().into());
        assert_eq!(frame_payload(&txt), Some(b"{}".as_ref()));
        let ping = Message::Ping(Vec::new().into());
        assert_eq!(frame_payload(&ping), None);
    }

    #[test]
    fn parse_timestamp_roundtrips_the_fixture_timestamp() {
        let ts = parse_timestamp("2026-01-02T15:00:01.000000000Z").expect("must parse");
        assert_eq!(ts.as_second(), 1767366001);
        assert!(parse_timestamp("not-a-timestamp").is_none());
    }
}
