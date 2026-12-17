//! The Robinhood MCP history wire's fixed basis, offline.

use std::sync::Arc;

use taji_brokerage::{BrokerageError, HistoricalData};
use taji_robinhood::mcp::history::RhAgenticBars;
use taji_robinhood::mcp::{CLIENT_ID, McpSession, REFRESH_TOKEN};
use taji_types::{Adjustment, Timeframe};

/// The basis is baked into the wire, so any other one refuses before a request
/// is built — the trait's fail-closed default, unoverridden.
#[tokio::test]
async fn a_basis_the_wire_cannot_vary_is_refused() {
    let (_, login) = taji_brokerage::egress::harness::fixed(
        "robinhood-agentic",
        &[CLIENT_ID, REFRESH_TOKEN],
        &[(CLIENT_ID, "client"), (REFRESH_TOKEN, "refresh")],
    );
    let session = Arc::new(McpSession::new(login));
    let bars = RhAgenticBars::new(session);
    for basis in [
        Adjustment::Raw,
        Adjustment::Split,
        Adjustment::SplitDividendSpinoff,
    ] {
        let refused = bars
            .get_bars_adjusted(
                &"equity:AAPL".parse().expect("an item"),
                Timeframe::Daily,
                0,
                86_400,
                basis,
            )
            .await;
        assert!(
            matches!(refused, Err(BrokerageError::Provider(_))),
            "{basis:?}: {refused:?}"
        );
    }
}
