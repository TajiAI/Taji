//! Robinhood Agentic's raw reads: a product with no raw answer stays the live
//! read. The session the chain tests share is built here.

use std::sync::Arc;

use taji_brokerage::{DataProduct, InstrumentClass, Subject};
use taji_robinhood::mcp::McpSession;
use taji_robinhood::source::{RobinhoodAgentic, raw_read};

use crate::hub::Hub;
use crate::hub::plugin::Source;
use crate::hub::products::Unit;
use crate::hub::tests::{robinhood_agentic_over, store as a_store};

pub(super) const SECRETS: [&str; 7] = [
    "client-1",
    "refresh-1",
    "refresh-2",
    "access-after-refresh-2",
    "Bearer",
    "Authorization",
    "RH1EXAMPLE01",
];

const NOV_1: i64 = 1_635_724_800;
const DAY: i64 = 86_400;

/// A session on a synthetic grant, granted the loopback alone, at `base`.
pub(super) fn session_at(base: &str) -> McpSession {
    use taji_robinhood::mcp::{CLIENT_ID, REFRESH_TOKEN};
    let fields = [(CLIENT_ID, "client-1"), (REFRESH_TOKEN, "refresh-1")];
    let (_, login) = taji_brokerage::egress::harness::fixed(
        "robinhood-agentic",
        &[CLIENT_ID, REFRESH_TOKEN],
        &fields,
    );
    McpSession::new(login).at_endpoint(base)
}

/// The built-in sources, Robinhood agentic's on a session at `base`.
pub(super) fn held(base: &str) -> Vec<Arc<dyn Source>> {
    let session = session_at(base).with_budget(
        taji_brokerage::queue::Budget::unlimited("test"),
        taji_brokerage::queue::Budget::unlimited("test"),
    );
    robinhood_agentic_over(Arc::new(RobinhoodAgentic::on(session)))
}

fn unit(
    product: DataProduct,
    class: InstrumentClass,
    symbol: Option<&str>,
    span: Option<(i64, i64)>,
    words: &[(&str, &str)],
) -> Unit {
    Unit {
        product,
        class,
        asked: symbol.map(|s| Subject::of_row(class, s).expect("an item")),
        from: span.map(|s| s.0),
        to: span.map(|s| s.1),
        limit: None,
        words: words
            .iter()
            .map(|(w, v)| ((*w).to_string(), (*v).to_string()))
            .collect(),
        refresh: false,
    }
}

/// A symbol's earnings over a span carry a `reach_utc` a replay would not and a
/// book is read through: both stay the live read.
#[tokio::test(flavor = "multi_thread")]
async fn a_product_with_no_raw_answer_stays_the_live_read() {
    use DataProduct as P;
    use InstrumentClass as C;
    let (_tmp, store) = a_store();
    let hub = Hub::stored(Vec::new(), tokio::runtime::Handle::current(), store);
    let span = Some((NOV_1, NOV_1 + DAY));
    for ask in [
        unit(P::Earnings, C::Equity, Some("ZZA"), span, &[]),
        unit(P::Depth, C::Equity, Some("ZZA"), None, &[]),
        unit(P::Fundamentals, C::Crypto, Some("ZZC/USD"), None, &[]),
    ] {
        assert!(
            raw_read(
                &RobinhoodAgentic::default(),
                &hub.cx(taji_robinhood::provider()),
                &ask
            )
            .await
            .is_none(),
            "{ask:?} has no raw answer"
        );
    }
}
