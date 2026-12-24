use taji_ibkr::fake::FakeTws;
use taji_ibkr::ibapi::contracts::ContractDetails;
use taji_ibkr::ibapi::market_data::historical::{Bar, BarTimestamp};

use super::rebuilt::{Bars, KeptBars, Seat, every_ask_held};
use super::*;

/// 2024-01-02, a Tuesday, at UTC midnight.
const JAN_2: i64 = 1_704_153_600;
const DAY: i64 = 86_400;
const HOUR: i64 = 3_600;

fn minute(t: i64, close: f64) -> Bar {
    Bar {
        date: BarTimestamp::DateTime(time::OffsetDateTime::from_unix_timestamp(t).unwrap()),
        open: 10.5,
        high: 11.0,
        low: 9.0,
        close,
        volume: Some(100.0),
        wap: Some(10.125),
        count: Some(3),
    }
}

fn day(t: i64) -> Bar {
    Bar {
        date: BarTimestamp::Date(time::OffsetDateTime::from_unix_timestamp(t).unwrap().date()),
        ..minute(t, 10.25)
    }
}

/// A Gateway with `item`'s one listing, answering `pages` in turn.
fn gateway(fake: &FakeTws, item: &Subject, pages: Vec<Vec<Bar>>) {
    let mut contract =
        taji_ibkr::contract::contract_of(item, EquitySession::Regular).expect("a contract");
    contract.contract_id = 1;
    fake.details(vec![ContractDetails {
        contract,
        ..ContractDetails::default()
    }]);
    fake.pages.lock().unwrap().extend(pages.into_iter().map(Ok));
}

fn ask(
    item: Subject,
    timeframe: Timeframe,
    adjustment: Adjustment,
    session: EquitySession,
    span: (i64, i64),
) -> HistoryAsk {
    HistoryAsk {
        item,
        timeframe,
        from: span.0,
        to: span.1,
        adjustment,
        session,
        limit: None,
    }
}

fn aapl() -> Subject {
    Subject::of_row(InstrumentClass::Equity, "AAPL").unwrap()
}

/// The decoded frames and the call's words, and no account.
pub(super) fn kept() -> KeptBars {
    const BODY: &str = r#"{"session":"regular","bars":[{"time":1704153600,"open":10.5,"high":11.0,"low":9.0,"close":10.25,"volume":100.0,"wap":10.125,"count":3}]}"#;
    const ACCOUNT: &str = "DU1234567";
    let days = ask(
        aapl(),
        Timeframe::Daily,
        Adjustment::Split,
        EquitySession::Regular,
        (JAN_2, JAN_2 + 5 * DAY),
    );
    KeptBars {
        seat: Box::new(|_| {
            let fake = Arc::new(FakeTws::default());
            *fake.accounts.lock().unwrap() = vec![ACCOUNT.into()];
            gateway(&fake, &aapl(), vec![vec![day(JAN_2)]]);
            Seat::over(Arc::new(taji_ibkr::IbkrBars::new(fake, Arc::default())), ())
        }),
        format: taji_ibkr::BARS_FORMAT,
        reads: vec![vec![(days, BODY.into(), 1, 1)]],
        requests: |requests| {
            let [call] = requests[0].as_array().expect("calls").as_slice() else {
                panic!("one call: {requests:?}")
            };
            assert_eq!(call["method"], "reqHistoricalData");
            assert_eq!(call["url"], "tws");
            let params = &call["params"];
            assert_eq!(params["symbol"], "AAPL");
            assert_eq!(params["what_to_show"], "TRADES");
            assert_eq!(params["use_rth"], true);
            assert_eq!(params["end"], JAN_2 + 5 * DAY);
        },
        secrets: &[ACCOUNT, "account", "client"],
    }
}

/// Every read the rebuild is held to, each with what its Gateway answers:
/// a date-stamped day, a minute's exact close, the extended cut, `24h`'s
/// two venues, an option's folded hours, a coin's fractional volume and a
/// continuous future's one window to now.
fn cases() -> Vec<(HistoryAsk, Vec<Vec<Bar>>)> {
    // 03:00 ET, before the extended session; 09:00 ET inside it.
    let (night, morning) = (JAN_2 + 8 * HOUR, JAN_2 + 14 * HOUR);
    let at_open = JAN_2 + 14 * HOUR + 1_800;
    let span = (night, morning + 60);
    let coin = Bar {
        volume: Some(0.125),
        ..minute(morning, 42_000.25)
    };
    let hour = |t, close| Bar {
        wap: Some(0.0),
        ..minute(t, close)
    };
    vec![
        (
            ask(
                aapl(),
                Timeframe::Daily,
                Adjustment::Split,
                EquitySession::Regular,
                (JAN_2, JAN_2 + 2 * DAY),
            ),
            vec![vec![day(JAN_2), day(JAN_2 + DAY)]],
        ),
        (
            ask(
                aapl(),
                Timeframe::OneMinute,
                Adjustment::Split,
                EquitySession::Regular,
                (at_open, at_open + 120),
            ),
            vec![vec![
                minute(at_open, 1_234.567_890_1),
                minute(at_open + 60, 30.125),
            ]],
        ),
        (
            ask(
                Subject::of_row(InstrumentClass::Equity, "MSFT").unwrap(),
                Timeframe::OneMinute,
                Adjustment::Split,
                EquitySession::Extended,
                span,
            ),
            vec![vec![minute(night, 8.5), minute(morning, 10.5)]],
        ),
        (
            ask(
                Subject::of_row(InstrumentClass::Equity, "NVDA").unwrap(),
                Timeframe::OneMinute,
                Adjustment::Split,
                EquitySession::H24,
                span,
            ),
            vec![
                vec![minute(night, 8.5), minute(morning, 10.5)],
                vec![minute(night, 7.5), minute(morning, 7.5)],
            ],
        ),
        (
            ask(
                Subject::of_row(InstrumentClass::Option, "AAPL261218C00330000").unwrap(),
                Timeframe::Daily,
                Adjustment::Split,
                EquitySession::Regular,
                (JAN_2, JAN_2 + DAY),
            ),
            vec![vec![
                hour(JAN_2 + 15 * HOUR, 2.5),
                hour(JAN_2 + 16 * HOUR, 3.5),
            ]],
        ),
        (
            ask(
                Subject::of_row(InstrumentClass::Crypto, "BTC/USD").unwrap(),
                Timeframe::OneMinute,
                Adjustment::Raw,
                EquitySession::Regular,
                (morning, morning + 60),
            ),
            vec![vec![coin]],
        ),
        (
            ask(
                Subject::of_row(InstrumentClass::Future, "ES1!").unwrap(),
                Timeframe::OneMinute,
                Adjustment::Raw,
                EquitySession::Regular,
                (morning, morning + 120),
            ),
            vec![vec![
                minute(morning - 60, 1.5),
                minute(morning, 2.5),
                minute(morning + 60, 3.5),
                minute(morning + 120, 4.5),
            ]],
        ),
    ]
}

pub(super) fn bars() -> Bars {
    Bars {
        seat: |_| {
            let fake = Arc::new(FakeTws::default());
            let client = taji_ibkr::IbkrBars::new(fake.clone(), Arc::default());
            Seat {
                next: Box::new(move |n| {
                    let (a, pages) = cases().swap_remove(n);
                    gateway(&fake, &a.item, pages);
                }),
                ..Seat::over(Arc::new(client), ())
            }
        },
        asks: cases().into_iter().map(|(a, _)| a).collect(),
        rebuilt: |store, provider, asks, again| {
            every_ask_held(store, provider, asks, again);
            assert!(again[1].contains("1234.5678901"), "{}", again[1]);
            assert!(again[5].contains("0.125"), "{}", again[5]);
            assert!(!again[2].contains("8.5"), "the extended cut: {}", again[2]);
            let night = &again[3];
            assert!(night.contains("7.5") && night.contains("10.5"), "{night}");
        },
    }
}
