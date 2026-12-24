//! IBKR's stored products (`search`, `instrument`, `statistics`,
//! `corporate_actions`, `status`, `news`, `screener`) keep the Gateway's decoded
//! answer on their pull, and a rebuild answers them with no Gateway. `FakeTws`
//! stands in for the Gateway; nothing dials.

use std::future::Ready;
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

use crate::error::TradingError;
use crate::hub::Hub;
use crate::hub::products::{Unit, serve_read};
use crate::hub::store::Store;
use crate::hub::tests::store as a_store;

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
    ]
}

/// Asks the Gateway nothing: an empty search, a future's statistics over a range.
fn nothing() -> Vec<(&'static str, Unit)> {
    use DataProduct as P;
    use InstrumentClass::{Equity, Future};
    vec![
        (
            raw::SEARCH_FORMAT,
            unit(P::Search, Equity, None, &[("search", " ")]),
        ),
        (
            raw::STATISTICS_FORMAT,
            Unit {
                from: Some(OPEN - 86_400),
                to: Some(OPEN),
                ..unit(P::Statistics, Future, Some("MNQZ99"), &[])
            },
        ),
    ]
}

fn seated(rt: &tokio::runtime::Handle, store: &Store) -> (Arc<Hub>, Arc<FakeTws>) {
    let fake = Arc::new(FakeTws::default());
    *fake.accounts.lock().unwrap() = vec![ACCOUNT.into()];
    let hub = Hub::sourced(Vec::new(), over(fake.clone()), rt.clone(), store.clone());
    (hub, fake)
}

/// What the store alone answers `ask` at `now`: the Gateway would panic.
fn from_the_store(ask: &Unit, store: &Store, now: i64) -> Value {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    rt.block_on(serve_read(
        ask,
        taji_ibkr::provider(),
        store,
        now,
        |_| -> Ready<Result<Value, TradingError>> { panic!("a Gateway call: {ask:?}") },
    ))
    .expect("held")
}

/// Every pull's `applied.error`, oldest first.
fn applied(store: &Store) -> Vec<Option<String>> {
    store.settled().expect("open");
    let c = rusqlite::Connection::open(store.root.join("catalog.db")).expect("the catalog");
    let mut errors = c
        .prepare("SELECT error FROM applied ORDER BY pull_id")
        .expect("a query");
    let errors = errors.query_map([], |r| r.get(0)).expect("rows");
    errors.collect::<Result<_, _>>().expect("errors")
}

/// Each pull: `format`, the decoded frame in `body`, one `request` entry per
/// Gateway call and never the account; a read that asks the Gateway nothing is
/// an `empty` one with nothing to replay.
#[tokio::test(flavor = "multi_thread")]
async fn a_stored_ibkr_product_keeps_its_raw_answer() {
    let (_tmp, store) = a_store();
    let (hub, fake) = seated(&tokio::runtime::Handle::current(), &store);
    for case in cases(taji_types::clock::now().as_second()) {
        (case.script)(&fake);
        let before = store.pull_rows().expect("the log").len();
        let body = hub
            .serve_product(taji_ibkr::provider(), &case.ask, &store)
            .await
            .unwrap_or_else(|e| panic!("{:?}: {e}", case.ask));
        let rows = store.pull_rows().expect("the log");
        let [pull] = &rows[before..] else {
            panic!("one pull of {:?}: {:?}", case.ask, &rows[before..])
        };
        assert_eq!(pull.format.as_deref(), Some(case.format), "{:?}", case.ask);
        assert_eq!(pull.status, "ok", "{:?}", case.ask);
        let kept = pull.body.as_deref().expect("a body");
        assert_eq!(pull.body_len, Some(i64::try_from(kept.len()).unwrap()));
        assert_eq!(
            pull.request.as_array().map(Vec::len),
            Some(case.calls),
            "{:?}: {}",
            case.ask,
            pull.request
        );
        for entry in pull.request.as_array().unwrap() {
            assert!(entry["method"].as_str().unwrap().starts_with("req"));
            assert_eq!(entry["url"], "tws");
        }
        let request = pull.request.to_string();
        let text = String::from_utf8(kept.to_vec()).expect("text");
        for secret in [ACCOUNT, "account"] {
            assert!(!request.contains(secret), "{secret} in {request}");
            assert!(!text.contains(secret), "{secret} in {text}");
        }
        assert!(
            serde_json::from_slice::<Value>(kept).is_ok(),
            "{:?}: one JSON document",
            case.ask
        );
        assert!(body["rows"].is_array(), "{:?}: {body}", case.ask);
    }
    let rows = store.pull_rows().expect("the log");
    let body = |n: usize| -> Value {
        serde_json::from_slice(rows[n].body.as_deref().expect("a body")).expect("json")
    };
    // The search keeps what IB matched, a MXN listing included; the cut is the parse's.
    assert_eq!(body(0)["found"].as_array().map(Vec::len), Some(3));
    // A root's contracts are kept before the USD cut.
    assert_eq!(body(1)["futures"].as_array().map(Vec::len), Some(3));
    assert_eq!(body(2)["ticks"]["values"]["46"], json!(3.0));
    assert_eq!(rows[3].request[1]["method"], "reqHeadTimestamp");
    assert_eq!(body(10)["headlines"][1]["body"]["binary"], json!(true));
    assert_eq!(rows[10].request[1]["method"], "reqHistoricalNews");
    // A Gateway of its own, unscripted: it lists no contract, so a read that asked it for one is refused.
    let (_tmp, store) = a_store();
    let (hub, _) = seated(&tokio::runtime::Handle::current(), &store);
    for (format, ask) in nothing() {
        let before = store.pull_rows().expect("the log").len();
        let body = hub
            .serve_product(taji_ibkr::provider(), &ask, &store)
            .await
            .expect("answered");
        assert_eq!(body["rows"], json!([]), "{ask:?}");
        let rows = store.pull_rows().expect("the log");
        let [pull] = &rows[before..] else {
            panic!("one pull of {ask:?}: {:?}", &rows[before..])
        };
        assert_eq!(pull.status, "empty", "{ask:?}");
        assert_eq!(pull.format.as_deref(), Some(format));
        assert_eq!(pull.request, json!([]));
    }
}

/// The first life of [`a_rebuild_answers_every_ibkr_product_from_the_log`]: what
/// the store then answers, and at what instant, to `TAJI_STORE_CRASH_READ`.
#[test]
#[ignore = "a rebuild test's first life"]
fn ibkr_products_child() {
    let Ok(root) = std::env::var("TAJI_STORE_CRASH_ROOT") else {
        return;
    };
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let store = Store::new(root.into());
    let (hub, fake) = seated(rt.handle(), &store);
    let asked = taji_types::clock::now().as_second();
    let mut asks: Vec<Unit> = Vec::new();
    for case in cases(asked) {
        (case.script)(&fake);
        rt.block_on(hub.serve_product(taji_ibkr::provider(), &case.ask, &store))
            .unwrap_or_else(|e| panic!("{:?}: {e}", case.ask));
        asks.push(case.ask);
    }
    for (_, ask) in nothing() {
        rt.block_on(hub.serve_product(taji_ibkr::provider(), &ask, &store))
            .unwrap_or_else(|e| panic!("{ask:?}: {e}"));
        asks.push(ask);
    }
    store.settled().expect("landed");
    let now = taji_types::clock::now().as_second();
    let read: Vec<Value> = asks
        .iter()
        .map(|ask| from_the_store(ask, &store, now))
        .collect();
    std::fs::write(
        std::env::var("TAJI_STORE_CRASH_READ").expect("where"),
        json!({"asked": asked, "now": now, "read": read}).to_string(),
    )
    .expect("written");
}

/// Delete everything derived, reopen, and read with a Gateway that panics: every
/// product answers the JSON it answered, byte for byte, its pulls clean.
#[test]
fn a_rebuild_answers_every_ibkr_product_from_the_log() {
    let tmp = tempfile::tempdir().expect("a root");
    let root = tmp.path().join("store");
    let read = tmp.path().join("read");
    // The first life's clock runs a minute behind this one's: an ask off the
    // clock is another key.
    let now = taji_types::clock::now();
    let behind = format!(
        "{}@{}",
        now - jiff::SignedDuration::from_mins(1),
        now.as_second()
    );
    let first = std::process::Command::new(std::env::current_exe().expect("this test"))
        .args([
            "--exact",
            "hub::tests::ibkr::raw_tests::ibkr_products_child",
            "--ignored",
        ])
        .env("TAJI_STORE_CRASH_ROOT", &root)
        .env("TAJI_STORE_CRASH_READ", &read)
        .env("TAJI_CLOCK", behind)
        .output()
        .expect("the child");
    assert!(first.status.success(), "{first:?}");
    for file in ["catalog.db", "taji.duckdb"] {
        for suffix in ["", "-wal", "-shm", ".wal"] {
            let _ = std::fs::remove_file(root.join(format!("{file}{suffix}")));
        }
    }
    let before: Value =
        serde_json::from_str(&std::fs::read_to_string(&read).expect("the first life's"))
            .expect("json");
    let now = before["now"].as_i64().expect("its instant");
    let store = Store::new(root);
    let asks: Vec<Unit> = cases(before["asked"].as_i64().expect("what it asked"))
        .into_iter()
        .map(|case| case.ask)
        .chain(nothing().into_iter().map(|(_, ask)| ask))
        .collect();
    let was = before["read"].as_array().expect("its reads");
    assert_eq!(was.len(), asks.len());
    for (was, ask) in was.iter().zip(&asks) {
        let again = from_the_store(ask, &store, now);
        assert_eq!(was.to_string(), again.to_string(), "{ask:?}");
    }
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
    assert_eq!(was[2]["rows"][0]["shortable"], json!(true), "{}", was[2]);
    assert_eq!(was[3]["rows"][0]["earliest_utc"], json!(0), "{}", was[3]);
    assert_eq!(was[4]["rows"][0]["high_13w"], json!(199.25), "{}", was[4]);
    assert_eq!(was[5]["rows"][1]["size"], json!(800.0), "{}", was[5]);
    assert_eq!(was[6]["rows"][1]["close"], json!(0.3125), "{}", was[6]);
    assert_eq!(was[7]["rows"][0]["quantity"], json!(4_321.0), "{}", was[7]);
    assert_eq!(was[8]["rows"][0]["rate"], json!(0.24), "{}", was[8]);
    assert_eq!(was[9]["rows"][0]["status"], json!("halted"), "{}", was[9]);
    assert_eq!(was[10]["rows"].as_array().map(Vec::len), Some(2));
    assert_eq!(was[10]["providers"][0]["code"], json!("BRFG"));
    assert_eq!(was[11]["rows"][0]["symbol"], json!("AAPL"), "{}", was[11]);
    assert_eq!(
        was[12]["rows"][0]["xml"],
        json!("<ScanParameterResponse/>"),
        "{}",
        was[12]
    );
    assert_eq!(was[13]["rows"], json!([]));
    assert_eq!(was[14]["rows"], json!([]));
    let errors = applied(&store);
    assert_eq!(errors.len(), asks.len());
    assert!(errors.iter().all(Option::is_none), "{errors:?}");
}
