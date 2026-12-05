//! `ReconcileOps` — the QUERY-ONLY narrowing of `ExecutionOps` the reconcile
//! path consumes.
//!
//! The full [`taji_brokerage::traits::ExecutionOps`] surface carries the
//! order-placing methods (`place_order`, `cancel_order`) alongside the read
//! side. The reconcile machinery ([`crate::reconcile::reconcile_pass`], its
//! sole consumer) never places or cancels — it only fetches broker truth
//! (`orders_since`, `positions`) and asks the adapter what ref it stakes on an
//! intent (`expected_ref`). `ReconcileOps` is exactly that read side, plus
//! `broker_id`/`order_status` (the design's stated query vocabulary): none of
//! them a write.
//!
//! # Why a wrapper, not a supertrait upcast
//! `Arc<dyn ExecutionOps>` does not coerce to `Arc<dyn ReconcileOps>` (Rust has
//! no automatic upcast between two unrelated object traits), so
//! [`ReconcileView`] is the bridge: a newtype over a private
//! `Arc<dyn ExecutionOps>` that implements `ReconcileOps` by delegation. Its
//! inner handle is module-private, so a holder of a `ReconcileView` (or of an
//! `Arc<dyn ReconcileOps>` backed by one) can reach ONLY the read methods
//! — there is no method path back to `place_order`/`cancel_order`.
//!
//! # Money-path enforcement (the deliverable)
//! A host hands each seat its account's `Arc<dyn ReconcileOps>` so the
//! seat can wire the periodic-reconcile `ReconcileCtx` (the auction-fill
//! discovery path) WITHOUT ever holding an `ExecutionOps`. Because the
//! `ReconcileOps` vocabulary contains no place/cancel method, order placement
//! remains unreachable from a seat BY CONSTRUCTION — compiler-enforced, not
//! doc-enforced.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use taji_brokerage::error::BrokerageError;
use taji_brokerage::execution::{InstrumentPosition, OrderSnapshot};
use taji_brokerage::intent::OrderIntent;
use taji_brokerage::traits::ExecutionOps;

/// The QUERY-ONLY subset of [`ExecutionOps`] the reconcile path needs. Read
/// methods only — NO `place_order`, NO `cancel_order`. Object-safe on the
/// same house convention as `ExecutionOps` (every method takes `&self` and
/// returns a plain value or a boxed future), so it is used as
/// `Arc<dyn ReconcileOps>`.
///
/// Signatures mirror `ExecutionOps` verbatim so [`ReconcileView`]'s delegation
/// is a pass-through and a future adapter swap needs no reconcile-side change.
pub trait ReconcileOps: Send + Sync {
    /// Stable broker tag (e.g. `"sim"`, `"first"`). Mirrors
    /// [`ExecutionOps::broker_id`].
    fn broker_id(&self) -> &'static str;

    /// The venue client-order-id / dedupe ref this adapter stakes on `intent`
    /// — the only ref reconcile Phase A may expect the venue to echo. Pure
    /// function of the intent (mirrors [`ExecutionOps::expected_ref`]).
    fn expected_ref(&self, intent: &OrderIntent) -> Option<String>;

    /// Mirrors [`ExecutionOps::lists_every_placed_ref`].
    fn lists_every_placed_ref(&self) -> bool {
        false
    }

    /// Mirrors [`ExecutionOps::replaced_order_of`].
    fn replaced_order_of(&self, _ref_id: &str) -> Option<String> {
        None
    }

    /// Poll one order's current snapshot (mirrors
    /// [`ExecutionOps::order_status`]).
    fn order_status(
        &self,
        token: &str,
        order_id: &str,
    ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>>;

    /// List this account's orders since `since`: the refresh loop's one
    /// listing per pass, which reconcile RECOVERY (Phase A adoption, the
    /// forgery check, the fill patch) reads while the journal has an open
    /// item. Mirrors [`ExecutionOps::orders_since`].
    fn orders_since(
        &self,
        token: &str,
        account: &str,
        since: jiff::Timestamp,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<OrderSnapshot>, BrokerageError>> + Send + '_>>;

    /// Current per-instrument positions (absolute snapshot). Same FAIL-CLOSED
    /// contract as [`ExecutionOps::positions`]: a failed venue query returns
    /// `Err`, never a fabricated `Ok(vec![])`.
    fn positions(
        &self,
        token: &str,
        account: &str,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<InstrumentPosition>, BrokerageError>> + Send + '_>>;
}

/// The one `ExecutionOps -> ReconcileOps` bridge: a newtype over a
/// MODULE-PRIVATE `Arc<dyn ExecutionOps>` that implements [`ReconcileOps`] by
/// delegation. The inner handle is unreachable from outside this module, so a
/// holder can call only the read methods — the compile-time property that
/// keeps order placement off a seat's reachable surface.
///
/// A host constructs it from each account's bound ops; tests construct it
/// directly against a `SimBroker` or a fake broker.
pub struct ReconcileView(Arc<dyn ExecutionOps>);

impl ReconcileView {
    /// Wrap an account's bound execution ops as a query-only view.
    #[must_use]
    pub fn new(ops: Arc<dyn ExecutionOps>) -> Self {
        Self(ops)
    }
}

impl ReconcileOps for ReconcileView {
    fn broker_id(&self) -> &'static str {
        self.0.broker_id()
    }

    fn expected_ref(&self, intent: &OrderIntent) -> Option<String> {
        self.0.expected_ref(intent)
    }

    fn lists_every_placed_ref(&self) -> bool {
        self.0.lists_every_placed_ref()
    }

    fn replaced_order_of(&self, ref_id: &str) -> Option<String> {
        self.0.replaced_order_of(ref_id)
    }

    fn order_status(
        &self,
        token: &str,
        order_id: &str,
    ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>> {
        self.0.order_status(token, order_id)
    }

    fn orders_since(
        &self,
        token: &str,
        account: &str,
        since: jiff::Timestamp,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<OrderSnapshot>, BrokerageError>> + Send + '_>> {
        self.0.orders_since(token, account, since)
    }

    fn positions(
        &self,
        token: &str,
        account: &str,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<InstrumentPosition>, BrokerageError>> + Send + '_>>
    {
        self.0.positions(token, account)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::SimBroker;

    /// The view delegates every read method to the wrapped ops: `broker_id`
    /// passes through and a `positions` query on a fresh (flat) SimBroker
    /// returns an affirmative empty snapshot, exactly as the wrapped broker
    /// would. This is the delegation contract `reconcile_pass` relies on.
    #[tokio::test]
    async fn view_delegates_reads_to_the_wrapped_ops() {
        let view: Arc<dyn ReconcileOps> = Arc::new(ReconcileView::new(Arc::new(SimBroker::new())));
        assert_eq!(
            view.broker_id(),
            "sim",
            "broker_id delegates to the inner ops"
        );
        let positions = view
            .positions("tok", "5RH00000")
            .await
            .expect("a flat SimBroker affirmatively reports empty, never Err");
        assert!(positions.is_empty(), "a fresh SimBroker holds no positions");
        let orders = view
            .orders_since("tok", "5RH00000", jiff::Timestamp::from_second(0).unwrap())
            .await
            .expect("orders_since delegates");
        assert!(orders.is_empty(), "a fresh SimBroker has no orders");
    }
}
