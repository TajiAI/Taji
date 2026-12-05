use std::future::Future;
use std::pin::Pin;

use crate::error::BrokerageError;
use crate::execution::{InstrumentPosition, OrderSnapshot};
use crate::intent::OrderIntent;

/// The futures adapter surface, implemented by each broker that trades futures.
/// A futures order is a 1-leg `OrderSnapshot`.
///
/// Same boxed-future house convention as `ExecutionOps`: elided
/// lifetimes, own any borrowed input before `Box::pin`.
pub trait FuturesOps: Send + Sync {
    /// `Err(Unsupported)` unless `intent.kind` is a future; calls
    /// `intent.validate()` first and maps `IntentError` -> `OrderRejected`.
    fn place_future_order(
        &self,
        token: &str,
        intent: &OrderIntent,
    ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>>;

    fn future_order_status(
        &self,
        token: &str,
        order_id: &str,
    ) -> Pin<Box<dyn Future<Output = Result<OrderSnapshot, BrokerageError>> + Send + '_>>;

    fn future_orders(
        &self,
        token: &str,
        account: &str,
        since: jiff::Timestamp,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<OrderSnapshot>, BrokerageError>> + Send + '_>>;

    fn future_positions(
        &self,
        token: &str,
        account: &str,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<InstrumentPosition>, BrokerageError>> + Send + '_>>;

    /// Cancel is UNSUPPORTED on the RH futures wormhole (no captured cancel
    /// frame). Default impl returns `Err(Unsupported)` so an
    /// adapter never accidentally claims a cancel it cannot deliver.
    fn cancel_future_order(
        &self,
        token: &str,
        order_id: &str,
    ) -> Pin<Box<dyn Future<Output = Result<(), BrokerageError>> + Send + '_>> {
        let _ = (token, order_id);
        Box::pin(async { Err(BrokerageError::Unsupported("cancel_future_order".into())) })
    }
}
