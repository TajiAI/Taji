//! IBKR's source tests that read hub-private items: they stay beside the hub.

use std::sync::Arc;

use rust_decimal::Decimal;
use taji_brokerage::chain::ChainRow;
use taji_brokerage::data_request::Access;
use taji_brokerage::reference;
use taji_brokerage::{DataProduct, EquitySession, InstrumentClass, OptionRight, Subject};
use taji_ibkr::ibapi::contracts::tick_types::TickType;
use taji_ibkr::ibapi::contracts::{Contract, ContractDetails};
use taji_ibkr::ibapi::market_data::TickLast;
use taji_ibkr::ibapi::market_data::realtime::TickTypes;
use taji_ibkr::ibapi::subscriptions::SubscriptionItem;
use taji_ibkr::source::fake::*;
use taji_ibkr::source::*;
use taji_ibkr::{Dial, IbkrError, Snapshot, Tws, data};
use taji_plugin::vendor::{Span, TickAsk, TickEvent, VendorError};
use taji_types::px;

mod chain_tests;
mod raw_tests;

/// A continuous future is refused before any dial; a future's book is its
/// listing's own, an equity's smart depth on SMART.
#[tokio::test]
async fn a_futures_book_is_its_exchanges_and_a_continuous_one_is_refused() {
    use std::sync::Arc;
    use taji_ibkr::fake::FakeTws;
    let (tx, _rx) = crate::hub::tick_channel(16);
    let ask = |class, symbol: &str| TickAsk {
        class,
        product: DataProduct::Depth,
        asked: Subject::of_row(class, symbol).unwrap(),
        from: None,
        expiry: None,
        right: None,
        strike_min: None,
        strike_max: None,
        words: Default::default(),
        session: EquitySession::H24,
    };
    let hub = crate::hub::Hub::new(Vec::new(), tokio::runtime::Handle::current());
    let continuous = TickAsk {
        product: DataProduct::Quotes,
        ..ask(InstrumentClass::Future, "@MNQ")
    };
    assert!(matches!(
        open_ticks(&Ibkr::default(), &hub.cx(taji_ibkr::provider()), &continuous, tx.clone()),
        Err(VendorError::NoContinuous(why)) if why == taji_ibkr::NO_CONTINUOUS
    ));
    for (class, symbol, details, smart) in [
        (
            InstrumentClass::Future,
            "MNQZ26",
            mnq("MNQZ6", "20261218", 1),
            "No",
        ),
        (
            InstrumentClass::Equity,
            "AAPL",
            ContractDetails {
                contract: Contract::stock("AAPL").build(),
                ..ContractDetails::default()
            },
            "Yes",
        ),
    ] {
        let fake = Arc::new(FakeTws::default());
        fake.details(vec![details]);
        let tws: Arc<dyn Tws> = fake.clone();
        let task = tokio::spawn({
            let (tws, tx, ask) = (tws.clone(), tx.clone(), ask(class, symbol));
            async move { one_live(tws.as_ref(), &ask, &tx).await }
        });
        crate::hub::tests::settle("the book opened", || {
            !fake.streams.lock().unwrap().is_empty()
        })
        .await;
        let root = if symbol == "AAPL" { "AAPL" } else { "MNQ" };
        assert_eq!(
            *fake.streams.lock().unwrap(),
            [format!("market_depth {root} {BOOK_ROWS} {smart}")]
        );
        task.abort();
    }
}

/// A hub holding IBKR's probe as it answered each class.
fn planned(classes: &[(InstrumentClass, Option<Access>)]) -> Arc<crate::hub::Hub> {
    let hub = crate::hub::Hub::new(Vec::new(), tokio::runtime::Handle::current());
    let probed = classes.iter().copied().collect();
    hub.seat_grants(taji_ibkr::provider(), grants_of(&probed));
    hub
}

/// Why `class`'s `product` does not stream on the plan `held` holds.
fn streams(held: &crate::hub::Hub, class: InstrumentClass, product: DataProduct) -> Option<String> {
    held.cx(taji_ibkr::provider())
        .why_not(class, product, Span::Live)
}

/// Delayed data streams quotes, a chain and halt status alone; an unknown
/// plan dials to learn it; a refused class streams nothing, yet still answers
/// the contract reads IB serves with no data permission, and nothing else.
#[tokio::test]
async fn a_class_streams_and_answers_what_its_plan_grants() {
    use DataProduct::{Bars, Chains, Depth, Imbalance, Quotes, Status, Trades};
    let equity = InstrumentClass::Equity;
    for product in [Quotes, Trades, Depth, Bars] {
        for plan in [None, Some(Access::Realtime)] {
            let held = planned(&[(equity, plan)]);
            assert_eq!(
                streams(&held, equity, product),
                None,
                "{plan:?} {product:?}"
            );
        }
        assert_eq!(
            streams(
                &planned(&[(equity, Some(Access::Refused))]),
                equity,
                product
            ),
            Some(format!("your plan refuses equity {}", product.wire()))
        );
    }
    let held = planned(&[(equity, Some(Access::Delayed { late_s: 900 }))]);
    for product in [Quotes, Chains, Status] {
        assert_eq!(streams(&held, equity, product), None, "{product:?}");
    }
    for product in [Trades, Depth, Imbalance, Bars] {
        assert_eq!(
            streams(&held, equity, product),
            Some(format!(
                "your plan streams equity 15 min late, and no {}",
                product.wire()
            ))
        );
    }
    let held = planned(&[(InstrumentClass::Index, Some(Access::Refused))]);
    let access = |product| {
        held.grants()
            .access(taji_ibkr::provider(), InstrumentClass::Index, Some(product))
    };
    for product in [DataProduct::Search, DataProduct::Instrument] {
        assert_eq!(access(product), Some(Access::Realtime), "{product:?}");
    }
    for product in [DataProduct::Quotes, DataProduct::Bars, DataProduct::News] {
        assert_eq!(access(product), Some(Access::Refused), "{product:?}");
    }
}

/// Through the dial: the listing, the stream, each print at IB's time, and
/// the stream's end.
#[tokio::test]
async fn prints_stream_through_the_dial() {
    use std::sync::Arc;
    use taji_ibkr::fake::FakeTws;
    let held = planned(&[(InstrumentClass::Equity, Some(Access::Realtime))]);
    let fake = Arc::new(FakeTws::default());
    fake.details(vec![ContractDetails {
        contract: Contract::stock("PRNT").build(),
        ..ContractDetails::default()
    }]);
    let tws: Arc<dyn Tws> = fake.clone();
    let dial: Dial = Arc::new(move |_| {
        let tws = tws.clone();
        Box::pin(async move { Ok(tws) })
    });
    let (tx, mut rx) = crate::hub::tick_channel(16);
    let ask = TickAsk {
        class: InstrumentClass::Equity,
        product: DataProduct::Trades,
        asked: "equity:PRNT".parse().unwrap(),
        from: None,
        expiry: None,
        right: None,
        strike_min: None,
        strike_max: None,
        words: Default::default(),
        session: EquitySession::H24,
    };
    let task =
        tokio::spawn(async move { live(&dial, &ask, &held.cx(taji_ibkr::provider()), &tx).await });
    crate::hub::tests::settle("the stream opened", || {
        !fake.streams.lock().unwrap().is_empty()
    })
    .await;
    assert_eq!(*fake.streams.lock().unwrap(), ["tick_by_tick PRNT"]);
    let trade = TickLast {
        time: at(OPEN),
        price: 200.5,
        size: 3.0,
        attributes: taji_ibkr::ibapi::market_data::historical::TickAttributeLast {
            past_limit: false,
            unreported: false,
        },
        exchange: "NASDAQ".into(),
        special_conditions: "T".into(),
    };
    assert!(fake.push_trade(Ok(SubscriptionItem::Data(trade))));
    assert!(fake.push_trade(Err(IbkrError::Notice {
        code: 10189,
        message: "no tick-by-tick subscription".into(),
    })));
    assert_eq!(
        task.await.unwrap(),
        TickEvent::PlanRefused("10189: no tick-by-tick subscription".into())
    );
    let Ok(TickEvent::Trade(print)) = rx.try_recv() else {
        panic!("a print");
    };
    assert_eq!(
        (
            print.symbol.as_str(),
            print.price,
            print.size,
            print.ts_event
        ),
        (
            "PRNT",
            rust_decimal::Decimal::new(2005, 1),
            Some(3.into()),
            Some(OPEN * 1_000_000_000)
        )
    );
    assert_eq!(
        (print.conditions, print.exchange),
        (vec!["T".to_string()], None)
    );
}

/// `product` on equity AAPL through a dial on `fake`, with a real-time
/// plan.
fn live_aapl(
    fake: &std::sync::Arc<taji_ibkr::fake::FakeTws>,
    product: DataProduct,
    tx: crate::hub::TickTx,
) -> tokio::task::JoinHandle<TickEvent> {
    use std::sync::Arc;
    let held = planned(&[(InstrumentClass::Equity, Some(Access::Realtime))]);
    fake.details(vec![ContractDetails {
        contract: Contract::stock("AAPL").build(),
        ..ContractDetails::default()
    }]);
    let tws: Arc<dyn Tws> = fake.clone();
    let dial: Dial = Arc::new(move |_| {
        let tws = tws.clone();
        Box::pin(async move { Ok(tws) })
    });
    let ask = TickAsk {
        class: InstrumentClass::Equity,
        product,
        asked: "equity:AAPL".parse().unwrap(),
        from: None,
        expiry: None,
        right: None,
        strike_min: None,
        strike_max: None,
        words: Default::default(),
        session: EquitySession::H24,
    };
    tokio::spawn(async move { live(&dial, &ask, &held.cx(taji_ibkr::provider()), &tx).await })
}

/// A book IB refuses for want of a subscription ends as the plan's
/// refusal, in IB's words.
#[tokio::test]
async fn a_book_notice_354_is_a_plan_refusal() {
    let fake = std::sync::Arc::new(taji_ibkr::fake::FakeTws::default());
    let (tx, _rx) = crate::hub::tick_channel(16);
    let task = live_aapl(&fake, DataProduct::Depth, tx);
    crate::hub::tests::settle("the book opened", || {
        !fake.streams.lock().unwrap().is_empty()
    })
    .await;
    assert!(fake.push_depth(Ok(SubscriptionItem::Notice(
        taji_ibkr::ibapi::notices::Notice {
            request_id: None,
            code: 354,
            message: "not subscribed".into(),
            error_time: None,
            advanced_order_reject_json: None,
        }
    ))));
    assert_eq!(
        task.await.unwrap(),
        TickEvent::PlanRefused("354: not subscribed".into())
    );
}

/// 10167 on a quote stream is an advisory: the delayed ticks after it
/// are rows, and the stream goes on.
#[tokio::test]
async fn a_delayed_advisory_keeps_the_quote_stream() {
    use taji_ibkr::ibapi::contracts::tick_types::TickType;
    let fake = std::sync::Arc::new(taji_ibkr::fake::FakeTws::default());
    let (tx, mut rx) = crate::hub::tick_channel(16);
    let task = live_aapl(&fake, DataProduct::Quotes, tx);
    crate::hub::tests::settle("the quotes opened", || {
        !fake.streams.lock().unwrap().is_empty()
    })
    .await;
    assert!(fake.push_tick(Ok(SubscriptionItem::Notice(
        taji_ibkr::ibapi::notices::Notice {
            request_id: None,
            code: 10167,
            message: "Displaying delayed market data.".into(),
            error_time: None,
            advanced_order_reject_json: None,
        }
    ))));
    for tick in [
        price(TickType::DelayedBid, 10.0),
        price(TickType::DelayedAsk, 10.5),
    ] {
        assert!(fake.push_tick(Ok(SubscriptionItem::Data(tick))));
    }
    crate::hub::tests::settle("two quotes", || rx.len() >= 2).await;
    assert!(!task.is_finished(), "{:?}", quote_rows(&mut rx));
    assert_eq!(quote_rows(&mut rx).len(), 2);
    task.abort();
}

/// The Gateway up after boot: the plan is unknown, the first dial probes
/// it, and the gate follows what it learned. A known plan is probed again
/// only on a redial after a latch.
#[tokio::test(start_paused = true)]
async fn the_first_dial_learns_the_plan_and_the_gate_follows_it() {
    use std::sync::Arc;
    use taji_ibkr::fake::FakeTws;
    let held = planned(&[]);
    let fake = Arc::new(FakeTws::default());
    fake.details(vec![ContractDetails {
        contract: Contract::stock("LRN").build(),
        ..ContractDetails::default()
    }]);
    let delayed = Snapshot {
        ticks: vec![66],
        ..Snapshot::default()
    };
    *fake.snapshot.lock().unwrap() = Some(delayed);
    let tws: Arc<dyn Tws> = fake.clone();
    let cx = held.cx(taji_ibkr::provider());
    let learned = cx.clone();
    let dial: Dial = Arc::new(move |_| {
        let (tws, learned) = (tws.clone(), learned.clone());
        Box::pin(async move {
            learn(tws.as_ref(), false, &learned).await;
            Ok(tws)
        })
    });
    let equity = InstrumentClass::Equity;
    assert_eq!(streams(&held, equity, DataProduct::Trades), None);
    let (tx, _rx) = crate::hub::tick_channel(16);
    assert_eq!(
        live(
            &dial,
            &TickAsk {
                class: equity,
                product: DataProduct::Trades,
                asked: "equity:LRN".parse().unwrap(),
                from: None,
                expiry: None,
                right: None,
                strike_min: None,
                strike_max: None,
                words: Default::default(),
                session: EquitySession::H24,
            },
            &cx,
            &tx
        )
        .await,
        TickEvent::PlanRefused("ibkr your plan streams equity 15 min late, and no trades".into())
    );
    assert!(fake.streams.lock().unwrap().is_empty(), "nothing opened");
    let access = || held.grants().access(taji_ibkr::provider(), equity, None);
    assert_eq!(access(), Some(Access::Delayed { late_s: 900 }));
    assert_eq!(streams(&held, equity, DataProduct::Quotes), None);
    assert_eq!(
        streams(&held, equity, DataProduct::Bars).as_deref(),
        Some("your plan streams equity 15 min late, and no bars")
    );

    let realtime = Snapshot {
        ticks: vec![1, 2, 4],
        ..Snapshot::default()
    };
    *fake.snapshot.lock().unwrap() = Some(realtime);
    *fake.smart.lock().unwrap() = vec![smart("Q", "NASDAQ")];
    let named = async || {
        data::exchange_names(fake.as_ref(), "hub-redial")
            .await
            .unwrap()
    };
    assert_eq!(named().await["Q"], "NASDAQ");
    *fake.smart.lock().unwrap() = vec![smart("Q", "ISLAND")];
    learn(fake.as_ref(), false, &cx).await;
    assert_eq!(
        access(),
        Some(Access::Delayed { late_s: 900 }),
        "a known plan is not asked again"
    );
    assert_eq!(named().await["Q"], "NASDAQ", "the names outlive a dial");
    learn(fake.as_ref(), true, &cx).await;
    assert_eq!(
        access(),
        Some(Access::Realtime),
        "a redial after a latch asks"
    );
    assert_eq!(named().await["Q"], "ISLAND", "and asks the names again");
    assert_eq!(streams(&held, equity, DataProduct::Bars), None);
}

/// AAPL's SMART chain on 2026-12-18 with `strikes` listed as calls
/// (conid 100 + i), the underlying's last 200.
fn aapl_calls(strikes: &[f64]) -> taji_ibkr::fake::FakeTws {
    let fake = taji_ibkr::fake::FakeTws::default();
    let mut stock = ContractDetails {
        contract: Contract::stock("AAPL").build(),
        ..ContractDetails::default()
    };
    stock.contract.contract_id = 100_001;
    fake.details(vec![stock]);
    *fake.chains.lock().unwrap() = vec![taji_ibkr::fake::ChainRow {
        trading_class: "AAPL".into(),
        multiplier: "100".into(),
        exchange: "SMART".into(),
        expirations: vec!["20261218".into()],
        strikes: strikes.to_vec(),
    }];
    fake.snapshots.lock().unwrap().push((
        100_001,
        Snapshot {
            ticks: vec![68],
            last: Some(200.0),
            ..Snapshot::default()
        },
    ));
    let details = strikes
        .iter()
        .enumerate()
        .map(|(i, &strike)| {
            let mut contract = Contract::option(
                "AAPL",
                "20261218".parse().unwrap(),
                strike,
                taji_ibkr::ibapi::contracts::OptionRight::Call,
            );
            contract.contract_id = 100 + i32::try_from(i).unwrap();
            contract.trading_class = "AAPL".into();
            contract.local_symbol = format!("AAPL  261218C{:08}", (strike * 1000.0) as u64);
            ContractDetails {
                contract,
                ..ContractDetails::default()
            }
        })
        .collect();
    fake.option_details
        .lock()
        .unwrap()
        .push(("AAPL 20261218 C".into(), details));
    fake
}

/// A live index chain streams every root's contracts.
#[tokio::test]
async fn a_live_index_chain_streams_every_root() {
    use std::sync::Arc;
    let fake = Arc::new(spx_calls());
    let (tx, _rx) = crate::hub::tick_channel(16);
    let ask = TickAsk {
        asked: "index:$SPX".parse().unwrap(),
        ..live_chain(1.0, 10_000.0)
    };
    let tws = fake.clone();
    let held = crate::hub::Hub::new(Vec::new(), tokio::runtime::Handle::current());
    let task = tokio::spawn(async move {
        chain_live(tws.as_ref(), &ask, &held.cx(taji_ibkr::provider()), &tx).await
    });
    crate::hub::tests::settle("both roots opened", || {
        fake.streams.lock().unwrap().len() == 2
    })
    .await;
    assert_eq!(
        *fake.streams.lock().unwrap(),
        [
            "market_data SPX   261218C05800000",
            "market_data SPXW  261218C05800000"
        ]
    );
    task.abort();
}

fn live_chain(strike_min: f64, strike_max: f64) -> TickAsk {
    TickAsk {
        class: InstrumentClass::Option,
        product: DataProduct::Chains,
        asked: "equity:AAPL".parse().unwrap(),
        from: None,
        expiry: Some(jiff::civil::date(2026, 12, 18)),
        right: Some(OptionRight::Call),
        strike_min: px::from_f64(strike_min),
        strike_max: px::from_f64(strike_max),
        words: Default::default(),
        session: EquitySession::H24,
    }
}

/// NQZ26 on CME listing its `NQ` class, multiplier 20, on 2026-12-18.
fn nq_options() -> taji_ibkr::fake::FakeTws {
    let fake = taji_ibkr::fake::FakeTws::default();
    let mut nq = ContractDetails {
        contract: taji_ibkr::contract::contract_of(
            &"future:NQZ26".parse().unwrap(),
            taji_brokerage::EquitySession::Regular,
        )
        .unwrap(),
        ..ContractDetails::default()
    };
    nq.contract.exchange = "CME".into();
    nq.contract.last_trade_date_or_contract_month = Some("20261218".parse().unwrap());
    fake.details(vec![nq]);
    *fake.chains.lock().unwrap() = vec![taji_ibkr::fake::ChainRow {
        trading_class: "NQ".into(),
        multiplier: "20".into(),
        exchange: "CME".into(),
        expirations: vec!["20261218".into()],
        strikes: vec![28_500.0, 28_750.0, 29_000.0, 29_250.0],
    }];
    fake
}

/// A live chain: what IB lists, the ask, the contracts its two quote streams
/// open on, the ticks then pushed, each at one of them, and the rows they make:
/// contract, underlying, root and bid.
struct LiveChain {
    fake: taji_ibkr::fake::FakeTws,
    ask: TickAsk,
    streams: [&'static str; 2],
    ticks: Vec<(usize, TickType, f64)>,
    rows: Vec<(&'static str, &'static str, &'static str, Option<Decimal>)>,
}

/// One quote stream per contract inside the filter; each change is one row in
/// the chain quote's keys, an equity option's under its OCC, a future option's
/// under the contract's spelling, its trading class as the root and the class's
/// multiplier; a refusal on any contract ends the chain in IB's words.
#[tokio::test]
async fn a_live_chain_streams_one_row_per_change_under_its_contract() {
    for case in [
        LiveChain {
            fake: aapl_calls(&[195.0, 200.0, 205.0, 210.0]),
            ask: live_chain(200.0, 205.0),
            streams: ["AAPL  261218C00200000", "AAPL  261218C00205000"],
            ticks: vec![
                (1, TickType::DelayedBid, 1.5),
                (0, TickType::DelayedAsk, 3.5),
            ],
            rows: vec![
                ("AAPL261218C00200000", "AAPL", "AAPL", None),
                (
                    "AAPL261218C00205000",
                    "AAPL",
                    "AAPL",
                    Some(Decimal::new(15, 1)),
                ),
            ],
        },
        LiveChain {
            fake: nq_options(),
            ask: TickAsk {
                class: InstrumentClass::FutureOption,
                asked: "future:NQZ26".parse().unwrap(),
                ..live_chain(28_750.0, 29_000.0)
            },
            streams: ["NQZ26 C28750", "NQZ26 C29000"],
            ticks: vec![(1, TickType::DelayedBid, 410.5)],
            rows: vec![("NQZ26 C29000", "NQZ26", "NQ", px::from_f64(410.5))],
        },
    ] {
        let (class, asked) = (case.ask.class, case.ask.asked.to_string());
        eprintln!("case: {asked}");
        let fake = Arc::new(case.fake);
        let (tx, mut rx) = crate::hub::tick_channel(16);
        let (tws, ask) = (fake.clone(), case.ask);
        let held = crate::hub::Hub::new(Vec::new(), tokio::runtime::Handle::current());
        let task = tokio::spawn(async move {
            chain_live(tws.as_ref(), &ask, &held.cx(taji_ibkr::provider()), &tx).await
        });
        crate::hub::tests::settle("both streams opened", || {
            fake.streams.lock().unwrap().len() == 2
        })
        .await;
        assert_eq!(
            *fake.streams.lock().unwrap(),
            case.streams.map(|on| format!("market_data {on}")),
            "{asked}"
        );
        let pushed = case.ticks.len();
        for (on, tick, value) in case.ticks {
            assert!(
                fake.push_option_tick(
                    case.streams[on],
                    Ok(SubscriptionItem::Data(price(tick, value)))
                ),
                "{asked}"
            );
        }
        crate::hub::tests::settle("a row per change", || rx.len() == pushed).await;
        assert!(
            fake.push_option_tick(
                case.streams[0],
                Err(IbkrError::Notice {
                    code: 354,
                    message: "not subscribed".into(),
                })
            ),
            "{asked}"
        );
        assert_eq!(
            task.await.unwrap(),
            TickEvent::PlanRefused("354: not subscribed".into()),
            "{asked}"
        );
        let mut rows: Vec<ChainRow> = frames(&mut rx)
            .iter()
            .flat_map(|frame| {
                assert_eq!(
                    frame.schema().fields(),
                    taji_brokerage::read::chains_schema().fields(),
                    "{asked}"
                );
                taji_brokerage::read::chain_rows(frame).expect("chain rows")
            })
            .collect();
        rows.sort_by(|a, b| a.contract.cmp(&b.contract));
        let seen: Vec<_> = rows
            .iter()
            .map(|r| {
                (
                    r.contract.as_str(),
                    r.underlying.as_str(),
                    r.root.as_str(),
                    r.bid,
                )
            })
            .collect();
        assert_eq!(seen, case.rows, "{asked}");
        for row in &rows {
            assert_eq!(row.expiry, jiff::civil::date(2026, 12, 18), "{asked}");
            if class == InstrumentClass::FutureOption {
                assert_eq!(row.facts.multiplier, Some(Decimal::from(20)), "{asked}");
            }
        }
    }
}

/// More contracts than the line budget, none inside the filter, or an
/// expiry IB does not list is the ask's refusal, before any stream opens.
#[tokio::test]
async fn a_live_chain_the_ask_cannot_have_is_refused_opening_nothing() {
    let strikes: Vec<f64> = (0..=CHAIN_LINES).map(|i| 150.0 + i as f64).collect();
    let fake = aapl_calls(&strikes);
    let (tx, _rx) = crate::hub::tick_channel(16);
    let held = crate::hub::Hub::new(Vec::new(), tokio::runtime::Handle::current());
    let cx = held.cx(taji_ibkr::provider());
    let refused = |status, why: &str| TickEvent::Refused {
        status,
        why: why.into(),
    };
    assert_eq!(
        chain_live(&fake, &live_chain(1.0, 1000.0), &cx, &tx).await,
        refused(
            400,
            "ibkr: live chain of 41 contracts over the 40-line budget; narrow right, \
             strike_min/strike_max"
        )
    );
    assert_eq!(
        chain_live(&fake, &live_chain(900.0, 1000.0), &cx, &tx).await,
        refused(
            400,
            "ibkr: no contract of AAPL 2026-12-18 inside the filter"
        )
    );
    let unlisted = TickAsk {
        expiry: Some(jiff::civil::date(2026, 12, 11)),
        ..live_chain(1.0, 1000.0)
    };
    let TickEvent::Refused { status, why } = chain_live(&fake, &unlisted, &cx, &tx).await else {
        panic!("refused")
    };
    assert_eq!(status, 404);
    assert!(why.contains("2026-12-11 is not listed"), "{why}");
    assert!(fake.streams.lock().unwrap().is_empty());
}

/// A second tick-by-tick ask on one symbol inside 15 s is refused at
/// once, naming the release, and opens nothing.
#[tokio::test(start_paused = true)]
async fn a_second_tick_by_tick_ask_inside_fifteen_seconds_is_refused_not_delayed() {
    use std::sync::Arc;
    use taji_ibkr::fake::FakeTws;
    let fake = Arc::new(FakeTws::default());
    fake.details(vec![ContractDetails {
        contract: Contract::stock("TBTX").build(),
        ..ContractDetails::default()
    }]);
    let ask = TickAsk {
        class: InstrumentClass::Equity,
        product: DataProduct::Trades,
        asked: "equity:TBTX".parse().unwrap(),
        from: None,
        expiry: None,
        right: None,
        strike_min: None,
        strike_max: None,
        words: Default::default(),
        session: EquitySession::H24,
    };
    let (tx, _rx) = crate::hub::tick_channel(16);
    let first = {
        let (fake, ask, tx) = (fake.clone(), ask.clone(), tx.clone());
        tokio::spawn(async move { one_live(fake.as_ref(), &ask, &tx).await })
    };
    crate::hub::tests::settle("the stream opened", || {
        !fake.streams.lock().unwrap().is_empty()
    })
    .await;
    let second = tokio::time::timeout(
        std::time::Duration::from_secs(1),
        one_live(fake.as_ref(), &ask, &tx),
    )
    .await;
    let release = second.as_ref().ok().and_then(|ended| {
        let TickEvent::Lapsed(why) = ended else {
            return None;
        };
        why.strip_prefix("rate limited, retry after ")?
            .strip_suffix(" s")?
            .parse::<u64>()
            .ok()
    });
    assert_eq!(release, Some(15), "{second:?}");
    assert_eq!(fake.streams.lock().unwrap().len(), 1);
    first.abort();
}

/// Imbalance streams generic tick 225 through the dial, one row per change
/// of its four values; a delayed advisory is read past, a refusal ends it.
#[tokio::test]
async fn imbalance_streams_tick_225_one_row_per_change() {
    use std::sync::Arc;
    use taji_ibkr::fake::FakeTws;
    use taji_ibkr::ibapi::market_data::realtime::{TickGeneric, TickSize};
    let held = planned(&[(InstrumentClass::Equity, Some(Access::Realtime))]);
    let fake = Arc::new(FakeTws::default());
    fake.details(vec![ContractDetails {
        contract: Contract::stock("AAPL").build(),
        ..ContractDetails::default()
    }]);
    let tws: Arc<dyn Tws> = fake.clone();
    let dial: Dial = Arc::new(move |_| {
        let tws = tws.clone();
        Box::pin(async move { Ok(tws) })
    });
    let (tx, mut rx) = crate::hub::tick_channel(16);
    let ask = TickAsk {
        class: InstrumentClass::Equity,
        product: DataProduct::Imbalance,
        asked: "equity:AAPL".parse().unwrap(),
        from: None,
        expiry: None,
        right: None,
        strike_min: None,
        strike_max: None,
        words: Default::default(),
        session: EquitySession::H24,
    };
    let task =
        tokio::spawn(async move { live(&dial, &ask, &held.cx(taji_ibkr::provider()), &tx).await });
    crate::hub::tests::settle("the stream opened", || {
        !fake.streams.lock().unwrap().is_empty()
    })
    .await;
    assert_eq!(*fake.streams.lock().unwrap(), ["market_data AAPL 225"]);
    let data = |tick: TickTypes| Ok(SubscriptionItem::Data(tick));
    let advisory = taji_ibkr::ibapi::notices::Notice {
        request_id: None,
        code: 10167,
        message: "Displaying delayed market data.".into(),
        error_time: None,
        advanced_order_reject_json: None,
    };
    assert!(fake.push_tick(Ok(SubscriptionItem::Notice(advisory))));
    for tick in [
        price(TickType::AuctionPrice, 255.1),
        price(TickType::Bid, 255.0),
        TickTypes::Size(TickSize {
            tick_type: TickType::AuctionVolume,
            size: 40_000.0,
        }),
        TickTypes::Size(TickSize {
            tick_type: TickType::AuctionVolume,
            size: 40_000.0,
        }),
        TickTypes::Generic(TickGeneric {
            tick_type: TickType::RegulatoryImbalance,
            value: -1200.0,
        }),
    ] {
        assert!(fake.push_tick(data(tick)));
    }
    assert!(fake.push_tick(Err(IbkrError::Notice {
        code: 354,
        message: "not subscribed".into(),
    })));
    assert_eq!(
        task.await.unwrap(),
        TickEvent::PlanRefused("354: not subscribed".into())
    );
    let rows = frames(&mut rx);
    assert_eq!(rows.len(), 3, "a bid and a repeat are no frames: {rows:?}");
    let last = &rows[2];
    assert_eq!(last.schema(), reference::imbalance::schema());
    assert_eq!(
        (
            dec_at(last, "indicative_price", 0),
            dec_at(last, "paired_qty", 0),
            dec_at(last, "imbalance_qty", 0),
            text_at(last, "symbol", 0).as_deref()
        ),
        (
            Some(Decimal::new(2551, 1)),
            Some(Decimal::from(40_000)),
            None,
            Some("AAPL")
        )
    );
}
