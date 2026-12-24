//! Agentic's source tests that read hub-private items: they stay beside the hub.

pub(super) mod chain;
mod details;
mod income;
mod raw;

use std::collections::BTreeMap;

use taji_brokerage::{DataProduct, InstrumentClass};
use taji_robinhood::source::{RobinhoodAgentic, read};

use crate::config::Env;
use crate::hub::Hub;
use crate::hub::products::{self, Span, Unit};
use taji_plugin::vendor::VendorError;

fn ask(product: DataProduct, class: InstrumentClass, from: Option<i64>) -> Unit {
    Unit {
        product,
        class,
        asked: Some("equity:ZZA".parse().unwrap()),
        from,
        to: None,
        limit: None,
        words: BTreeMap::new(),
        refresh: false,
    }
}

/// An index's live 1m bar is Robinhood's, so `$SPX` streams off it.
#[test]
fn an_index_streams_live_bars() {
    assert!(products::reads(taji_robinhood::provider()).contains(&(
        InstrumentClass::Index,
        DataProduct::Bars,
        Span::Live
    )));
}

/// What `READS` does not name, and historical quotes, pass to the next
/// provider before any session is asked for.
#[test]
fn an_unread_ask_is_no_source_without_a_session() {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = Hub::new(Vec::new(), runtime.handle().clone());
    for ask in [
        ask(DataProduct::Trades, InstrumentClass::Equity, None),
        ask(DataProduct::Quotes, InstrumentClass::Future, None),
        ask(DataProduct::Quotes, InstrumentClass::Equity, Some(0)),
    ] {
        assert!(
            matches!(
                runtime.block_on(read(
                    &RobinhoodAgentic::default(),
                    &hub.cx(taji_robinhood::provider()),
                    &ask
                )),
                Err(VendorError::NoSource(_))
            ),
            "{ask:?}"
        );
    }
}

/// Robinhood's news is one symbol's, off the Legend window (`get_equity_news` left `tools/list` on 2026-09-28):
/// market news named on Robinhood is the wire's 501 `not_served`, never a call.
#[test]
fn market_news_off_robinhood_is_not_served() {
    use crate::hub::products::{ProductRefusal, now_ask, ordered};
    let refused = ordered(
        &now_ask(DataProduct::News, InstrumentClass::Equity),
        Some(taji_robinhood::provider()),
        None,
        &[taji_robinhood::provider()],
    );
    assert!(
        matches!(&refused, Err(ProductRefusal::NotServed { skipped, .. }) if skipped.iter().map(|(p, _)| *p).eq([taji_robinhood::provider()])),
        "{refused:?}"
    );
}

/// The source's live login is the one under the record
/// `robinhood-agentic`, not another record of the same plugin.
#[test]
fn the_live_login_is_the_robinhood_agentic_record() {
    use taji_brokerage::egress::Grant;
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let hub = Hub::new(Vec::new(), runtime.handle().clone());
    let admit = |record: &str, value: &str| {
        hub.egress().admit(Grant {
            plugin: taji_robinhood::source::FACTS.id,
            record,
            identity: &["token"],
            fields: vec![("token", zeroize::Zeroizing::new(value.to_owned()))],
            hosts: &[],
            reveal: &[],
        })
    };
    let live = admit("robinhood-agentic", "live");
    admit("elsewhere", "other");
    let cx = hub.cx(taji_robinhood::provider());
    let login = cx.login(Some(Env::Live)).expect("the live login");
    assert_eq!(login.id(), live.id());
}
