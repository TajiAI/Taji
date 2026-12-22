//! The order shapes, placed through the adapters against the SIM host and
//! cancelled. Each line printed is one `tradestation.md ## Orders` row.
//!
//! Ignored: `cargo test -p taji-tradestation --test sim_orders -- --ignored
//! --nocapture --test-threads=1` with `TRADESTATION_API_KEY`,
//! `TRADESTATION_API_SECRET`, `TRADESTATION_REFRESH_TOKEN` and
//! `TRADESTATION_OPTIONS_ACCOUNT` (the margin account) set; without them a
//! test prints SKIP. Every order is
//! priced far from F / MNQ and cancelled; the RTH cell trades two shares and
//! closes them. Nothing here touches an order it did not place.

mod common;

use std::sync::Arc;
use std::time::Duration;

use reqwest::header::AUTHORIZATION;
use rust_decimal::Decimal;
use taji_brokerage::EquitySession;
use taji_brokerage::intent::{
    Constraints, Exec, Instrument, Join, OcaMode, OptionRight, PositionIntentEffect, Predicate,
    PriceRule, Stop, Trail, Tranche,
};
use taji_brokerage::order::Leg;
use taji_brokerage::{
    BrokerageError, ExecutionOps, OrderIntent, OrderKind, OrderSnapshot, OrderSource,
    ReplaceRequest, Side, Tif,
};
use taji_tradestation::auth::TokenStore;
use taji_tradestation::equity_broker::TsEquityBroker;
use taji_tradestation::futures_broker::TsFuturesBroker;
use taji_tradestation::ratelimit::RateLimits;
use taji_tradestation::{Env, SIM_API_BASE};

const LABEL: &str = "sim-orders";

fn tokens() -> TokenStore {
    TokenStore::new(
        common::from_env(None).expect("the three TRADESTATION_* credentials"),
        reqwest::Client::new(),
    )
}

/// SIM only: every broker here is built on `Env::Sim`, whose writes the client
/// confines to `SIM_API_BASE/v3/orderexecution/`.
fn sim() -> Env {
    assert_eq!(SIM_API_BASE, "https://sim-api.tradestation.com");
    Env::Sim
}

fn equity_broker(account: &str) -> TsEquityBroker {
    TsEquityBroker::new(
        "taji-sim-orders",
        sim(),
        tokens(),
        Arc::new(RateLimits::new()),
        account,
        LABEL,
    )
    .expect("the client builds")
}

fn margin_account() -> String {
    taji_live::env::secret("TRADESTATION_OPTIONS_ACCOUNT").expect("TRADESTATION_OPTIONS_ACCOUNT")
}

/// The futures account this login lists, off the SIM host's own listing.
async fn futures_account() -> String {
    let mut tokens = tokens();
    tokens.token().await.expect("a token");
    let body: serde_json::Value = (tokens.login())
        .send(
            reqwest::Client::new()
                .get(format!("{SIM_API_BASE}/v3/brokerage/accounts"))
                .header(AUTHORIZATION, tokens.bearer()),
        )
        .await
        .expect("the listing")
        .json()
        .await
        .expect("json");
    body["Accounts"]
        .as_array()
        .expect("Accounts")
        .iter()
        .find(|a| a["AccountType"] == "Futures")
        .and_then(|a| a["AccountID"].as_str())
        .expect("a futures account")
        .to_string()
}

fn intent(kind: OrderKind) -> OrderIntent {
    OrderIntent {
        hedge_ref: None,
        intent_id: taji_plugin::ids::mint("intent"),
        account: LABEL.to_string(),
        source: OrderSource::Human,
        ref_price: Decimal::from(13),
        ref_price_asof: taji_plugin::clock::now(),
        kind,
    }
}

fn px(s: &str) -> Decimal {
    s.parse().unwrap()
}

fn f(side: Side, exec: Exec, tif: Tif) -> OrderKind {
    OrderKind::Order {
        instrument: Instrument::Equity { symbol: "F".into() },
        side,
        qty: Decimal::ONE,
        entry: Some(exec),
        exits: vec![],
        tif,
        session: EquitySession::Regular,
        notional: None,
        effect: None,
        constraints: None,
        chase: None,
    }
}

fn with(mut kind: OrderKind, edit: impl FnOnce(&mut OrderKind)) -> OrderKind {
    edit(&mut kind);
    kind
}

/// The latest `activate_at` the venue can hold: it reads the time of day alone,
/// so an order rests until then on the UTC day it is placed.
fn last_second_of_today() -> jiff::Timestamp {
    let now = taji_plugin::clock::now().in_tz("UTC").expect("UTC");
    let last = now.date().at(23, 59, 59, 0);
    last.in_tz("UTC").expect("UTC").timestamp()
}

fn pair() -> Tranche {
    Tranche {
        qty: Decimal::ONE,
        take: Some(px("20")),
        stop: Stop {
            price: px("4"),
            limit: None,
            adjust: None,
        },
        oca: OcaMode::default(),
    }
}

fn gtd() -> Tif {
    Tif::Gtd(taji_brokerage::GoodTill::Date(
        taji_plugin::clock::now()
            .to_zoned_datetime(jiff::tz::TimeZone::system())
            .date()
            .saturating_add(jiff::Span::new().days(30)),
    ))
}

/// Cancel once the venue has queued the order: a cancel sent 1.5 s after a
/// `DON` placement answered 500 once (`100000046`), then 200 on the retry.
async fn cancel(b: &TsEquityBroker, id: &str) {
    tokio::time::sleep(Duration::from_secs(3)).await;
    if let Err(e) = b.cancel_order("t", id).await {
        println!("  cancel {id} retried after: {e}");
        tokio::time::sleep(Duration::from_secs(3)).await;
        b.cancel_order("t", id).await.expect("the cancel");
    }
}

/// `order_id`'s row off the SIM host, as `/orders/{id}` returns it.
async fn order_row(account: &str, order_id: &str) -> serde_json::Value {
    let mut tokens = tokens();
    tokens.token().await.expect("a token");
    let body: serde_json::Value = (tokens.login())
        .send(
            reqwest::Client::new()
                .get(format!(
                    "{SIM_API_BASE}/v3/brokerage/accounts/{account}/orders/{order_id}"
                ))
                .header(AUTHORIZATION, tokens.bearer()),
        )
        .await
        .expect("the row")
        .json()
        .await
        .expect("json");
    body["Orders"][0].clone()
}

fn report(name: &str, snap: &OrderSnapshot) {
    println!(
        "CELL {name}: {} {} cancelable={}",
        snap.order_id, snap.state, snap.cancelable
    );
}

async fn place_and_cancel(b: &TsEquityBroker, name: &str, kind: OrderKind) -> Option<String> {
    match b.place_order("t", &intent(kind)).await {
        Ok(snap) => {
            report(name, &snap);
            assert!(snap.cancelable, "{name} rests");
            cancel(b, &snap.order_id).await;
            Some(snap.order_id)
        }
        Err(e) => {
            println!("REFUSED {name}: {e}");
            None
        }
    }
}

/// Every shape SIM takes outside regular hours: GTC, GTD and the `+` durations
/// rest while the session is closed.
#[tokio::test]
#[ignore = "places and cancels orders on the TradeStation SIM host"]
async fn resting_shapes_land_on_sim() {
    if common::unkeyed(
        "sim",
        "resting_shapes_land_on_sim",
        &["TRADESTATION_OPTIONS_ACCOUNT"],
    ) {
        return;
    }
    let b = equity_broker(&margin_account());
    let limit = || Exec::Limit(px("5"));
    let extended = |tif| {
        with(f(Side::Buy, limit(), tif), |k| {
            if let OrderKind::Order { session, .. } = k {
                *session = EquitySession::Extended;
            }
        })
    };
    let constrained = |c: Constraints| {
        with(f(Side::Buy, limit(), Tif::Gtc), |k| {
            if let OrderKind::Order { constraints, .. } = k {
                *constraints = Some(c);
            }
        })
    };
    let cells = vec![
        ("limit gtc", f(Side::Buy, limit(), Tif::Gtc)),
        ("limit gtd", f(Side::Buy, limit(), gtd())),
        ("limit gtc extended (GCP)", extended(Tif::Gtc)),
        ("limit gtd extended (GDP)", extended(gtd())),
        ("stop gtc", f(Side::Buy, Exec::Stop(px("30")), Tif::Gtc)),
        (
            "stop_limit gtc",
            f(
                Side::Buy,
                Exec::StopLimit {
                    stop: px("30"),
                    limit: px("30.5"),
                },
                Tif::Gtc,
            ),
        ),
        (
            "trailing_stop amount gtc",
            f(
                Side::Buy,
                Exec::TrailingStop(Trail::Amount(px("10"))),
                Tif::Gtc,
            ),
        ),
        (
            "trailing_stop percent gtc",
            f(
                Side::Buy,
                Exec::TrailingStop(Trail::Percent(px("50"))),
                Tif::Gtc,
            ),
        ),
        (
            "constraints price rule gtc",
            constrained(Constraints {
                activate: vec![taji_brokerage::intent::Rule::Price(PriceRule {
                    symbol: "SPY".into(),
                    predicate: Predicate::Gt,
                    price: px("2000"),
                    join: Join::And,
                    trigger: None,
                    judge: None,
                })],
                ..Constraints::default()
            }),
        ),
        (
            "constraints activate_at gtc",
            constrained(Constraints {
                activate_at: Some(last_second_of_today()),
                ..Constraints::default()
            }),
        ),
        (
            "effect open on sell (SELLSHORT) gtc",
            with(f(Side::Sell, Exec::Limit(px("40")), Tif::Gtc), |k| {
                if let OrderKind::Order { effect, .. } = k {
                    *effect = Some(PositionIntentEffect::Open);
                }
            }),
        ),
        (
            "bracket (OSO BRK) gtc",
            OrderKind::Order {
                instrument: Instrument::Equity { symbol: "F".into() },
                side: Side::Buy,
                qty: Decimal::ONE,
                entry: Some(limit()),
                exits: vec![Tranche {
                    qty: Decimal::ONE,
                    oca: Default::default(),
                    ..pair()
                }],
                tif: Tif::Gtc,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
        ),
        (
            "oto (OSO NORMAL) gtc",
            OrderKind::Order {
                instrument: Instrument::Equity { symbol: "F".into() },
                side: Side::Buy,
                qty: Decimal::ONE,
                entry: Some(limit()),
                exits: vec![Tranche {
                    qty: Decimal::ONE,
                    take: None,
                    stop: pair().stop,
                    oca: OcaMode::default(),
                }],
                tif: Tif::Gtc,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            },
        ),
        (
            "single-leg option limit gtc",
            option(Exec::Limit(px("0.01"))),
        ),
        (
            "single-leg option stop_limit gtc",
            option(Exec::StopLimit {
                stop: px("5"),
                limit: px("5.1"),
            }),
        ),
    ];
    let mut refused = Vec::new();
    for (name, kind) in cells {
        if place_and_cancel(&b, name, kind).await.is_none() {
            refused.push(name);
        }
    }
    assert!(refused.is_empty(), "refused: {refused:?}");
}

/// A far call on F, bought to open.
fn option(exec: Exec) -> OrderKind {
    OrderKind::Order {
        instrument: Instrument::Option {
            root: "F".into(),
            expiry: jiff::civil::date(2026, 12, 18),
            strike: px("20"),
            right: OptionRight::Call,
        },
        side: Side::Buy,
        qty: Decimal::ONE,
        entry: Some(exec),
        exits: vec![],
        tif: Tif::Gtc,
        session: EquitySession::Regular,
        notional: None,
        effect: Some(PositionIntentEffect::Open),
        constraints: None,
        chase: None,
    }
}

/// `PUT` of a stop price on a standalone stop and on a bracket's stop child,
/// and `orderconfirm` as the preview.
#[tokio::test]
#[ignore = "places and cancels orders on the TradeStation SIM host"]
async fn replace_and_preview_on_sim() {
    if common::unkeyed(
        "sim",
        "replace_and_preview_on_sim",
        &["TRADESTATION_OPTIONS_ACCOUNT"],
    ) {
        return;
    }
    let b = equity_broker(&margin_account());
    let stop = b
        .place_order(
            "t",
            &intent(f(
                Side::Buy,
                Exec::StopLimit {
                    stop: px("30"),
                    limit: px("30.5"),
                },
                Tif::Gtc,
            )),
        )
        .await
        .expect("the stop rests");
    tokio::time::sleep(Duration::from_secs(3)).await;
    let ack = b
        .replace_order(
            "t",
            &stop.order_id,
            &ReplaceRequest::new(None, None, Some(px("31"))).unwrap(),
        )
        .await;
    let after = b.order_status("t", &stop.order_id).await;
    cancel(&b, &stop.order_id).await;
    let (ack, after) = (ack.expect("the replace"), after.expect("the read"));
    assert_eq!(after.asked.as_ref().and_then(|a| a.stop), Some(px("31")));
    println!(
        "CELL replace stop_price: {} -> {} {}",
        stop.order_id, ack.new_order_id, ack.state
    );

    let bracket = b
        .place_order(
            "t",
            &intent(OrderKind::Order {
                instrument: Instrument::Equity { symbol: "F".into() },
                side: Side::Buy,
                qty: Decimal::ONE,
                entry: Some(Exec::Limit(px("5"))),
                exits: vec![Tranche {
                    qty: Decimal::ONE,
                    oca: Default::default(),
                    ..pair()
                }],
                tif: Tif::Gtc,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            }),
        )
        .await
        .expect("the bracket rests");
    tokio::time::sleep(Duration::from_secs(3)).await;
    let leg = b
        .replace_order(
            "t",
            &bracket.order_id,
            &ReplaceRequest::new(Some(Leg::Stop), None, Some(px("3.5"))).unwrap(),
        )
        .await;
    cancel(&b, &bracket.order_id).await;
    let leg = leg.expect("the stop child moves");
    println!(
        "CELL replace bracket stop leg: parent {} child {} {}",
        bracket.order_id, leg.replaced_order_id, leg.state
    );

    let preview = b
        .preview_order("t", &intent(f(Side::Buy, Exec::Limit(px("5")), Tif::Gtc)))
        .await
        .expect("the preview");
    assert!(preview.estimated_cost.is_some() && preview.commission.is_some());
    println!(
        "CELL preview (orderconfirm): cost {:?} commission {:?} summary {}",
        preview.estimated_cost,
        preview.commission,
        preview.raw["Confirmations"][0]["SummaryMessage"]
    );
}

/// Far MNQ orders on the futures account: limits DAY and GTC, each activation
/// rule, a sell that opens a short, a buy stop and stop-limit. The CME session
/// is open at night.
#[tokio::test]
#[ignore = "places and cancels orders on the TradeStation SIM host"]
async fn a_future_rests_on_sim() {
    if common::unkeyed("sim", "a_future_rests_on_sim", &[]) {
        return;
    }
    let account = futures_account().await;
    let futures = TsFuturesBroker::new(
        "taji-sim-orders",
        sim(),
        tokens(),
        Arc::new(RateLimits::new()),
        account.clone(),
        LABEL,
        equity_broker(&account),
    )
    .expect("the client builds");
    let b = equity_broker(&account);
    let mnq = |side, price: &str, tif, constraints| OrderKind::Order {
        instrument: Instrument::Future {
            root: "MNQ".into(),
            year: 2026,
            month: 12,
        },
        side,
        qty: Decimal::ONE,
        entry: Some(Exec::Limit(px(price))),
        exits: vec![],
        tif,
        session: EquitySession::Regular,
        notional: None,
        effect: None,
        constraints,
        chase: None,
    };
    let stop = |exec| OrderKind::Order {
        instrument: Instrument::Future {
            root: "MNQ".into(),
            year: 2026,
            month: 12,
        },
        side: Side::Buy,
        qty: Decimal::ONE,
        entry: Some(exec),
        exits: vec![],
        tif: Tif::Gtc,
        session: EquitySession::Regular,
        notional: None,
        effect: None,
        constraints: None,
        chase: None,
    };
    let cells = [
        ("future limit day", mnq(Side::Buy, "20000", Tif::Day, None)),
        ("future limit gtc", mnq(Side::Buy, "20000", Tif::Gtc, None)),
        (
            "future constraints price rule gtc",
            mnq(
                Side::Buy,
                "20000",
                Tif::Gtc,
                Some(Constraints {
                    activate: vec![taji_brokerage::intent::Rule::Price(PriceRule {
                        symbol: "MNQZ26".into(),
                        predicate: Predicate::Gt,
                        price: px("60000"),
                        join: Join::And,
                        trigger: None,
                        judge: None,
                    })],
                    ..Constraints::default()
                }),
            ),
        ),
        (
            "future constraints activate_at gtc",
            mnq(
                Side::Buy,
                "20000",
                Tif::Gtc,
                Some(Constraints {
                    activate_at: Some(last_second_of_today()),
                    ..Constraints::default()
                }),
            ),
        ),
        (
            "future short sell gtc",
            mnq(Side::Sell, "45000", Tif::Gtc, None),
        ),
        ("future stop gtc", stop(Exec::Stop(px("45000")))),
        (
            "future stop_limit gtc",
            stop(Exec::StopLimit {
                stop: px("45000"),
                limit: px("45010"),
            }),
        ),
    ];
    let mut refused = Vec::new();
    for (name, kind) in cells {
        match futures.place_order("t", &intent(kind)).await {
            Ok(snap) => {
                report(name, &snap);
                cancel(&b, &snap.order_id).await;
            }
            Err(e) => {
                println!("REFUSED {name}: {e}");
                refused.push(name);
            }
        }
    }
    assert!(refused.is_empty(), "refused: {refused:?}");
}

/// The shapes that need the regular session: market, the auctions, DAY, IOC,
/// FOK, all-or-none (a round lot, DAY only), the cover, and the BRK exit pair
/// on two held shares. Run 09:30–15:50 ET; the auctions rest until they are
/// cancelled.
#[tokio::test]
#[ignore = "trades two shares of F on the TradeStation SIM host, regular hours only"]
async fn regular_hours_shapes_land_on_sim() {
    if common::unkeyed(
        "sim",
        "regular_hours_shapes_land_on_sim",
        &["TRADESTATION_OPTIONS_ACCOUNT"],
    ) {
        return;
    }
    let b = equity_broker(&margin_account());
    let limit = || Exec::Limit(px("5"));
    for (name, kind) in [
        ("limit day", f(Side::Buy, limit(), Tif::Day)),
        ("limit ioc", f(Side::Buy, limit(), Tif::Ioc)),
        ("stop day", f(Side::Buy, Exec::Stop(px("30")), Tif::Day)),
        ("moc", f(Side::Buy, Exec::Moc, Tif::Day)),
        ("moo", f(Side::Buy, Exec::Moo, Tif::Day)),
        ("loo", f(Side::Buy, Exec::Loo(px("5")), Tif::Day)),
        ("loc", f(Side::Buy, Exec::Loc(px("5")), Tif::Day)),
        (
            "aon day (100 shares)",
            with(f(Side::Buy, limit(), Tif::Day), |k| {
                if let OrderKind::Order {
                    qty, constraints, ..
                } = k
                {
                    *qty = Decimal::from(100);
                    *constraints = Some(Constraints {
                        all_or_none: true,
                        ..Constraints::default()
                    });
                }
            }),
        ),
        (
            "fok (100 shares)",
            with(f(Side::Buy, limit(), Tif::Fok), |k| {
                if let OrderKind::Order { qty, .. } = k {
                    *qty = Decimal::from(100);
                }
            }),
        ),
    ] {
        match b.place_order("t", &intent(kind)).await {
            Ok(snap) => {
                report(name, &snap);
                if snap.cancelable {
                    cancel(&b, &snap.order_id).await;
                }
            }
            Err(e) => println!("REFUSED {name}: {e}"),
        }
    }

    // Two shares in, the BRK exit pair on them, then out at market.
    let two = |side| {
        with(f(side, Exec::Market, Tif::Day), |k| {
            if let OrderKind::Order { qty, .. } = k {
                *qty = Decimal::TWO;
            }
        })
    };
    let bought = b
        .place_order("t", &intent(two(Side::Buy)))
        .await
        .expect("the market buy");
    report("market day buy", &bought);
    tokio::time::sleep(Duration::from_secs(5)).await;
    let oco = b
        .place_order(
            "t",
            &intent(OrderKind::Order {
                instrument: Instrument::Equity { symbol: "F".into() },
                side: Side::Sell,
                qty: Decimal::TWO,
                entry: None,
                exits: vec![Tranche {
                    qty: Decimal::TWO,
                    oca: Default::default(),
                    ..pair()
                }],
                tif: Tif::Gtc,
                session: EquitySession::Regular,
                notional: None,
                effect: None,
                constraints: None,
                chase: None,
            }),
        )
        .await;
    match &oco {
        Ok(snap) => {
            let account = margin_account();
            let first = order_row(&account, &snap.order_id).await["ConditionalOrders"].clone();
            let sibling = first[0]["OrderID"].as_str().unwrap_or("?").to_string();
            println!(
                "CELL pair (ordergroups BRK) on the held shares: {}/{sibling} {} cancelable={}",
                snap.order_id, snap.state, snap.cancelable
            );
            println!("  {} ConditionalOrders {first}", snap.order_id);
            let second = order_row(&account, &sibling).await["ConditionalOrders"].clone();
            println!("  {sibling} ConditionalOrders {second}");
            // One member through the broker's cancel; the sibling must go too.
            cancel(&b, &snap.order_id).await;
            tokio::time::sleep(Duration::from_secs(2)).await;
            println!(
                "CELL pair cancel {}: {}, sibling {sibling}: {}",
                snap.order_id,
                order_row(&account, &snap.order_id).await["Status"],
                order_row(&account, &sibling).await["Status"]
            );
        }
        Err(e) => println!("REFUSED pair: {e}"),
    }
    let sold = b
        .place_order("t", &intent(two(Side::Sell)))
        .await
        .expect("the market sell");
    report("market day sell", &sold);

    // One share short, covered at market.
    let effect = |side, effect| {
        with(f(side, Exec::Market, Tif::Day), |k| {
            if let OrderKind::Order { effect: e, .. } = k {
                *e = Some(effect);
            }
        })
    };
    let short = b
        .place_order("t", &intent(effect(Side::Sell, PositionIntentEffect::Open)))
        .await
        .expect("the short");
    report("sellshort market", &short);
    tokio::time::sleep(Duration::from_secs(5)).await;
    let cover = b
        .place_order("t", &intent(effect(Side::Buy, PositionIntentEffect::Close)))
        .await
        .expect("the cover");
    report("buytocover market", &cover);
    assert!(
        oco.is_ok(),
        "{:?}",
        oco.err().map(|e: BrokerageError| e.to_string())
    );
}
