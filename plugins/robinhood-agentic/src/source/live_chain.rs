//! A live option chain: one expiry's contracts listed by [`AgenticChain`],
//! narrowed to the ask's `right` and strikes, held in the poll's option
//! rotation beside the held quote contracts ([`RhPoller::subscribe_chain`]) and,
//! with the Legend window seated, in its stream ([`WindowStream::hold_chain`]).
//! A contract in the window's view pushes its quote, prints, greeks and open
//! interest and leaves the rotation; the rest are polled (Decision 8). Each
//! update is folded into its contract's row ([`fold`]) and relayed
//! ([`ticks::chain_relay`]); a poll row stamped in or before the second of the
//! contract's last pushed quote is dropped, so a contract leaving view never steps back.

use std::sync::Arc;

use futures_util::StreamExt;
use rust_decimal::prelude::ToPrimitive;
use serde_json::Value;
use taji_plugin::Cx;
use taji_plugin::vendor::brokerage::chain::{ChainRow, bare_underlying};
use taji_plugin::vendor::brokerage::{Instrument, Subject};
use taji_plugin::vendor::{TickAsk, TickEvent, TickTx, VendorError, ticks};
use taji_robinhood_reads::chain::{ChainCalls, contract_row};
use taji_robinhood_reads::market;
use tokio::sync::broadcast;

use super::chain::AgenticChain;
use crate::mcp::McpSession;
use crate::mcp::poll::RhPoller;
use crate::window::stream::{Pushed, WindowStream};

/// Why a live chain is not served: it is one expiry.
pub(super) const NO_EXPIRY: &str = "a live chain takes expiry";

/// `ask`'s chain onto `tx` until it ends, `Shut` at each edge out of the regular session, and the event that ends it:
/// `Refused` for no expiry or none of its contracts inside the ask, else `Lapsed`.
pub(super) async fn chain_live(
    session: &McpSession,
    (poller, window): (&Arc<RhPoller>, Option<&WindowStream>),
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
    let pushed = window.map(|w| pushed_by_line(w, &ids));
    let polled = (poller.subscribe_chain(&ids).into_iter().enumerate())
        .map(|(i, rx)| (i, rows(rx).map(Update::Polled).boxed()));
    // A window's receiver ends with its stream, which leaves the poll's rows; only the poll's end ends the chain.
    let pushed = (pushed.into_iter().flatten()).map(|(i, rx)| {
        let rows = rows(rx).map(Update::Pushed);
        (i, rows.chain(futures_util::stream::pending()).boxed())
    });
    let held = held.into_iter().map(Line::new).collect();
    let relay = ticks::chain_relay(cx, tx, held, polled.chain(pushed), |line, update, now| {
        Ok(fold(&underlying, line, update, now))
    });
    tokio::select! {
        end = relay => end.unwrap_or_else(|| TickEvent::Lapsed("the robinhood-agentic poll ended".into())),
        never = shut_at_edges(poller, ask, tx) => match never {},
    }
}

/// `Shut` onto `tx` at each edge out of the poll's window for `ask` ([`super::shut_in`]), where its rows stop.
async fn shut_at_edges(poller: &RhPoller, ask: &TickAsk, tx: &TickTx) -> std::convert::Infallible {
    let shut = |windows| super::shut_in(ask.class, ask.product, windows);
    let mut windows = poller.windows();
    let mut was = shut(*windows.borrow_and_update());
    while windows.changed().await.is_ok() {
        let now = shut(*windows.borrow_and_update());
        if let (None, Some(why)) = (&was, &now) {
            let _ = tx.send(TickEvent::Shut(why.clone()));
        }
        was = now;
    }
    std::future::pending().await
}

/// The window's receiver of each contract of `ids` an instrument spells, beside its line's index.
fn pushed_by_line(
    window: &WindowStream,
    ids: &[(String, String)],
) -> Vec<(usize, broadcast::Receiver<Pushed>)> {
    let (lines, contracts): (Vec<usize>, Vec<Subject>) = (ids.iter().enumerate())
        .filter_map(|(i, (occ, _))| Some((i, Subject::Instrument(Instrument::of_symbol(occ)?))))
        .unzip();
    lines
        .into_iter()
        .zip(window.hold_chain(&contracts))
        .collect()
}

/// One contract of a live chain: its listing and the row last sent.
pub(super) struct Line {
    listing: Value,
    row: Option<ChainRow>,
    /// The vendor time of its last pushed quote.
    pushed: Option<jiff::Timestamp>,
}

impl Line {
    pub(super) fn new(listing: Value) -> Self {
        Self {
            listing,
            row: None,
            pushed: None,
        }
    }
}

/// One update of a contract: the poll's quote row, or a row the window pushed.
pub(super) enum Update {
    Polled(Value),
    Pushed(Pushed),
}

/// `update` folded into `line`'s row at `now` (UTC seconds): the row to send, or `None` for a poll row stamped in or
/// before the last pushed quote's second, or a contract its listing does not read. A poll row is the whole quote; a
/// push moves its own fields on the last row sent.
pub(super) fn fold(
    underlying: &str,
    line: &mut Line,
    update: Update,
    now: i64,
) -> Option<ChainRow> {
    let row = match update {
        Update::Polled(quote) => {
            let joined = market::join_chain(vec![line.listing.clone()], &[quote], now);
            let row = contract_row(underlying, joined.first()?)?;
            if let (Some(pushed), Some(ts)) = (line.pushed, row.ts)
                && ts.as_second() <= pushed.as_second()
            {
                return None;
            }
            row
        }
        Update::Pushed(pushed) => {
            let mut row = (line.row.clone()).or_else(|| contract_row(underlying, &line.listing))?;
            let at = |ms: Option<i64>| ms.and_then(|ms| jiff::Timestamp::from_millisecond(ms).ok());
            match pushed {
                Pushed::Quote(book) => {
                    // A side that moved with no size stated no longer has the one it had, and a moved quote stales
                    // the poll's breakeven and chances of profit.
                    if book.bid != row.bid || book.ask != row.ask {
                        row.breakeven = None;
                        if let Some(p) = &mut row.probability {
                            (p.be_iv, p.be_short_iv) = (None, None);
                        }
                    }
                    let size =
                        |stated: Option<rust_decimal::Decimal>, kept: Option<u64>, moved: bool| {
                            (stated.and_then(|n| n.to_u64())).or(kept.filter(|_| !moved))
                        };
                    row.bid_size = size(book.bid_size, row.bid_size, book.bid != row.bid);
                    row.ask_size = size(book.ask_size, row.ask_size, book.ask != row.ask);
                    (row.bid, row.ask) = (book.bid, book.ask);
                    row.ts = at(book.at_ms).or_else(|| jiff::Timestamp::from_second(now).ok());
                    line.pushed = row.ts.max(line.pushed);
                }
                Pushed::Print(print) => {
                    row.last = Some(print.price);
                    row.last_ts = at(print.at_ms);
                    row.volume = (print.day_volume.and_then(|v| v.to_u64())).or(row.volume);
                }
                Pushed::Greeks(g) => {
                    row.iv = g.iv.or(row.iv);
                    row.delta = g.delta.or(row.delta);
                    row.gamma = g.gamma.or(row.gamma);
                    row.theta = g.theta.or(row.theta);
                    row.vega = g.vega.or(row.vega);
                    row.rho = g.rho.or(row.rho);
                }
                Pushed::Day(day) => {
                    row.open_interest =
                        (day.open_interest.and_then(|n| n.to_u64())).or(row.open_interest);
                }
            }
            row
        }
    };
    line.row = Some(row.clone());
    Some(row)
}

/// A receiver's items until its sender ends; a lag skips items a later one
/// restates.
fn rows<T: Clone + Send + 'static>(
    rx: broadcast::Receiver<T>,
) -> impl futures_util::Stream<Item = T> + Unpin + Send {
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
    use crate::mcp::poll::tests::{answer_options, hours, option_quote_calls, poller};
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

    /// A contract moving into view and out: the poll's row, then the window's quote and greeks folded onto it, a
    /// poll row stamped in or before the last pushed quote's second dropped, and a later poll row taken whole. Each fold is a row
    /// or none, never an end.
    #[test]
    fn a_contract_switching_view_never_steps_back() {
        use crate::window::dxlink::{Book, Greeks, Print};
        use crate::window::stream::Pushed;

        const T: i64 = 1_800_000_000;
        let listing = json!({
            "instrument_id": "call-10", "chain_symbol": "ZZA", "expiration_date": "2026-12-24",
            "strike": "10.0000", "type": "call", "tradability": "tradable", "multiplier": "100",
        });
        let polled = |at: i64, bid: &str| {
            let mut row = quote("call-10", bid);
            row["ts_utc"] = at.into();
            row["delta"] = "0.50".into();
            Update::Polled(row)
        };
        let d = |s: &str| Some(s.parse::<rust_decimal::Decimal>().unwrap());
        let mut line = Line::new(listing);
        let mut fold = |update| fold("ZZA", &mut line, update, T + 100);

        let row = fold(polled(T, "1.20")).expect("the poll's row");
        assert_eq!((row.bid, row.delta), (d("1.20"), d("0.50")));
        let row = fold(Update::Pushed(Pushed::Quote(Book {
            bid: d("1.25"),
            ask: d("1.35"),
            bid_size: None,
            ask_size: None,
            at_ms: Some((T + 2) * 1_000 + 500),
        })))
        .expect("the window's quote");
        assert_eq!(
            (row.bid, row.ask, row.delta),
            (d("1.25"), d("1.35"), d("0.50"))
        );
        let row = fold(Update::Pushed(Pushed::Greeks(Greeks {
            iv: d("0.31"),
            delta: d("0.52"),
            gamma: None,
            theta: None,
            vega: None,
            rho: None,
            at_ms: None,
        })))
        .expect("the window's greeks");
        assert_eq!(
            (row.bid, row.iv, row.delta),
            (d("1.25"), d("0.31"), d("0.52"))
        );
        let row = fold(Update::Pushed(Pushed::Print(Print {
            price: "1.30".parse().unwrap(),
            at_ms: Some((T + 3) * 1_000),
            day_volume: d("42"),
        })))
        .expect("the window's print");
        assert_eq!((row.last, row.volume), (d("1.30"), Some(42)));

        assert!(fold(polled(T + 1, "1.10")).is_none(), "older than the push");
        assert!(fold(polled(T + 2, "1.10")).is_none(), "the push's second");
        let row = fold(polled(T + 4, "1.15")).expect("newer than the push");
        assert_eq!((row.bid, row.delta), (d("1.15"), d("0.50")));
    }

    /// The window's quote states its sizes; one that states none clears the size of a side it moves and keeps the
    /// other's, and the next poll row states both again.
    #[test]
    fn a_pushed_quote_fills_its_sizes_and_a_moved_side_with_none_loses_its_own() {
        use crate::window::dxlink::Book;

        const T: i64 = 1_800_000_000;
        let listing = json!({
            "instrument_id": "call-10", "chain_symbol": "ZZA", "expiration_date": "2026-12-24",
            "strike": "10.0000", "type": "call", "tradability": "tradable", "multiplier": "100",
        });
        let d = |s: &str| Some(s.parse::<rust_decimal::Decimal>().unwrap());
        let mut line = Line::new(listing);
        let mut polled = quote("call-10", "1.20");
        polled["bid_size"] = 12.into();
        polled["ask_size"] = 7.into();
        let sizes = |row: ChainRow| (row.bid_size, row.ask_size);
        let row =
            fold("ZZA", &mut line, Update::Polled(polled.clone()), T).expect("the poll's row");
        assert_eq!(sizes(row), (Some(12), Some(7)));
        let mut push = |bid: &str, ask: &str, size: Option<&str>| {
            let book = Book {
                bid: d(bid),
                ask: d(ask),
                bid_size: size.and_then(d),
                ask_size: size.and_then(d),
                at_ms: Some(T * 1_000),
            };
            fold("ZZA", &mut line, Update::Pushed(Pushed::Quote(book)), T).expect("a pushed row")
        };
        assert_eq!(
            sizes(push("1.20", "1.30", None)),
            (Some(12), Some(7)),
            "nothing moved"
        );
        assert_eq!(
            sizes(push("1.25", "1.30", None)),
            (None, Some(7)),
            "the bid moved"
        );
        assert_eq!(
            sizes(push("1.25", "1.35", None)),
            (None, None),
            "the ask moved"
        );
        assert_eq!(
            sizes(push("1.30", "1.35", Some("30"))),
            (Some(30), Some(30)),
            "both stated"
        );
        polled["ts_utc"] = (T + 5).into();
        let row = fold("ZZA", &mut line, Update::Polled(polled), T + 5).expect("a later poll row");
        assert_eq!(sizes(row), (Some(12), Some(7)));
    }

    /// The poll's breakeven and chances of profit survive a quote that moves nothing and clear on the first
    /// that moves a side.
    #[test]
    fn a_moved_quote_clears_the_polls_breakeven_and_chances() {
        use crate::window::dxlink::Book;

        const T: i64 = 1_800_000_000;
        let listing = json!({
            "instrument_id": "call-10", "chain_symbol": "ZZA", "expiration_date": "2026-12-24",
            "strike": "10.0000", "type": "call", "tradability": "tradable", "multiplier": "100",
        });
        let d = |s: &str| Some(s.parse::<rust_decimal::Decimal>().unwrap());
        let mut line = Line::new(listing);
        let mut polled = quote("call-10", "1.20");
        polled["break_even"] = 11.5.into();
        polled["chance_of_profit_long"] = 0.4.into();
        polled["chance_of_profit_short"] = 0.6.into();
        let kept = |row: ChainRow| {
            let p = row.probability.unwrap();
            (row.breakeven, p.be_iv, p.be_short_iv)
        };
        let row = fold("ZZA", &mut line, Update::Polled(polled), T).expect("the poll's row");
        assert_eq!(kept(row), (d("11.5"), d("0.4"), d("0.6")));
        let mut push = |bid: &str| {
            let book = Book {
                bid: d(bid),
                ask: d("1.30"),
                bid_size: None,
                ask_size: None,
                at_ms: Some(T * 1_000),
            };
            fold("ZZA", &mut line, Update::Pushed(Pushed::Quote(book)), T).expect("a pushed row")
        };
        assert_eq!(
            kept(push("1.20")),
            (d("11.5"), d("0.4"), d("0.6")),
            "nothing moved"
        );
        assert_eq!(kept(push("1.25")), (None, None, None), "the bid moved");
    }

    /// A venue listing ZZA's one call, the 10 strike, on `expiry`.
    async fn one_call(expiry: jiff::civil::Date) -> MockServer {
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
        mount(
            &server,
            "get_option_instruments",
            json!({"type": "call"}),
            json!({"instruments": [instrument("call-10", "call", "10.0000", &date)]}),
        )
        .await;
        mount(
            &server,
            "get_option_instruments",
            json!({"type": "put"}),
            json!({"instruments": []}),
        )
        .await;
        server
    }

    /// A held chain is `Shut` once when the regular session closes and the poll's option rows stop.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_live_chain_shuts_at_the_session_edge() {
        let expiry = taji_plugin::clock::now()
            .in_tz("America/New_York")
            .unwrap()
            .date()
            .checked_add(jiff::Span::new().days(7))
            .unwrap();
        let server = one_call(expiry).await;
        let (poll, fake, _, regular) = hours(|_| Ok(Vec::new()), |_| Vec::new(), None, true, true);
        answer_options(&fake, vec![quote("call-10", "1.20")]);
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
        tokio::time::timeout(Duration::from_secs(10), rx.recv())
            .await
            .expect("a row within a pass")
            .expect("open");
        regular.store(false, std::sync::atomic::Ordering::Relaxed);
        let shut = "robinhood-agentic: option quotes publish 09:30 to 16:15 ET on trading days";
        let edge = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                match rx.recv().await.expect("open") {
                    TickEvent::Shut(why) if why == shut => return,
                    _ => {}
                }
            }
        })
        .await;
        assert!(edge.is_ok(), "no Shut at the session's close");
    }

    /// With the window seated, a contract's `Quote` row goes out as its chain row though the poll answers none.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_contract_in_view_pushes_its_chain_row() {
        let expiry = taji_plugin::clock::now()
            .in_tz("America/New_York")
            .unwrap()
            .date()
            .checked_add(jiff::Span::new().days(7))
            .unwrap();
        let server = one_call(expiry).await;
        let (poll, _fake) = poller(|_| Ok(Vec::new()), true);
        let launch = Arc::new(crate::window::stream::tests::Unanswered::default());
        let dir = tempfile::tempdir().unwrap();
        let shared = crate::window::stream::tests::shared(&launch, dir.path());
        let window = Arc::new(crate::window::stream::WindowStream::window(shared.end()));
        shared.seat(&window);
        let rh = RobinhoodAgentic {
            held: Some(Arc::new(session_primed(
                server.uri(),
                Duration::from_secs(5),
            ))),
            polled: Some(poll),
            window: Some(shared),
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
        let occ = taji_plugin::vendor::brokerage::intent::occ_symbol(
            "ZZA",
            expiry,
            "10".parse().unwrap(),
            OptionRight::Call,
        )
        .unwrap();
        let spelled =
            crate::window::stream::spell(&format!("option:{occ}").parse().unwrap()).unwrap();
        let frame = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                window.deliver_ticks(vec![json!({"eventType": "Quote", "eventSymbol": &spelled,
                    "bidPrice": 1.25, "askPrice": 1.35, "bidTime": 1_800_000_000_000_i64})]);
                if let Ok(frame) = rx.try_recv() {
                    return frame;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .expect("a pushed row");
        assert!(
            matches!(&frame, TickEvent::Shut(row) if *row == format!("{occ} Some(1.25)")),
            "{frame:?}"
        );
    }

    /// A contract no instrument spells holds no window receiver, and the next contract's rows reach its own line.
    #[test]
    fn a_window_receiver_pairs_with_its_own_contract() {
        let launch = Arc::new(crate::window::stream::tests::Unanswered::default());
        let dir = tempfile::tempdir().unwrap();
        let shared = crate::window::stream::tests::shared(&launch, dir.path());
        let window = WindowStream::window(shared.end());
        let ids: Vec<(String, String)> = [
            "ZZA261224C00010000",
            "ZZA261332C00012500",
            "ZZA261224C00015000",
        ]
        .iter()
        .enumerate()
        .map(|(i, occ)| (occ.to_string(), format!("id-{i}")))
        .collect();
        let mut pushed = pushed_by_line(&window, &ids);
        assert_eq!(
            pushed.iter().map(|(i, _)| *i).collect::<Vec<_>>(),
            [0, 2],
            "the month-13 contract holds none"
        );
        let spelled =
            crate::window::stream::spell(&"option:ZZA261224C00015000".parse().unwrap()).unwrap();
        window.deliver_ticks(vec![json!({"eventType": "Quote", "eventSymbol": spelled,
            "bidPrice": 1.25, "askPrice": 1.35, "bidTime": 1_800_000_000_000_i64})]);
        assert!(pushed[0].1.try_recv().is_err());
        assert!(matches!(pushed[1].1.try_recv(), Ok(Pushed::Quote(_))));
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
