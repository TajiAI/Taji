//! Alpaca equity execution: the authenticated HTTP client (`http`), the wire
//! DTOs (`models`), the `OrderIntent` -> Alpaca order-body translation (`orders`),
//! the `client_order_id` derivation (`coid`), the
//! `trade_updates` WS consumer (`ws`), and `impl ExecutionOps for
//! AlpacaEquityBroker` (`broker`).

pub mod broker;
pub mod coid;
pub mod http;
pub mod models;
pub mod orders;
pub mod ws;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use http::AlpacaHttpClient;
use models::AlpacaFill;

/// Stable broker tag for `ExecutionOps::broker_id()`.
pub const BROKER_ID: &str = "alpaca";

/// The neutral Alpaca equity execution adapter. Constructed from an authenticated
/// `AlpacaHttpClient` + the account id this adapter routes orders for.
#[derive(Debug, Clone)]
pub struct AlpacaEquityBroker {
    http: AlpacaHttpClient,
    account_id: String,
    /// Each crypto order's FILL activities, by order id: `orders_impl` lists the
    /// whole history every pass, and a filled order's rows never change.
    fills: Arc<Mutex<HashMap<String, Vec<AlpacaFill>>>>,
    /// [`broker::CALL_BUDGET`] but in a test that crosses it.
    pub(crate) call_budget: std::time::Duration,
}

impl AlpacaEquityBroker {
    /// Construct the Alpaca broker for `account_id`. Order-capable: whether a
    /// process may bind one at all is decided by its composition root
    /// (`engine/crates/taji-trading/src/arms.rs`), not here.
    pub fn new(http: AlpacaHttpClient, account_id: impl Into<String>) -> Self {
        Self {
            http,
            account_id: account_id.into(),
            fills: Arc::default(),
            call_budget: broker::CALL_BUDGET,
        }
    }

    /// The authenticated HTTP client.
    pub fn http(&self) -> &AlpacaHttpClient {
        &self.http
    }

    /// The Alpaca account id this adapter routes orders for.
    pub fn account_id(&self) -> &str {
        &self.account_id
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broker_struct_constructs() {
        let http = AlpacaHttpClient::new(
            "https://paper-api.alpaca.markets".to_string(),
            crate::test_login(),
            30,
            std::sync::Arc::new(crate::ratelimit::RateLimits::new()),
        )
        .unwrap();
        let broker = AlpacaEquityBroker::new(http, "acct-1");
        assert_eq!(broker.account_id(), "acct-1");
        assert_eq!(broker.http().base_url(), "https://paper-api.alpaca.markets");
        assert_eq!(BROKER_ID, "alpaca");
    }

    #[test]
    fn broker_is_cheap_to_clone() {
        let http = AlpacaHttpClient::new(
            "https://paper-api.alpaca.markets".to_string(),
            crate::test_login(),
            30,
            std::sync::Arc::new(crate::ratelimit::RateLimits::new()),
        )
        .unwrap();
        let broker = AlpacaEquityBroker::new(http, "acct-1");
        let cloned = broker.clone();
        assert_eq!(cloned.account_id(), broker.account_id());
    }
}
