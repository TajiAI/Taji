use taji_ibkr::fake::FakeTws;
use taji_ibkr::ibapi::contracts::ContractDetails;
use taji_ibkr::ibapi::market_data::historical::{Bar, BarTimestamp};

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

fn read_from(store: &Store, a: &HistoryAsk) -> String {
    let interval = Interval::of_item(a.timeframe, &a.item);
    let held = store
        .find(
            &a.item.key().to_uppercase(),
            interval,
            a.adjustment,
            Some(taji_ibkr::provider()),
            a.session,
        )
        .expect("held");
    let rows = store.read(&held, a.timeframe, a.from, a.to).expect("rows");
    serde_json::to_string(&rows).expect("rows as words")
}

/// An IBKR pull keeps the decoded frames and the call's words, and no account.
#[test]
fn an_ibkr_pull_keeps_its_raw_answer() {
    const BODY: &str = r#"{"session":"regular","bars":[{"time":1704153600,"open":10.5,"high":11.0,"low":9.0,"close":10.25,"volume":100.0,"wap":10.125,"count":3}]}"#;
    const ACCOUNT: &str = "DU1234567";
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let fake = Arc::new(FakeTws::default());
    *fake.accounts.lock().unwrap() = vec![ACCOUNT.into()];
    gateway(&fake, &aapl(), vec![vec![day(JAN_2)]]);
    let (_tmp, store) = store();
    let hub = stored_hub(&rt, &store);
    let client: Arc<dyn HistoricalData> = Arc::new(taji_ibkr::IbkrBars::new(fake, Arc::default()));
    let served = hub
        .many_on(
            &[ask(
                aapl(),
                Timeframe::Daily,
                Adjustment::Split,
                EquitySession::Regular,
                (JAN_2, JAN_2 + 5 * DAY),
            )],
            taji_ibkr::provider(),
            &client,
            &Paid::default(),
            false,
        )
        .block();
    assert!(served.iter().all(Result::is_ok), "{served:?}");
    let rows = store.pull_rows().expect("the log");
    assert_eq!(rows.len(), 1, "{rows:?}");
    let row = &rows[0];
    assert_eq!(row.status, "ok");
    assert_eq!(row.format.as_deref(), Some(taji_ibkr::BARS_FORMAT));
    assert_eq!(row.body.as_deref(), Some(BODY.as_bytes()));
    assert_eq!(row.body_len, Some(i64::try_from(BODY.len()).unwrap()));
    assert_eq!(row.rows, Some(1));
    assert_eq!(
        row.request.as_array().map(Vec::len),
        Some(1),
        "{:?}",
        row.request
    );
    assert_eq!(row.request[0]["method"], "reqHistoricalData");
    assert_eq!(row.request[0]["url"], "tws");
    let params = &row.request[0]["params"];
    assert_eq!(params["symbol"], "AAPL");
    assert_eq!(params["what_to_show"], "TRADES");
    assert_eq!(params["use_rth"], true);
    assert_eq!(params["end"], JAN_2 + 5 * DAY);
    let request = row.request.to_string();
    for secret in [ACCOUNT, "account", "client"] {
        assert!(!request.contains(secret), "{secret} in {request}");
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

/// The first life of [`an_ibkr_rebuild_answers_the_same_bars_with_no_gateway`].
#[test]
#[ignore = "a rebuild test's first life"]
fn ibkr_rebuild_child() {
    let Ok(root) = std::env::var("TAJI_STORE_CRASH_ROOT") else {
        return;
    };
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let store = Store::new(root.into());
    let hub = stored_hub(&rt, &store);
    let fake = Arc::new(FakeTws::default());
    let client: Arc<dyn HistoricalData> =
        Arc::new(taji_ibkr::IbkrBars::new(fake.clone(), Arc::default()));
    let mut read = Vec::new();
    for (a, pages) in cases() {
        gateway(&fake, &a.item, pages);
        let served = hub
            .many_on(
                std::slice::from_ref(&a),
                taji_ibkr::provider(),
                &client,
                &Paid::default(),
                false,
            )
            .block();
        assert!(served[0].is_ok(), "{a:?}: {served:?}");
        store.settled().expect("landed");
        read.push(read_from(&store, &a));
    }
    std::fs::write(
        std::env::var("TAJI_STORE_CRASH_READ").expect("where"),
        read.join("\n"),
    )
    .expect("written");
}

#[test]
fn an_ibkr_rebuild_answers_the_same_bars_with_no_gateway() {
    let tmp = tempfile::tempdir().expect("a root");
    let root = tmp.path().join("store");
    let read = tmp.path().join("read");
    let first = std::process::Command::new(std::env::current_exe().expect("this test"))
        .args([
            "--exact",
            "hub::tests::raw_ibkr::ibkr_rebuild_child",
            "--ignored",
        ])
        .env("TAJI_STORE_CRASH_ROOT", &root)
        .env("TAJI_STORE_CRASH_READ", &read)
        .output()
        .expect("the child");
    assert!(first.status.success(), "{first:?}");
    for file in ["catalog.db", "taji.duckdb"] {
        for suffix in ["", "-wal", "-shm", ".wal"] {
            let _ = std::fs::remove_file(root.join(format!("{file}{suffix}")));
        }
    }
    // The fake died with the child, and nothing below holds a client.
    let store = Store::new(root);
    let asks: Vec<HistoryAsk> = cases().into_iter().map(|(a, _)| a).collect();
    let again: Vec<String> = asks.iter().map(|a| read_from(&store, a)).collect();
    let before = std::fs::read_to_string(&read).expect("the first life's");
    assert_eq!(before, again.join("\n"));
    assert!(!before.contains("[]"), "something was held: {before}");
    assert!(before.contains("1234.5678901"), "{before}");
    assert!(before.contains("0.125"), "{before}");
    let now = taji_types::clock::now().as_second();
    for a in &asks {
        let answer = serve(
            a,
            taji_ibkr::provider(),
            &store,
            &Paid::default(),
            now,
            (None, None),
            false,
            &|_, _, _| panic!("a vendor call"),
        )
        .expect("held");
        assert_eq!(answer.source, "cache", "{a:?}");
        assert!(!answer.rows.is_empty(), "{a:?}");
    }
    let extended = &again[2];
    assert!(!extended.contains("8.5"), "the extended cut: {extended}");
    let night = &again[3];
    assert!(night.contains("7.5") && night.contains("10.5"), "{night}");
}
