use std::collections::BTreeSet;
use std::str::FromStr;

use rust_decimal::Decimal;
use serde_json::{Value, json};
use taji_plugin::vendor::brokerage::BrokerageError;
use taji_plugin::vendor::brokerage::capabilities::EquitySession;
use taji_plugin::vendor::brokerage::intent::{
    Constraints, Exec, GoodTill, Instrument, Leg, NetPrice, OcaMode, OptionRight, OrderIntent,
    OrderKind, OrderSource, PositionIntentEffect, Side, Stop, Tif, Trail, Tranche, Trigger,
};

use super::*;

fn d(s: &str) -> Decimal {
    Decimal::from_str(s).unwrap()
}

fn intent(kind: OrderKind) -> OrderIntent {
    OrderIntent {
        intent_id: taji_plugin::ids::mint("intent"),
        account: "schwab_live_999000002".into(),
        source: OrderSource::Human,
        ref_price: d("100"),
        ref_price_asof: taji_plugin::clock::now(),
        kind,
        hedge_ref: None,
    }
}

fn equity(side: Side, exec: Exec, tif: Tif) -> OrderKind {
    OrderKind::Order {
        instrument: Instrument::Equity {
            symbol: "XYZ".into(),
        },
        side,
        qty: d("15"),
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

fn contract(strike: &str, right: OptionRight, side: Side, effect: PositionIntentEffect) -> Leg {
    Leg {
        instrument: Instrument::Option {
            root: "XYZ".into(),
            expiry: jiff::civil::date(2024, 3, 15),
            strike: d(strike),
            right,
        },
        side,
        ratio: 1,
        effect: Some(effect),
    }
}

/// A single-contract order on `leg`'s contract, side and effect.
fn single_option(leg: Leg, qty: Decimal, exec: Exec) -> OrderKind {
    OrderKind::Order {
        instrument: leg.instrument,
        side: leg.side,
        qty,
        entry: Some(exec),
        exits: vec![],
        tif: Tif::Day,
        session: EquitySession::Regular,
        notional: None,
        effect: leg.effect,
        constraints: None,
        chase: None,
    }
}

fn body(kind: OrderKind) -> Value {
    order_body(&intent(kind)).unwrap()
}

fn pair() -> Tranche {
    Tranche {
        qty: Decimal::ONE,
        take: Some(d("15.27")),
        stop: Stop {
            price: d("11.27"),
            limit: None,
            adjust: None,
        },
        oca: OcaMode::default(),
    }
}

/// Every `(key, value)` a body holds, at any depth.
fn pairs(value: &Value, into: &mut BTreeSet<(String, String)>) {
    match value {
        Value::Object(fields) => {
            for (key, value) in fields {
                if let Value::String(word) = value {
                    into.insert((key.clone(), word.clone()));
                }
                pairs(value, into);
            }
        }
        Value::Array(items) => items.iter().for_each(|item| pairs(item, into)),
        _ => {}
    }
}

/// The body key a pinned enum is sent under.
fn key_of(member: &str) -> (&'static str, &str) {
    let (kind, word) = member.split_once(':').unwrap();
    let key = match kind {
        "ComplexOrderStrategyType" => "complexOrderStrategyType",
        "Duration" => "duration",
        "EquityInstruction" | "OptionInstruction" => "instruction",
        "OrderStrategyType" => "orderStrategyType",
        "OrderType" => "orderType",
        "Session" => "session",
        "SpecialInstruction" => "specialInstruction",
        "StopPriceLinkBasis" => "stopPriceLinkBasis",
        "StopPriceLinkType" => "stopPriceLinkType",
        "StopType" => "stopType",
        "PriceLinkBasis" => "priceLinkBasis",
        "PriceLinkType" => "priceLinkType",
        "Destination" => "destinationLinkName",
        "TaxLotMethod" => "taxLotMethod",
        other => panic!("{other}"),
    };
    (key, word)
}

fn constrained(exec: Exec, side: Side, c: Constraints) -> OrderKind {
    OrderKind::Order {
        instrument: Instrument::Equity {
            symbol: "XYZ".into(),
        },
        side,
        qty: d("1"),
        entry: Some(exec),
        exits: vec![],
        tif: Tif::Day,
        session: EquitySession::Regular,
        notional: None,
        effect: None,
        constraints: Some(c),
        chase: None,
    }
}

fn net(legs: Vec<Leg>, net: NetPrice) -> OrderKind {
    OrderKind::Spread {
        legs,
        qty: d("2"),
        net,
        tif: Tif::Day,
        session: EquitySession::Regular,
        constraints: None,
        chase: None,
        exits: vec![],
    }
}

fn ratio(mut leg: Leg, ratio: u32) -> Leg {
    leg.ratio = ratio;
    leg
}

fn later(mut leg: Leg) -> Leg {
    if let Instrument::Option { expiry, .. } = &mut leg.instrument {
        *expiry = jiff::civil::date(2024, 4, 19);
    }
    leg
}

/// One group of each name `complex` gives.
fn groups() -> Vec<(OrderKind, &'static str)> {
    use OptionRight::{Call, Put};
    use PositionIntentEffect::{Close, Open};
    let c = |k: &str, r, s| contract(k, r, s, Open);
    vec![
        (
            net(
                vec![c("45", Put, Side::Buy), c("43", Put, Side::Sell)],
                NetPrice::Debit(d("0.10")),
            ),
            "VERTICAL",
        ),
        (
            net(
                vec![c("45", Put, Side::Buy), ratio(c("43", Put, Side::Sell), 2)],
                NetPrice::Even,
            ),
            "BACK_RATIO",
        ),
        (
            net(
                vec![c("45", Put, Side::Sell), later(c("45", Put, Side::Buy))],
                NetPrice::Even,
            ),
            "CALENDAR",
        ),
        (
            net(
                vec![c("45", Put, Side::Sell), later(c("40", Put, Side::Buy))],
                NetPrice::Even,
            ),
            "DIAGONAL",
        ),
        (
            net(
                vec![c("45", Call, Side::Buy), c("45", Put, Side::Buy)],
                NetPrice::Even,
            ),
            "STRADDLE",
        ),
        (
            net(
                vec![c("45", Call, Side::Buy), c("50", Put, Side::Buy)],
                NetPrice::Even,
            ),
            "STRANGLE",
        ),
        (
            net(
                vec![c("50", Call, Side::Sell), c("40", Put, Side::Buy)],
                NetPrice::Even,
            ),
            "COLLAR_SYNTHETIC",
        ),
        (
            net(
                vec![
                    c("40", Call, Side::Buy),
                    ratio(c("45", Call, Side::Sell), 2),
                    c("50", Call, Side::Buy),
                ],
                NetPrice::Even,
            ),
            "BUTTERFLY",
        ),
        (
            net(
                vec![
                    c("40", Call, Side::Buy),
                    ratio(c("45", Call, Side::Sell), 3),
                    ratio(c("50", Call, Side::Buy), 2),
                ],
                NetPrice::Even,
            ),
            "UNBALANCED_BUTTERFLY",
        ),
        (
            net(
                vec![
                    c("40", Call, Side::Buy),
                    c("45", Call, Side::Sell),
                    c("50", Call, Side::Sell),
                    c("55", Call, Side::Buy),
                ],
                NetPrice::Even,
            ),
            "CONDOR",
        ),
        (
            net(
                vec![
                    c("40", Call, Side::Buy),
                    ratio(c("45", Call, Side::Sell), 2),
                    c("50", Call, Side::Sell),
                    ratio(c("55", Call, Side::Buy), 2),
                ],
                NetPrice::Even,
            ),
            "UNBALANCED_CONDOR",
        ),
        (
            net(
                vec![
                    c("40", Put, Side::Buy),
                    c("45", Put, Side::Sell),
                    c("50", Call, Side::Sell),
                    c("55", Call, Side::Buy),
                ],
                NetPrice::Credit(d("1")),
            ),
            "IRON_CONDOR",
        ),
        (
            net(
                vec![
                    c("40", Put, Side::Buy),
                    c("45", Put, Side::Sell),
                    ratio(c("50", Call, Side::Sell), 2),
                    ratio(c("55", Call, Side::Buy), 2),
                ],
                NetPrice::Credit(d("1")),
            ),
            "UNBALANCED_IRON_CONDOR",
        ),
        (
            net(
                vec![
                    c("45", Put, Side::Sell),
                    later(c("40", Put, Side::Buy)),
                    c("50", Call, Side::Sell),
                    later(c("55", Call, Side::Buy)),
                ],
                NetPrice::Credit(d("1")),
            ),
            "DOUBLE_DIAGONAL",
        ),
        (
            net(
                vec![
                    contract("45", Put, Side::Sell, Close),
                    contract("43", Put, Side::Buy, Close),
                    later(c("45", Put, Side::Buy)),
                    later(c("43", Put, Side::Sell)),
                ],
                NetPrice::Even,
            ),
            "VERTICAL_ROLL",
        ),
        (
            net(
                vec![
                    contract("45", Put, Side::Sell, Close),
                    contract("43", Put, Side::Buy, Close),
                    ratio(later(c("45", Put, Side::Buy)), 2),
                    ratio(later(c("43", Put, Side::Sell)), 2),
                ],
                NetPrice::Even,
            ),
            "UNBALANCED_VERTICAL_ROLL",
        ),
        (
            net(
                vec![
                    c("40", Call, Side::Buy),
                    c("40", Call, Side::Buy),
                    c("45", Put, Side::Buy),
                ],
                NetPrice::Even,
            ),
            "CUSTOM",
        ),
    ]
}

/// Every order this adapter builds to exercise its words.
fn every_order() -> Vec<OrderKind> {
    use OptionRight::Call;
    use PositionIntentEffect::{Close, Open};
    use taji_plugin::vendor::brokerage::intent::{LinkBasis, LinkUnit, PriceLink, TaxLot};
    let bases = [
        LinkBasis::Manual,
        LinkBasis::Base,
        LinkBasis::Trigger,
        LinkBasis::Last,
        LinkBasis::Bid,
        LinkBasis::Ask,
        LinkBasis::AskBid,
        LinkBasis::Mark,
        LinkBasis::Average,
    ];
    let mut kinds = vec![
        equity(Side::Buy, Exec::Market, Tif::Day),
        equity(Side::Sell, Exec::Limit(d("1")), Tif::Gtc),
        equity(Side::Buy, Exec::Stop(d("1")), Tif::Fok),
        equity(
            Side::Buy,
            Exec::StopLimit {
                stop: d("1"),
                limit: d("1"),
            },
            Tif::Ioc,
        ),
        equity(
            Side::Sell,
            Exec::TrailingStop(Trail::Amount(d("10"))),
            Tif::EndOfWeek,
        ),
        equity(
            Side::Buy,
            Exec::TrailingStop(Trail::Percent(d("5"))),
            Tif::EndOfMonth,
        ),
        equity(
            Side::Buy,
            Exec::TrailingStop(Trail::Ticks(d("3"))),
            Tif::NextEndOfMonth,
        ),
        equity(Side::Buy, Exec::Moc, Tif::Day),
        equity(Side::Buy, Exec::Loc(d("1")), Tif::Day),
        equity(
            Side::Sell,
            Exec::TrailingStopLimit {
                trail: Trail::Amount(d("1")),
                limit_offset: d("0.1"),
            },
            Tif::Day,
        ),
        OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: "XYZ".into(),
            },
            side: Side::Buy,
            qty: d("5"),
            entry: Some(Exec::Limit(d("14.97"))),
            exits: vec![Tranche {
                qty: d("5"),
                oca: OcaMode::CancelWithBlock,
                ..pair()
            }],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        },
        single_option(
            contract("50", Call, Side::Sell, Close),
            d("1"),
            Exec::Limit(d("1")),
        ),
        net(
            vec![
                contract("45", Call, Side::Buy, Open),
                contract("40", Call, Side::Sell, Open),
            ],
            NetPrice::Credit(d("1")),
        ),
    ];
    kinds.extend(groups().into_iter().map(|(kind, _)| kind));
    for (side, effect) in [(Side::Buy, Some(Close)), (Side::Sell, Some(Open))] {
        kinds.push(OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: "XYZ".into(),
            },
            side,
            qty: d("1"),
            entry: Some(Exec::Market),
            exits: vec![],
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect,
            constraints: None,
            chase: None,
        });
    }
    for session in [
        EquitySession::Pre,
        EquitySession::Post,
        EquitySession::Extended,
    ] {
        kinds.push(OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: "XYZ".into(),
            },
            side: Side::Buy,
            qty: d("1"),
            entry: Some(Exec::Limit(d("1"))),
            exits: vec![],
            tif: Tif::Day,
            session,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        });
    }
    for (trigger, side) in [
        (Trigger::Last, Side::Buy),
        (Trigger::BidAsk, Side::Sell),
        (Trigger::BidAsk, Side::Buy),
        (Trigger::Midpoint, Side::Buy),
    ] {
        kinds.push(constrained(
            Exec::Stop(d("1")),
            side,
            Constraints {
                trigger: Some(trigger),
                all_or_none: true,
                ..Constraints::default()
            },
        ));
    }
    for (all_or_none, do_not_reduce) in [(false, true), (true, true)] {
        kinds.push(constrained(
            Exec::Limit(d("1")),
            Side::Buy,
            Constraints {
                all_or_none,
                do_not_reduce,
                ..Constraints::default()
            },
        ));
    }
    for route in crate::orders::DESTINATIONS {
        kinds.push(constrained(
            Exec::Limit(d("1")),
            Side::Buy,
            Constraints {
                route: Some(route.into()),
                ..Constraints::default()
            },
        ));
    }
    for lot in [
        TaxLot::Fifo,
        TaxLot::Lifo,
        TaxLot::HighCost,
        TaxLot::LowCost,
        TaxLot::AverageCost,
        TaxLot::SpecificLot,
        TaxLot::LossHarvester,
    ] {
        kinds.push(constrained(
            Exec::Limit(d("1")),
            Side::Sell,
            Constraints {
                tax_lot: Some(lot),
                ..Constraints::default()
            },
        ));
    }
    for basis in bases {
        kinds.push(constrained(
            Exec::TrailingStop(Trail::Amount(d("1"))),
            Side::Sell,
            Constraints {
                stop_link: Some(basis),
                ..Constraints::default()
            },
        ));
        for unit in [LinkUnit::Value, LinkUnit::Percent, LinkUnit::Tick] {
            kinds.push(constrained(
                Exec::TrailingStopLimit {
                    trail: Trail::Amount(d("1")),
                    limit_offset: d("0.1"),
                },
                Side::Sell,
                Constraints {
                    limit_link: Some(PriceLink { basis, unit }),
                    ..Constraints::default()
                },
            ));
        }
    }
    kinds
}

/// Each named group is sent under its name. Each mapped member is sent by some
/// order this adapter builds, and no deferred one is; each field beyond the pin
/// likewise.
#[test]
fn every_group_is_sent_under_its_name_every_mapped_member_and_no_deferred_one() {
    for (kind, name) in groups() {
        assert_eq!(body(kind)["complexOrderStrategyType"], name, "{name}");
    }
    let mut sent = BTreeSet::new();
    let mut keys = BTreeSet::new();
    for kind in every_order().into_iter().chain(fielded()) {
        let body = body(kind);
        pairs(&body, &mut sent);
        keys_of(&body, &mut keys);
    }
    for (member, _) in MAPPED {
        let (key, word) = key_of(member);
        assert!(
            sent.contains(&(key.to_string(), word.to_string())),
            "{member} is never sent"
        );
    }
    for (member, _) in DEFERRED {
        let (key, word) = key_of(member);
        assert!(
            !sent.contains(&(key.to_string(), word.to_string())),
            "{member} is deferred but sent"
        );
    }
    for (field, _) in FIELDS {
        let seen = match field.split_once(':') {
            Some((_, word)) => sent.contains(&("quantityType".to_string(), word.to_string())),
            None => keys.contains(*field),
        };
        assert!(
            seen || *field == "QuantityType:SHARES",
            "{field} is never sent"
        );
    }
    for (field, _) in FIELDS_DEFERRED {
        assert!(!keys.contains(*field), "{field} is deferred but sent");
    }
}

fn keys_of(value: &Value, into: &mut BTreeSet<String>) {
    match value {
        Value::Object(fields) => {
            for (key, value) in fields {
                into.insert(key.clone());
                keys_of(value, into);
            }
        }
        Value::Array(items) => items.iter().for_each(|item| keys_of(item, into)),
        _ => {}
    }
}

/// Orders carrying the fields beyond the pin's enums.
fn fielded() -> Vec<OrderKind> {
    let at: jiff::Timestamp = "2027-06-18T20:00:00Z".parse().unwrap();
    let mut dollars = equity(Side::Buy, Exec::Market, Tif::Day);
    if let OrderKind::Order { qty, notional, .. } = &mut dollars {
        *qty = Decimal::ZERO;
        *notional = Some(d("500"));
    }
    vec![
        equity(Side::Buy, Exec::Limit(d("1")), Tif::Gtd(GoodTill::At(at))),
        constrained(
            Exec::TrailingStop(Trail::Amount(d("1"))),
            Side::Sell,
            Constraints {
                activation_price: Some(d("54.03")),
                activate_at: Some(at),
                ..Constraints::default()
            },
        ),
        constrained(
            Exec::Market,
            Side::Sell,
            Constraints {
                all_shares: true,
                ..Constraints::default()
            },
        ),
        dollars,
    ]
}

/// The words beyond the PORTAL's examples, each in its own field: a route,
/// the special instructions, the lots, the times, the activation price, the
/// links, a tick trail, the pre- and post-market, dollars and the whole
/// position.
#[test]
fn every_new_word_rides_its_own_field() {
    use taji_plugin::vendor::brokerage::intent::{LinkBasis, LinkUnit, PriceLink, TaxLot};
    let at: jiff::Timestamp = "2027-06-18T20:00:00Z".parse().unwrap();
    let routed = body(constrained(
        Exec::Limit(d("1")),
        Side::Buy,
        Constraints {
            route: Some("nyse".into()),
            all_or_none: true,
            do_not_reduce: true,
            tax_lot: Some(TaxLot::SpecificLot),
            activate_at: Some(at),
            activation_price: Some(d("54.03")),
            ..Constraints::default()
        },
    ));
    assert_eq!(routed["destinationLinkName"], "NYSE");
    assert_eq!(routed["specialInstruction"], "ALL_OR_NONE_DO_NOT_REDUCE");
    assert_eq!(routed["taxLotMethod"], "SPECIFIC_LOT");
    assert_eq!(routed["releaseTime"], "2027-06-18T20:00:00Z");
    assert_eq!(routed["activationPrice"], json!(54.03));
    let gtd = body(equity(
        Side::Buy,
        Exec::Limit(d("1")),
        Tif::Gtd(GoodTill::Date(jiff::civil::date(2027, 6, 18))),
    ));
    assert_eq!(
        (&gtd["duration"], &gtd["cancelTime"]),
        (&json!("GOOD_TILL_CANCEL"), &json!("2027-06-18T20:00:00Z"))
    );
    let tsl = body(constrained(
        Exec::TrailingStopLimit {
            trail: Trail::Ticks(d("4")),
            limit_offset: d("0.25"),
        },
        Side::Sell,
        Constraints {
            stop_link: Some(LinkBasis::Mark),
            limit_link: Some(PriceLink {
                basis: LinkBasis::Last,
                unit: LinkUnit::Percent,
            }),
            ..Constraints::default()
        },
    ));
    assert_eq!(
        (
            &tsl["orderType"],
            &tsl["stopPriceLinkBasis"],
            &tsl["stopPriceLinkType"],
            &tsl["stopPriceOffset"]
        ),
        (
            &json!("TRAILING_STOP_LIMIT"),
            &json!("MARK"),
            &json!("TICK"),
            &json!(4)
        )
    );
    assert_eq!(
        (
            &tsl["priceLinkBasis"],
            &tsl["priceLinkType"],
            &tsl["priceOffset"]
        ),
        (&json!("LAST"), &json!("PERCENT"), &json!(0.25))
    );
    let plain = body(equity(
        Side::Buy,
        Exec::TrailingStopLimit {
            trail: Trail::Amount(d("1")),
            limit_offset: d("0.1"),
        },
        Tif::Day,
    ));
    assert_eq!(
        (&plain["priceLinkBasis"], &plain["priceLinkType"]),
        (&json!("TRIGGER"), &json!("VALUE"))
    );
    for (session, word) in [
        (EquitySession::Pre, "AM"),
        (EquitySession::Post, "PM"),
        (EquitySession::Extended, "SEAMLESS"),
    ] {
        let mut kind = equity(Side::Buy, Exec::Limit(d("1")), Tif::Day);
        if let OrderKind::Order { session: at, .. } = &mut kind {
            *at = session;
        }
        assert_eq!(body(kind)["session"], word);
    }
    let [whole, dollars] = &fielded()[2..] else {
        unreachable!()
    };
    let dollars = body(dollars.clone())["orderLegCollection"][0].clone();
    assert_eq!(
        (&dollars["quantityType"], &dollars["quantity"]),
        (&json!("DOLLARS"), &json!(500))
    );
    let whole = body(whole.clone())["orderLegCollection"][0].clone();
    assert_eq!(whole["quantityType"], "ALL_SHARES");
}

/// The PORTAL's examples, byte for byte in structure: a market buy, a single
/// option limit on the padded OCC, a vertical's net debit, a trailing stop,
/// and the trigger-OCO bracket.
#[test]
fn the_portals_examples_are_the_bodies_sent() {
    assert_eq!(
        body(equity(Side::Buy, Exec::Market, Tif::Day)),
        json!({
            "orderType": "MARKET", "session": "NORMAL", "duration": "DAY",
            "orderStrategyType": "SINGLE",
            "orderLegCollection": [{"instruction": "BUY", "quantity": 15,
                "instrument": {"symbol": "XYZ", "assetType": "EQUITY"}}],
        })
    );
    let call = single_option(
        contract(
            "50",
            OptionRight::Call,
            Side::Buy,
            PositionIntentEffect::Open,
        ),
        d("10"),
        Exec::Limit(d("6.45")),
    );
    assert_eq!(
        body(call),
        json!({
            "complexOrderStrategyType": "NONE", "orderType": "LIMIT", "session": "NORMAL",
            "price": "6.45", "duration": "DAY", "orderStrategyType": "SINGLE",
            "orderLegCollection": [{"instruction": "BUY_TO_OPEN", "quantity": 10,
                "instrument": {"symbol": "XYZ   240315C00050000", "assetType": "OPTION"}}],
        })
    );
    let vertical = OrderKind::Spread {
        legs: vec![
            contract(
                "45",
                OptionRight::Put,
                Side::Buy,
                PositionIntentEffect::Open,
            ),
            contract(
                "43",
                OptionRight::Put,
                Side::Sell,
                PositionIntentEffect::Open,
            ),
        ],
        qty: d("2"),
        net: NetPrice::Debit(d("0.10")),
        tif: Tif::Day,
        session: EquitySession::Regular,
        constraints: None,
        chase: None,
        exits: vec![],
    };
    let sent = body(vertical);
    assert_eq!(sent["orderType"], "NET_DEBIT");
    assert_eq!(sent["price"], "0.1");
    assert_eq!(sent["complexOrderStrategyType"], "VERTICAL");
    assert_eq!(sent["orderLegCollection"][1]["instruction"], "SELL_TO_OPEN");
    assert_eq!(sent["orderLegCollection"][1]["quantity"], 2);
    assert_eq!(
        sent["orderLegCollection"][1]["instrument"]["symbol"],
        "XYZ   240315P00043000"
    );
    let trail = body(equity(
        Side::Sell,
        Exec::TrailingStop(Trail::Amount(d("10"))),
        Tif::Day,
    ));
    assert_eq!(
        (
            &trail["orderType"],
            &trail["stopPriceLinkBasis"],
            &trail["stopPriceLinkType"],
            &trail["stopPriceOffset"]
        ),
        (
            &json!("TRAILING_STOP"),
            &json!("BID"),
            &json!("VALUE"),
            &json!(10)
        )
    );
    let bracket = body(OrderKind::Order {
        instrument: Instrument::Equity {
            symbol: "XYZ".into(),
        },
        side: Side::Buy,
        qty: d("5"),
        entry: Some(Exec::Limit(d("14.97"))),
        exits: vec![Tranche {
            qty: d("5"),
            oca: OcaMode::CancelWithBlock,
            ..pair()
        }],
        tif: Tif::Day,
        session: EquitySession::Regular,
        notional: None,
        effect: None,
        constraints: None,
        chase: None,
    });
    assert_eq!(bracket["orderStrategyType"], "TRIGGER");
    assert_eq!(bracket["price"], "14.97");
    let oco = &bracket["childOrderStrategies"][0];
    assert_eq!(oco["orderStrategyType"], "OCO");
    let [target, stop] = oco["childOrderStrategies"].as_array().unwrap().as_slice() else {
        panic!("{oco}")
    };
    assert_eq!(
        (&target["orderType"], &target["price"]),
        (&json!("LIMIT"), &json!("15.27"))
    );
    assert_eq!(
        (&stop["orderType"], &stop["stopPrice"]),
        (&json!("STOP"), &json!("11.27"))
    );
    assert_eq!(stop["orderLegCollection"][0]["instruction"], "SELL");
}

/// Futures, future options and crypto never reach a body, nor a shape
/// Schwab does not take. An order with exits is sent for the regular session
/// alone, since a stop works in no other, never as the regular one. A share
/// group's entry opens and its pair over a held position closes: one asked to
/// do the other is never sent as a short or an opening buy.
#[test]
fn what_schwab_does_not_take_is_refused_before_any_http() {
    use PositionIntentEffect::{Close, Open};
    let one_of = |instrument| OrderKind::Order {
        instrument,
        side: Side::Buy,
        qty: d("1"),
        entry: Some(Exec::Market),
        exits: vec![],
        tif: Tif::Day,
        session: EquitySession::Regular,
        notional: None,
        effect: None,
        constraints: None,
        chase: None,
    };
    let but = |mut kind: OrderKind, change: fn(&mut OrderKind)| {
        change(&mut kind);
        kind
    };
    let under = |exec, asked: Constraints| {
        let mut kind = equity(Side::Buy, exec, Tif::Day);
        if let OrderKind::Order { constraints, .. } = &mut kind {
            *constraints = Some(asked);
        }
        kind
    };
    let market = || equity(Side::Buy, Exec::Market, Tif::Day);
    let mut asked = vec![
        (
            "a future".to_string(),
            one_of(Instrument::Future {
                root: "ES".into(),
                year: 2026,
                month: 12,
            }),
            "equities and options alone",
        ),
        (
            "crypto".into(),
            one_of(Instrument::Crypto {
                pair: "BTC/USD".into(),
            }),
            "equities and options alone",
        ),
        (
            "day till cancelled".into(),
            equity(Side::Buy, Exec::Market, Tif::Dtc),
            "tif",
        ),
        (
            "at the open".into(),
            equity(Side::Buy, Exec::Moo, Tif::Day),
            "moo",
        ),
        (
            "half a share".into(),
            but(market(), |kind| {
                if let OrderKind::Order { qty, .. } = kind {
                    *qty = d("0.5");
                }
            }),
            "qty",
        ),
        (
            "a market order off hours".into(),
            but(market(), |kind| {
                if let OrderKind::Order { session, .. } = kind {
                    *session = EquitySession::Extended;
                }
            }),
            "session",
        ),
        (
            "an unknown route".into(),
            under(
                Exec::Limit(d("1")),
                Constraints {
                    route: Some("SOHO".into()),
                    ..Constraints::default()
                },
            ),
            "route SOHO",
        ),
        (
            "a least fill".into(),
            under(
                Exec::Limit(d("1")),
                Constraints {
                    min_qty: Some(1),
                    ..Constraints::default()
                },
            ),
            "constraint min_qty",
        ),
        (
            "a buy of the whole position".into(),
            under(
                Exec::Market,
                Constraints {
                    all_shares: true,
                    ..Constraints::default()
                },
            ),
            "all_shares",
        ),
    ];
    for (class, instrument) in [("stock", stock()), ("option", option())] {
        for shape in ["bracket", "oto", "oco"] {
            asked.push((
                format!("{class} {shape} off hours"),
                exits(shape, &instrument, EquitySession::Extended, None),
                "session extended",
            ));
        }
    }
    for (shape, asks, why) in [
        ("bracket", Close, "a group entry that closes"),
        ("oto", Close, "a group entry that closes"),
        ("oco", Open, "an OCO that opens"),
    ] {
        let mut kind = exits(shape, &stock(), EquitySession::Regular, None);
        if let OrderKind::Order { effect, .. } = &mut kind {
            *effect = Some(asks);
        }
        asked.push((format!("a stock {shape} to {asks:?}"), kind, why));
    }
    for (case, kind, word) in asked {
        match order_body(&intent(kind)) {
            Err(BrokerageError::Unsupported(why)) => {
                assert!(why.contains(word), "{case}: {why}");
            }
            other => panic!("{case}: {other:?}"),
        }
    }
}

fn stock() -> Instrument {
    Instrument::Equity {
        symbol: "XYZ".into(),
    }
}

fn option() -> Instrument {
    contract(
        "50",
        OptionRight::Call,
        Side::Buy,
        PositionIntentEffect::Open,
    )
    .instrument
}

/// One of `instrument` with exits: a `bracket`, an `oto` or an `oco`.
fn exits(
    shape: &str,
    instrument: &Instrument,
    session: EquitySession,
    constraints: Option<Constraints>,
) -> OrderKind {
    let entry = (shape != "oco").then(|| Exec::Limit(d("14.97")));
    let (side, effect) = match entry {
        Some(_) => (Side::Buy, PositionIntentEffect::Open),
        None => (Side::Sell, PositionIntentEffect::Close),
    };
    OrderKind::Order {
        instrument: instrument.clone(),
        side,
        qty: Decimal::ONE,
        entry,
        exits: vec![Tranche {
            take: (shape != "oto").then(|| d("15.27")),
            ..pair()
        }],
        tif: Tif::Day,
        session,
        notional: None,
        effect: Some(effect),
        constraints,
        chase: None,
    }
}

/// A bracket, an OTO and an OCO write no constraint word, so each word a plain
/// order sends is refused on one, by name; a constraint with none set is not.
#[test]
fn a_group_with_a_constraint_is_refused() {
    use taji_plugin::vendor::brokerage::intent::{LinkBasis, LinkUnit, PriceLink, TaxLot};
    let asked = |set: fn(&mut Constraints)| {
        let mut c = Constraints::default();
        set(&mut c);
        c
    };
    let words = [
        asked(|c| c.all_or_none = true),
        asked(|c| c.do_not_reduce = true),
        asked(|c| c.trigger = Some(Trigger::Last)),
        asked(|c| c.route = Some("NASDAQ".into())),
        asked(|c| c.activate_at = Some("2027-06-18T14:00:00Z".parse().unwrap())),
        asked(|c| c.tax_lot = Some(TaxLot::Fifo)),
        asked(|c| c.activation_price = Some(d("10"))),
        asked(|c| c.stop_link = Some(LinkBasis::Last)),
        asked(|c| {
            c.limit_link = Some(PriceLink {
                basis: LinkBasis::Last,
                unit: LinkUnit::Value,
            });
        }),
        asked(|c| c.all_shares = true),
    ];
    for word in SENT {
        assert!(
            words.iter().any(|c| c.words() == [word]),
            "{word:?} untried"
        );
    }
    for instrument in [stock(), option()] {
        for shape in ["bracket", "oto", "oco"] {
            let group =
                |constraints| exits(shape, &instrument, EquitySession::Regular, constraints);
            assert_eq!(
                body(group(Some(Constraints::default()))),
                body(group(None)),
                "{shape}"
            );
            for c in &words {
                let word = c.words()[0].wire();
                match order_body(&intent(group(Some(c.clone())))) {
                    Err(BrokerageError::Unsupported(why)) => {
                        assert!(why.contains(word), "{shape} {word}: {why}");
                    }
                    other => panic!("{shape} with {word}: {other:?}"),
                }
            }
        }
    }
}

/// The plain market exit every class has (a supervised level reached, a
/// ticket's flatten): an equity and an option each go as Schwab's MARKET,
/// the option closing.
#[test]
fn each_class_market_exit_is_sent() {
    let exit = |symbol| {
        body(
            OrderKind::closing(symbol, Side::Sell, d("1"), Exec::Market, Tif::Day)
                .expect("an exit"),
        )
    };
    let shares = exit("AAPL");
    assert_eq!(
        (
            &shares["orderType"],
            &shares["session"],
            &shares["duration"],
            &shares["orderLegCollection"][0]["instruction"],
            &shares["orderLegCollection"][0]["instrument"]["assetType"],
        ),
        (
            &json!("MARKET"),
            &json!("NORMAL"),
            &json!("DAY"),
            &json!("SELL"),
            &json!("EQUITY")
        ),
        "{shares}"
    );
    let contract = exit("AAPL260925C00120000");
    assert_eq!(
        (
            &contract["orderType"],
            &contract["orderLegCollection"][0]["instruction"],
            &contract["orderLegCollection"][0]["instrument"]["assetType"],
            &contract["orderLegCollection"][0]["instrument"]["symbol"],
        ),
        (
            &json!("MARKET"),
            &json!("SELL_TO_CLOSE"),
            &json!("OPTION"),
            &json!("AAPL  260925C00120000")
        ),
        "{contract}"
    );
}
