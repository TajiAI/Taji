//! `LiveStream` — WS lifecycle for real-time bar streaming.
//!
//! Stateful, subscription-based. Distinct from `HistoricalData` (REST batch).
//! Implemented by providers with a long-lived streaming channel. REST-only
//! providers do NOT implement `LiveStream`.
//!

use std::future::Future;
use std::pin::Pin;

use taji_types::Timeframe;
use tokio::sync::broadcast;

use crate::Subject;
use crate::bar_event::BarEvent;
use crate::error::BrokerageError;
use crate::stream_status::StreamStatus;

/// Live streaming surface — subscribe / unsubscribe / connection lifecycle.
/// Every method takes the typed item, which the provider spells in its own
/// symbology.
pub trait LiveStream: Send + Sync {
    /// Subscribe to real-time bar events for `item`.
    ///
    /// Returns a broadcast receiver. Each event is either a
    /// `BarEvent::Seam(Vec<OHLCV>)` — batched, sorted, deduped burst
    /// produced by the provider's internal seam relay — or a
    /// `BarEvent::Live(BarSnapshot)` — single bar (closed or in-progress).
    /// The provider owns all burst-buffer / seam-split semantics; the
    /// client just routes events. See `taji_brokerage::bar_event` for
    /// the full contract.
    ///
    /// A provider frees the upstream slot of a symbol whose receivers all
    /// dropped by its next `subscribe_bars` at the latest (Alpaca's is
    /// swept there), not at the drop.
    ///
    /// `from_time` is an optional backfill floor in epoch milliseconds.
    /// When `Some(ts)`, the server backfills candles from `ts` onward
    /// (used when historical data up to `ts` is already cached client-side).
    /// When `None`, the server sends all available backfill.
    #[must_use = "subscribe_bars returns a broadcast receiver; dropping it silently abandons the subscription"]
    fn subscribe_bars(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        from_time: Option<i64>,
    ) -> Pin<
        Box<dyn Future<Output = Result<broadcast::Receiver<BarEvent>, BrokerageError>> + Send + '_>,
    >;

    /// Unsubscribe from a specific `(item, timeframe)` subscription.
    ///
    /// Per-TF granularity is required because a single symbol can have
    /// multiple concurrent subscriptions — e.g. a primary subscription
    /// at the user's display TF plus a background 1m prefetch for the
    /// aggregation cache. Dropping one must not drop the other.
    ///
    /// A no-op when the subscription does not exist — safe to call
    /// defensively on TF switches without first checking subscription
    /// state.
    fn unsubscribe(
        &self,
        item: &Subject,
        timeframe: Timeframe,
    ) -> Pin<Box<dyn Future<Output = Result<(), BrokerageError>> + Send + '_>>;

    /// Subscribe to connection status transitions (Connected / Reconnecting /
    /// Disconnected) of the socket `item` streams on: a provider with one
    /// socket per instrument class reports each on its own rail.
    ///
    /// Returns `None` for providers without a long-lived streaming channel
    /// (REST-only adapters, mocks). Consumers treat `None` as "assume
    /// Connected forever".
    ///
    /// `Some(rx)` for providers with a WS-style handshake: the receiver
    /// emits only on state transitions (consecutive identical states are
    /// debounced at the provider). Because receivers may be attached after
    /// the channel went idle, the pipeline emits a synthetic initial
    /// `Connected` whenever `subscribe_bars` succeeds — callers should not
    /// rely on receiving one from this channel alone.
    ///
    /// Synchronous: subscribing to a `broadcast::Sender` does not block.
    fn stream_status_rx(&self, _item: &Subject) -> Option<broadcast::Receiver<StreamStatus>> {
        None
    }

    /// Whether every window this upstream sends forming frames for also
    /// gets its own closed bar (the vendor's), so a forming frame is never
    /// the close: a later window then owes the held one its close rather than
    /// proving it final, the hub's clock closes it unconfirmed past its
    /// deadline, and the vendor's late close still passes, confirmed.
    /// Default `false`: a later window is the only finality signal.
    fn closes_every_bar(&self) -> bool {
        false
    }

    /// Why `item`'s stream last ended, in the vendor's words, where the
    /// provider knows: the relay's lapse carries it.
    fn ended(&self, _item: &Subject) -> Option<String> {
        None
    }

    /// One `()` per server keepalive: the channel alive without a trade.
    /// A silent socket is the provider's to notice and redial.
    fn keepalive_rx(&self) -> Option<broadcast::Receiver<()>> {
        None
    }

    /// Optionally pre-establish the live streaming connection so the first
    /// `subscribe_bars` doesn't pay the WS handshake + protocol-init tax.
    ///
    /// Called once at app startup, after the `Brokerage` is constructed and
    /// auth is in hand. Idempotent — implementations MUST be safe against
    /// repeated calls and against a `subscribe_bars` racing in concurrently.
    /// Failure is non-fatal: the next `subscribe_bars` retries the connect.
    ///
    /// Default impl is a no-op. Providers without a long-lived streaming
    /// channel (mocks, REST-only adapters) leave it as-is. Providers with a
    /// WS handshake override to drive the connect
    /// up-front — turning a 2–3 s cost on the user's first action into
    /// boot-time work that overlaps window creation and renderer init.
    #[must_use = "warm_up returns a Result; ignoring it hides connect failures (the spawn site at data/mod.rs logs both branches)"]
    fn warm_up(&self) -> Pin<Box<dyn Future<Output = Result<(), BrokerageError>> + Send + '_>> {
        Box::pin(async move { Ok(()) })
    }
}
