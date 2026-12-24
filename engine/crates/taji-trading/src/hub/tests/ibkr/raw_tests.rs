//! IBKR's stored products (`search`, `instrument`, `statistics`,
//! `corporate_actions`, `status`, `news`, `screener`) keep the Gateway's decoded
//! answer on their pull, and a rebuild answers them with no Gateway. `FakeTws`
//! stands in for the Gateway; nothing dials.

use std::sync::Arc;

use serde_json::{Value, json};
use taji_brokerage::{DataProduct, InstrumentClass, Subject};
use taji_ibkr::fake::FakeTws;
use taji_ibkr::ibapi::contracts::tick_types::TickType;
use taji_ibkr::ibapi::contracts::{Contract, ContractDetails};
use taji_ibkr::ibapi::market_data::historical::{Bar, BarTimestamp, HistogramEntry};
use taji_ibkr::ibapi::market_data::realtime::{TickGeneric, TickString, TickTypes};
use taji_ibkr::ibapi::news::{ArticleType, NewsArticleBody, NewsHeadline, NewsProvider};
use taji_ibkr::ibapi::scanner::ScannerData;
use taji_ibkr::raw;
use taji_ibkr::source::over;

use crate::hub::Hub;
use crate::hub::products::Unit;
use crate::hub::tests::rebuilt::{Products, Seat};

const ACCOUNT: &str = "DU1234567";
/// 2024-01-02 14:30 UTC.
const OPEN: i64 = 1_704_205_800;

fn unit(
    product: DataProduct,
    class: InstrumentClass,
    symbol: Option<&str>,
    words: &[(&str, &str)],
) -> Unit {
    Unit {
        product,
        class,
        asked: symbol.map(|s| Subject::of_row(class, s).expect("an item")),
        from: None,
        to: None,
        limit: None,
        words: words
            .iter()
            .map(|(w, v)| ((*w).to_string(), (*v).to_string()))
            .collect(),
        refresh: false,
    }
}

fn stock(symbol: &str, currency: &str) -> ContractDetails {
    let mut contract = Contract::stock(symbol).in_currency(currency).build();
    contract.contract_id = 100_001;
    contract.primary_exchange = "NASDAQ".into();
    contract.description = format!("{symbol} INC");
    ContractDetails {
        contract,
        long_name: format!("{symbol} INC"),
        min_tick: 0.01,
        market_rule_ids: vec![26],
        valid_exchanges: vec!["SMART".into(), "NASDAQ".into()],
        time_zone_id: "US/Eastern".into(),
        ..ContractDetails::default()
    }
}

fn future(local: &str, expiry: &str, currency: &str, conid: i32) -> ContractDetails {
    let mut contract = taji_ibkr::contract::contract_of(
        &Subject::of_row(InstrumentClass::Future, local).expect("a future"),
        taji_brokerage::EquitySession::Regular,
    )
    .expect("a contract");
    contract.local_symbol = local.into();
    contract.exchange = "CME".into();
    contract.multiplier = Some(2.0);
    contract.trading_class = "MNQ".into();
    contract.contract_id = conid;
    contract.currency = currency.into();
    ContractDetails {
        contract,
        contract_month: Some(expiry[..6].parse().unwrap()),
        real_expiration_date: Some(expiry.parse().unwrap()),
        long_name: "Micro E-Mini Nasdaq-100 Index".into(),
        ..ContractDetails::default()
    }
}

fn day(t: i64, close: f64) -> Bar {
    Bar {
        date: BarTimestamp::Date(time::OffsetDateTime::from_unix_timestamp(t).unwrap().date()),
        open: 1.5,
        high: 2.5,
        low: 1.25,
        close,
        volume: Some(0.0),
        wap: Some(0.0),
        count: Some(0),
    }
}

fn level(tick_type: TickType, value: f64) -> TickTypes {
    TickTypes::Generic(TickGeneric { tick_type, value })
}

/// One stored product: its format, the Gateway calls its pull names, the ask,
/// and what the Gateway answers it.
struct Case {
    format: &'static str,
    calls: usize,
    ask: Unit,
    script: fn(&FakeTws),
}

fn cases(now: i64) -> Vec<Case> {
    use DataProduct as P;
    use InstrumentClass::{Equity, Future};
    let news = Unit {
        from: Some(now - 86_400),
        to: Some(now),
        ..unit(P::News, Equity, Some("AAPL"), &[])
    };
    let series = Unit {
        from: Some(OPEN - 3 * 86_400),
        to: Some(OPEN + 86_400),
        ..unit(P::Statistics, Equity, Some("AAPL"), &[("kind", "hv")])
    };
    vec![
        Case {
            format: raw::SEARCH_FORMAT,
            calls: 1,
            ask: unit(P::Search, Equity, None, &[("search", "app")]),
            script: |fake| {
                let mut found = Vec::new();
                for (symbol, currency) in [("AAPL", "USD"), ("AAPL", "MXN"), ("APLE", "USD")] {
                    found.push((stock(symbol, currency).contract, vec!["OPT".to_string()]));
                }
                *fake.symbols.lock().unwrap() = found;
            },
        },
        Case {
            format: raw::SEARCH_FORMAT,
            calls: 1,
            ask: unit(P::Search, Future, None, &[("search", "mnq")]),
            script: |fake| {
                fake.details(vec![
                    future("MNQZ99", "20991217", "USD", 11),
                    future("MNQH99", "20990917", "USD", 12),
                    future("MNQZ98", "20981218", "EUR", 13),
                ]);
            },
        },
        Case {
            format: raw::INSTRUMENT_FORMAT,
            calls: 3,
            ask: unit(P::Instrument, Equity, Some("AAPL"), &[]),
            script: |fake| {
                fake.details(vec![stock("AAPL", "USD")]);
                *fake.rule.lock().unwrap() = vec![(0.0, 0.01), (1.0, 0.0001)];
                *fake.generic.lock().unwrap() = vec![level(TickType::Shortable, 3.0)];
            },
        },
        Case {
            format: raw::INSTRUMENT_FORMAT,
            calls: 2,
            ask: unit(P::Instrument, Future, Some("MNQZ99"), &[]),
            script: |fake| fake.details(vec![future("MNQZ99", "20991217", "USD", 11)]),
        },
        Case {
            format: raw::STATISTICS_FORMAT,
            calls: 1,
            ask: unit(P::Statistics, Equity, Some("AAPL"), &[]),
            script: |fake| {
                fake.details(vec![stock("AAPL", "USD")]);
                *fake.generic.lock().unwrap() = vec![
                    level(TickType::Low13Week, 120.5),
                    level(TickType::High13Week, 199.25),
                    TickTypes::String(TickString {
                        tick_type: TickType::RtVolume,
                        value: "190.5;100;1704205800000;5000;190.25;true".into(),
                    }),
                ];
            },
        },
        Case {
            format: raw::STATISTICS_FORMAT,
            calls: 1,
            ask: unit(
                P::Statistics,
                Equity,
                Some("AAPL"),
                &[("kind", "histogram"), ("period", "day")],
            ),
            script: |fake| {
                fake.details(vec![stock("AAPL", "USD")]);
                *fake.histogram.lock().unwrap() = vec![
                    HistogramEntry {
                        price: 190.5,
                        size: Some(1_200.0),
                    },
                    HistogramEntry {
                        price: 191.0,
                        size: Some(800.0),
                    },
                ];
            },
        },
        Case {
            format: raw::STATISTICS_FORMAT,
            calls: 1,
            ask: series,
            script: |fake| {
                fake.details(vec![stock("AAPL", "USD")]);
                fake.pages
                    .lock()
                    .unwrap()
                    .push_back(Ok(vec![day(OPEN - 2 * 86_400, 0.25), day(OPEN, 0.3125)]));
            },
        },
        Case {
            format: raw::STATISTICS_FORMAT,
            calls: 1,
            ask: unit(P::Statistics, Future, Some("MNQZ99"), &[]),
            script: |fake| {
                fake.details(vec![future("MNQZ99", "20991217", "USD", 11)]);
                *fake.generic.lock().unwrap() = vec![level(TickType::FuturesOpenInterest, 4_321.0)];
            },
        },
        Case {
            format: raw::CORPORATE_ACTIONS_FORMAT,
            calls: 1,
            ask: unit(P::CorporateActions, Equity, Some("AAPL"), &[]),
            script: |fake| {
                fake.details(vec![stock("AAPL", "USD")]);
                *fake.generic.lock().unwrap() = vec![TickTypes::String(TickString {
                    tick_type: TickType::IbDividends,
                    value: "0.96,1.0,20240215,0.24".into(),
                })];
            },
        },
        Case {
            format: raw::STATUS_FORMAT,
            calls: 1,
            ask: unit(P::Status, Equity, Some("AAPL"), &[]),
            script: |fake| {
                fake.details(vec![stock("AAPL", "USD")]);
                *fake.generic.lock().unwrap() = vec![level(TickType::Halted, 2.0)];
            },
        },
        Case {
            format: raw::NEWS_FORMAT,
            calls: 4,
            ask: news,
            script: |fake| {
                fake.details(vec![stock("AAPL", "USD")]);
                *fake.providers.lock().unwrap() = vec![NewsProvider {
                    code: "BRFG".into(),
                    name: "Briefing.com".into(),
                }];
                let at = |t| time::OffsetDateTime::from_unix_timestamp(t).unwrap();
                *fake.articles.lock().unwrap() = ["BRFG$1", "BRFG$2"]
                    .iter()
                    .zip([OPEN, OPEN - 600])
                    .map(|(id, t)| NewsHeadline {
                        time: Some(at(t)),
                        provider_code: "BRFG".into(),
                        article_id: (*id).into(),
                        headline: format!("headline {id}"),
                        extra_data: Some("A:800015".into()),
                    })
                    .collect();
                let mut bodies = fake.bodies.lock().unwrap();
                bodies.insert(
                    ("BRFG".into(), "BRFG$1".into()),
                    NewsArticleBody {
                        article_type: ArticleType::Text,
                        article_text: "<p>AAPL</p>".into(),
                    },
                );
                bodies.insert(
                    ("BRFG".into(), "BRFG$2".into()),
                    NewsArticleBody {
                        article_type: ArticleType::Binary,
                        article_text: "JVBERi0".into(),
                    },
                );
            },
        },
        Case {
            format: raw::SCREENER_FORMAT,
            calls: 1,
            ask: unit(P::Screener, Equity, None, &[("scan", "gainers")]),
            script: |fake| {
                let mut details = stock("AAPL", "USD");
                details.contract.primary_exchange = "NASDAQ".into();
                *fake.scans.lock().unwrap() = vec![ScannerData {
                    rank: 0,
                    contract: details.contract,
                    ..ScannerData::default()
                }];
            },
        },
        Case {
            format: raw::SCREENER_FORMAT,
            calls: 1,
            ask: unit(P::Screener, Equity, None, &[("scan", "params")]),
            script: |fake| *fake.params.lock().unwrap() = "<ScanParameterResponse/>".into(),
        },
        // An empty search and a future's statistics over a range ask the Gateway nothing: one
        // that lists no contract would refuse them.
        Case {
            format: raw::SEARCH_FORMAT,
            calls: 0,
            ask: unit(P::Search, Equity, None, &[("search", " ")]),
            script: |fake| fake.details(Vec::new()),
        },
        Case {
            format: raw::STATISTICS_FORMAT,
            calls: 0,
            ask: Unit {
                from: Some(OPEN - 86_400),
                to: Some(OPEN),
                ..unit(P::Statistics, Future, Some("MNQZ99"), &[])
            },
            script: |fake| fake.details(Vec::new()),
        },
    ]
}

/// The decoded frames of an ask's calls, one JSON document.
pub(crate) fn stored_products() -> Products {
    Products {
        seat: |rt, store, now| {
            let fake = Arc::new(FakeTws::default());
            *fake.accounts.lock().unwrap() = vec![ACCOUNT.into()];
            let hub = Hub::sourced(
                Vec::new(),
                over(fake.clone()),
                rt.handle().clone(),
                store.clone(),
            );
            let cases = cases(now);
            Seat {
                next: Box::new(move |n| (cases[n].script)(&fake)),
                ..Seat::over(hub, ())
            }
        },
        asks: |now| {
            (cases(now).into_iter())
                .map(|case| (case.format, case.calls, case.ask))
                .collect()
        },
        secrets: &[ACCOUNT, "account"],
        call: |call| {
            call["url"] == "tws"
                && call["method"]
                    .as_str()
                    .is_some_and(|m| m.starts_with("req"))
        },
        documents: |calls| calls.min(1),
        kept: |pulls, answers| {
            assert!(answers.iter().all(|a| a["rows"].is_array()), "{answers:?}");
            let body = |n: usize| -> Value {
                serde_json::from_slice(pulls[n].body.as_deref().expect("a body")).expect("json")
            };
            // The search keeps what IB matched, a MXN listing included; the cut is the parse's.
            assert_eq!(body(0)["found"].as_array().map(Vec::len), Some(3));
            // A root's contracts are kept before the USD cut.
            assert_eq!(body(1)["futures"].as_array().map(Vec::len), Some(3));
            assert_eq!(body(2)["ticks"]["values"]["46"], json!(3.0));
            assert_eq!(pulls[3].request[1]["method"], "reqHeadTimestamp");
            assert_eq!(body(10)["headlines"][1]["body"]["binary"], json!(true));
            assert_eq!(pulls[10].request[1]["method"], "reqHistoricalNews");
        },
        answers: |was, _| {
            // The cut is the parse's: USD stocks only, the unexpired future first.
            let symbols = |n: usize| -> Vec<&str> {
                was[n]["rows"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter_map(|r| r["symbol"].as_str())
                    .collect()
            };
            assert_eq!(symbols(0), ["AAPL", "APLE"]);
            assert_eq!(symbols(1), ["MNQH99", "MNQZ99"], "{}", was[1]);
            for (n, row, field, want) in [
                (2, 0, "shortable", json!(true)),
                (3, 0, "earliest_utc", json!(0)),
                (4, 0, "high_13w", json!(199.25)),
                (5, 1, "size", json!(800.0)),
                (6, 1, "close", json!(0.3125)),
                (7, 0, "quantity", json!(4_321.0)),
                (8, 0, "rate", json!(0.24)),
                (9, 0, "status", json!("halted")),
                (11, 0, "symbol", json!("AAPL")),
                (12, 0, "xml", json!("<ScanParameterResponse/>")),
            ] {
                assert_eq!(was[n]["rows"][row][field], want, "{}", was[n]);
            }
            assert_eq!(was[10]["rows"].as_array().map(Vec::len), Some(2));
            assert_eq!(was[10]["providers"][0]["code"], json!("BRFG"));
            assert_eq!(was[13]["rows"], json!([]));
            assert_eq!(was[14]["rows"], json!([]));
        },
    }
}
