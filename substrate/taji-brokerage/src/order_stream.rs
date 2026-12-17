//! The push path's payload vocabulary: `OrderStateUpdate` + `OrderStateStream`.
//! No trait carries a subscribe verb -- `ExecutionOps` has no push method. The
//! producers these types exist for are the venue plugins' push streams, one per
//! account, and each arm's only subscriber is that account's reconcile driver,
//! which a push wakes.
//!
//! **The push contract** every source in `arms.rs` meets: a read deadline (no
//! frame or heartbeat in 30 s and the socket is redialled; a plugin may declare
//! a longer measured one), backoff 1 s to 60 s, never a
//! stop on empty or failed connects (only on refused credentials or another
//! unrecoverable error, logged), and
//! one wake on every connect or reconnect so the pass reads what was missed.
//! A venue whose client redials on its own wakes once per order-stream event
//! and once after each restore or re-list.
//!
//! A wire OBSERVATION, not money truth. Nothing here is journal-bound and
//! nothing carries serde: money truth enters the journal only through the
//! actor and the refresh pass as `EventKind` rows, and REST (`order_status`/
//! `orders_since`) stays the authoritative fill path. This stream is a
//! discovery ACCELERATOR -- it tells a supervisor that something moved sooner
//! than the next poll would.
//!
//! **Gap-fill is the CONSUMER's contract (carried, do not weaken):** the venues
//! observed so far do NOT replay frames missed while disconnected, and a
//! supervisor that reconnects with backoff resyncs nothing by reconnecting. A
//! consumer of these payloads MUST therefore gap-fill via REST
//! ([`ExecutionOps::order_status`](crate::traits::ExecutionOps::order_status))
//! on every `Reconnecting | Disconnected -> Connected` transition of
//! [`crate::StreamStatus`]. This is the whole reason the stream is an
//! accelerator and not a source of truth.

use rust_decimal::Decimal;
use tokio::sync::{broadcast, watch};

use crate::state::OrderState;
use crate::stream_status::StreamStatus;

/// One push-delivered observation of an order's state.
#[derive(Debug, Clone, PartialEq)]
pub struct OrderStateUpdate {
    /// Broker-assigned order id.
    pub broker_order_id: String,
    /// The venue dedupe key the broker echoed for this order -- the
    /// ADAPTER-DECLARED value, whatever
    /// [`ExecutionOps::expected_ref`](crate::traits::ExecutionOps::expected_ref)
    /// stakes for the placing intent. It is NOT universally `intent_id`. This
    /// is what lets a supervisor match a push frame back to its
    /// intent. `None` = the broker echoed no ref (not matchable, not
    /// forgeable).
    pub ref_id: Option<String>,
    /// The account this order belongs to (broker-internal account id).
    pub account: String,
    pub state: OrderState,
    /// **Cumulative** filled quantity for this order across all partial
    /// fills (NOT a per-fill delta). Monotonic non-decreasing per
    /// `broker_order_id`.
    pub filled_qty: Decimal,
    /// Volume-weighted average fill price across all partials. `None` while
    /// the order is pre-fill -- never a phantom zero.
    pub avg_fill_price: Option<Decimal>,
    /// Broker-opaque instrument identity when the frame carries one (an
    /// equity symbol, an options leg's `option_id`, a futures contract).
    /// `None` when the venue did not include it on this frame.
    pub instrument_id: Option<String>,
    /// Broker-reported event time.
    pub ts: jiff::Timestamp,
}

/// The receiving end of both channels -- updates plus [`crate::StreamStatus`]
/// -- as a push path would hand them to a caller. No verb returns one today;
/// the producer's supervisor task is what keeps the senders alive, and this
/// module's gap-fill contract binds whoever holds this handle.
///
/// **Drop semantics (carried contract):** dropping the handle drops the
/// receivers but does NOT cancel the supervisor task. Shutdown is
/// process-level; a future multi-supervisor setup would need a cancel token,
/// which is not built today.
pub struct OrderStateStream {
    pub updates_rx: broadcast::Receiver<OrderStateUpdate>,
    pub status_rx: watch::Receiver<StreamStatus>,
}

impl std::fmt::Debug for OrderStateStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OrderStateStream")
            .field("status", &*self.status_rx.borrow())
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn update() -> OrderStateUpdate {
        OrderStateUpdate {
            broker_order_id: "ord-1".to_string(),
            ref_id: Some("seat-1-20260827-F".to_string()),
            account: "acct-1".to_string(),
            state: OrderState::PartiallyFilled,
            filled_qty: Decimal::ONE,
            avg_fill_price: Some(Decimal::new(1374, 2)),
            instrument_id: Some("F".to_string()),
            ts: "2026-08-27T13:44:11Z".parse().unwrap(),
        }
    }

    #[test]
    fn stream_delivers_updates_and_status() {
        let (updates_tx, updates_rx) = broadcast::channel(8);
        let (status_tx, status_rx) = watch::channel(StreamStatus::Connected);
        let mut stream = OrderStateStream {
            updates_rx,
            status_rx,
        };

        updates_tx.send(update()).unwrap();
        assert_eq!(stream.updates_rx.try_recv().unwrap(), update());

        status_tx.send(StreamStatus::Reconnecting).unwrap();
        assert_eq!(
            *stream.status_rx.borrow_and_update(),
            StreamStatus::Reconnecting
        );
    }

    /// The `Debug` impl must render the live status without consuming the
    /// receiver -- a supervisor logs this handle while the stream is running.
    #[test]
    fn debug_renders_status_without_consuming() {
        let (_updates_tx, updates_rx) = broadcast::channel(1);
        let (_status_tx, status_rx) = watch::channel(StreamStatus::Disconnected);
        let stream = OrderStateStream {
            updates_rx,
            status_rx,
        };
        assert!(format!("{stream:?}").contains("Disconnected"));
    }
}
