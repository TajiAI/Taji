//! A live option chain off the MCP alone: one expiry's contracts listed by
//! [`AgenticChain`], narrowed to the ask's `right` and strikes, held in the
//! poll's option rotation behind the held quote contracts
//! ([`RhPoller::subscribe_chain`]), each polled quote row folded into its
//! contract's row and relayed ([`ticks::chain_relay`]).

use std::sync::Arc;

use serde_json::Value;
use taji_plugin::Cx;
use taji_plugin::vendor::brokerage::chain::bare_underlying;
use taji_plugin::vendor::{TickAsk, TickEvent, TickTx, VendorError, ticks};
use taji_robinhood_reads::chain::{ChainCalls, contract_row};
use taji_robinhood_reads::market;
use tokio::sync::broadcast;

use super::chain::AgenticChain;
use crate::mcp::McpSession;
use crate::mcp::poll::RhPoller;

/// Why a live chain is not served: it is one expiry.
pub(super) const NO_EXPIRY: &str = "a live chain takes expiry";

/// `ask`'s chain onto `tx` until it ends, and the event that ends it: `Refused`
/// for no expiry or none of its contracts inside the ask, else `Lapsed`.
pub(super) async fn chain_live(
    session: &McpSession,
    poller: &Arc<RhPoller>,
    cx: &Cx,
    ask: &TickAsk,
    tx: &TickTx,
) -> TickEvent {
    let underlying = bare_underlying(&ask.asked.key());
    let Some(expiry) = ask.expiry.map(|d| d.to_string()) else {
        return TickEvent::Refused {
            status: 400,
            why: NO_EXPIRY.into(),
        };
    };
    let calls = AgenticChain(session);
    let listed = async {
        let (listed, _) = calls.listing(&underlying).await?;
        let (contracts, _) = calls.instruments(&underlying, &listed, &expiry).await?;
        Ok::<_, VendorError>(market::join_listing(contracts, &listed))
    };
    let contracts: Vec<Value> = match cx.call(listed).await {
        Ok(contracts) => contracts,
        Err(e) => return TickEvent::Lapsed(format!("robinhood-agentic: {e}")),
    };
    let (held, ids): (Vec<Value>, Vec<(String, String)>) = contracts
        .into_iter()
        .filter_map(|c| {
            let row = contract_row(&underlying, &c).filter(|row| !ask.narrows(row))?;
            let id = c["instrument_id"].as_str()?.to_string();
            Some((c, (row.contract, id)))
        })
        .unzip();
    if held.is_empty() {
        return TickEvent::Refused {
            status: 400,
            why: format!(
                "robinhood-agentic: no contract of {underlying} {expiry} inside the filter"
            ),
        };
    }
    let rxs = (poller.subscribe_chain(&ids).into_iter().enumerate()).map(|(i, rx)| (i, rows(rx)));
    ticks::chain_relay(cx, tx, held, rxs, |contract, quote: Value, now| {
        let joined = market::join_chain(vec![contract.clone()], &[quote], now);
        Ok(joined.first().and_then(|c| contract_row(&underlying, c)))
    })
    .await
    .unwrap_or_else(|| TickEvent::Lapsed("the robinhood-agentic poll ended".into()))
}

/// A contract's quote rows until its poll ends; a lag skips rows a later one
/// restates.
fn rows(rx: broadcast::Receiver<Value>) -> impl futures_util::Stream<Item = Value> + Unpin {
    Box::pin(futures_util::stream::unfold(rx, |mut rx| async move {
        loop {
            match rx.recv().await {
                Ok(row) => return Some((row, rx)),
                Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => return None,
            }
        }
    }))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::time::Duration;

    use serde_json::json;
    use taji_plugin::vendor::brokerage::chain::ChainRow;
    use taji_plugin::vendor::brokerage::data_request::Access;
    use taji_plugin::vendor::brokerage::egress::Login;
    use taji_plugin::vendor::brokerage::{
        DataProduct, EquitySession, Get, InstrumentClass, OptionRight,
    };
    use taji_plugin::vendor::{Env, Gate, Host, Plan, Source, Span, Warm, tick_channel};
    use wiremock::matchers::{body_partial_json, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::mcp::poll::tests::{answer_options, option_quote_calls, poller};
    use crate::mcp::session::tests::session_primed;
    use crate::source::{FACTS, RobinhoodAgentic};

    /// One gate, and each chain row as `Shut("<contract> <bid>")`.
    struct Rows(Arc<Gate>);

    impl Host for Rows {
        fn gate(&self, _: &str) -> Result<Arc<Gate>, VendorError> {
            Ok(self.0.clone())
        }
        fn access(&self, _: &str, _: InstrumentClass, _: Option<DataProduct>) -> Option<Access> {
            None
        }
        fn seat_grants(&self, _: &str, _: Plan) {}
        fn forget_grants(&self, _: &str) {}
        fn why_not(&self, _: &str, _: InstrumentClass, _: DataProduct, _: Span) -> Option<String> {
            None
        }
        fn lapse(&self, _: &str, _: &str) {}
        fn keep_warm(&self, _: &str, _: Duration, _: Warm) {}
        fn login(&self, _: &str, _: Option<Env>) -> Option<Login> {
            None
        }
        fn chain_frame(&self, _: &str, row: ChainRow, _: i64) -> Option<TickEvent> {
            Some(TickEvent::Shut(format!("{} {:?}", row.contract, row.bid)))
        }
    }

    fn rpc(data: Value) -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_json(json!({
            "jsonrpc": "2.0",
            "id": 1,
            "result": {"structuredContent": {"data": data}},
        }))
    }

    /// `name`'s answer where its arguments include `arguments`.
    async fn mount(server: &MockServer, name: &str, arguments: Value, data: Value) {
        Mock::given(method("POST"))
            .and(path("/mcp/trading"))
            .and(body_partial_json(json!({
                "method": "tools/call",
                "params": {"name": name, "arguments": arguments},
            })))
            .respond_with(rpc(data))
            .mount(server)
            .await;
    }

    fn instrument(id: &str, kind: &str, strike: &str, expiry: &str) -> Value {
        json!({
            "id": id, "chain_id": "c1", "chain_symbol": "ZZA", "expiration_date": expiry,
            "strike_price": strike, "type": kind, "state": "active", "tradability": "tradable",
            "trade_value_multiplier": "100.0000",
        })
    }

    fn quote(id: &str, bid: &str) -> Value {
        json!({
            "instrument_id": id, "symbol": "ZZA", "bid": bid, "ask": "1.30",
            "ts_utc": taji_plugin::clock::now().as_second(),
        })
    }

    fn chain_ask(expiry: jiff::civil::Date) -> TickAsk {
        TickAsk {
            class: InstrumentClass::Option,
            product: DataProduct::Chains,
            asked: "equity:ZZA".parse().unwrap(),
            from: None,
            expiry: Some(expiry),
            right: Some(OptionRight::Call),
            strike_min: None,
            strike_max: Some("12.5".parse().unwrap()),
            words: BTreeMap::new(),
            session: EquitySession::Regular,
        }
    }

    /// An expiry's contracts inside the ask's right and strikes join the poll's
    /// option rotation, and each quote row the poll answers for one goes out
    /// as its contract's chain row; a contract the ask narrows out is neither
    /// asked nor relayed.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_live_chain_relays_the_polled_quotes_of_its_contracts() {
        let expiry = taji_plugin::clock::now()
            .in_tz("America/New_York")
            .unwrap()
            .date()
            .checked_add(jiff::Span::new().days(7))
            .unwrap();
        let date = expiry.to_string();
        let server = MockServer::start().await;
        mount(
            &server,
            "get_option_chains",
            json!({}),
            json!({"chains": [{"id": "c1", "symbol": "ZZA", "trade_value_multiplier": "100",
                "expiration_dates": [&date]}]}),
        )
        .await;
        let calls = [
            instrument("call-10", "call", "10.0000", &date),
            instrument("call-12", "call", "12.5000", &date),
            instrument("call-15", "call", "15.0000", &date),
        ];
        mount(
            &server,
            "get_option_instruments",
            json!({"type": "call"}),
            json!({"instruments": calls}),
        )
        .await;
        mount(
            &server,
            "get_option_instruments",
            json!({"type": "put"}),
            json!({"instruments": [instrument("put-10", "put", "10.0000", &date)]}),
        )
        .await;
        let (poll, fake) = poller(|_| Ok(Vec::new()), true);
        answer_options(
            &fake,
            vec![quote("call-10", "1.20"), quote("put-10", "0.40")],
        );
        let rh = RobinhoodAgentic {
            held: Some(Arc::new(session_primed(
                server.uri(),
                Duration::from_secs(5),
            ))),
            polled: Some(poll),
            ..RobinhoodAgentic::default()
        };
        let host: Arc<dyn Host> = Arc::new(Rows(Arc::new(Gate::new(8))));
        let cx = Cx::hub(
            Arc::downgrade(&host),
            tokio::runtime::Handle::current(),
            FACTS.id,
        );
        let (tx, mut rx) = tick_channel(64);
        let _held = rh.open_ticks(&cx, &chain_ask(expiry), tx).expect("opened");
        let frame = tokio::time::timeout(Duration::from_secs(10), rx.recv())
            .await
            .expect("a row within a pass")
            .expect("open");
        let occ = taji_plugin::vendor::brokerage::intent::occ_symbol(
            "ZZA",
            expiry,
            "10".parse().unwrap(),
            OptionRight::Call,
        )
        .unwrap();
        assert!(
            matches!(&frame, TickEvent::Shut(row) if *row == format!("{occ} Some(1.20)")),
            "{frame:?}"
        );
        let asked: Vec<String> = option_quote_calls(&fake).concat();
        assert!(asked.contains(&"call-10".to_string()) && asked.contains(&"call-12".to_string()));
        assert!(!asked.iter().any(|id| id == "call-15" || id == "put-10"));
        assert!(rx.try_recv().is_err(), "the put is not relayed");
    }

    /// Routing passes over a live chain with no expiry, and takes one with.
    #[test]
    fn a_live_chain_takes_expiry() {
        let mut ask = Get {
            product: DataProduct::Chains,
            provider: None,
            class: None,
            symbols: vec!["equity:ZZA".parse().unwrap()],
            timeframe: None,
            adjustment: None,
            session: None,
            words: BTreeMap::new(),
            limit: None,
            from: None,
            to: 0,
            at: None,
        };
        assert_eq!(
            (FACTS.refuses)(DataProduct::Chains, &ask).as_deref(),
            Some(NO_EXPIRY)
        );
        ask.words.insert("expiry".into(), "2026-12-24".into());
        assert_eq!((FACTS.refuses)(DataProduct::Chains, &ask), None);
    }
}
