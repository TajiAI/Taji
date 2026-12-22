//! A native tier read through `hub::serve` and the real adapter stores the
//! vendor's own bars: a 30m read's equal in OHLC to the fold of the same
//! vendor's 1m (Massive's volume to the rounding of its fractional minutes;
//! Yahoo's volume is its own, served as given), and a 1h or 4h read's starting
//! where the fold of the vendor's own 30m does, its values as given, each
//! difference printed. Read-only, `#[ignore]`d:
//!
//! ```text
//! set -a; . <repo>/.env; set +a
//! cargo test -p taji-open --test tier_native_live -- --ignored --nocapture --test-threads=1
//! ```
//!
//! Needs `TRADESTATION_API_KEY`/`_SECRET`/`_REFRESH_TOKEN`, `ALPACA_API_KEY`/`_SECRET`
//! and `MASSIVE_API_KEY` (free tier, 5 requests a minute: a test spends two to
//! eight, pausing a minute past four); no key is printed. Yahoo needs none, only a debug build's Python (`make setup`).

use std::sync::{Arc, Mutex};

use rust_decimal::Decimal;
use taji_brokerage::{
    EquitySession, HistoricalData, InstrumentClass, Interval, ProviderId, Subject,
};
use taji_trading::TradingError;
use taji_trading::hub::grants::Grants;
use taji_trading::hub::store::{Paid, Store};
use taji_trading::hub::{HistoryAsk, aggregate_session, serve};
use taji_types::{Adjustment, OHLCV, Timeframe};

fn et(month: i8, day: i8, hour: i8) -> i64 {
    jiff::civil::date(2026, month, day)
        .at(hour, 0, 0, 0)
        .in_tz("America/New_York")
        .expect("a New York time")
        .timestamp()
        .as_second()
}

/// One read: the tier, the size its fold is checked against, and the session.
#[derive(Clone, Copy)]
struct Read {
    tier: Timeframe,
    base: Timeframe,
    session: EquitySession,
}

const THIRTY: Read = Read {
    tier: Timeframe::ThirtyMinute,
    base: Timeframe::OneMinute,
    session: EquitySession::Regular,
};

const fn hours(tier: Timeframe, session: EquitySession) -> Read {
    Read {
        tier,
        base: Timeframe::ThirtyMinute,
        session,
    }
}

/// `item` at `read.tier` over `[from, to)` through `serve` off `adapter`;
/// checks the vendor was asked at the tier alone, the store holds the answer's
/// rows, and each answered bar has a fold bar of the adapter's `read.base` at
/// its start. A 30m read's OHLC equals the fold's, its volume within
/// `volume_slack` shares (`None`: the vendor's own, only printed); an hour
/// read's differences are printed, not failed.
async fn check(
    adapter: Arc<dyn HistoricalData>,
    provider: ProviderId,
    (class, symbol): (InstrumentClass, &str),
    adjustment: Adjustment,
    (from, to): (i64, i64),
    read: Read,
    volume_slack: Option<Decimal>,
) {
    let item = Subject::of_row(class, symbol).expect("an item");
    let Read {
        tier,
        base,
        session,
    } = read;
    let ask = HistoryAsk {
        item: item.clone(),
        timeframe: tier,
        from,
        to,
        adjustment,
        session,
        limit: None,
    };
    let tmp = tempfile::tempdir().expect("a temp store");
    let store = Store::new(tmp.path().join("store"));
    let asked = Mutex::new(Vec::new());
    let history = serve(
        &ask,
        provider,
        &Grants::default(),
        &store,
        &Paid::default(),
        taji_types::clock::now().as_second(),
        (None, None),
        false,
        |timeframe, from, to| {
            asked.lock().expect("log").push(timeframe);
            let (adapter, item) = (adapter.clone(), item.clone());
            async move {
                adapter
                    .get_bars_session(&item, timeframe, from, to, adjustment, session)
                    .await
                    .map_err(|e| TradingError::Vendor(e.to_string()))
            }
        },
    )
    .await
    .expect("the bars");

    let asked = asked.lock().expect("log").clone();
    assert!(
        !asked.is_empty() && asked.iter().all(|&t| t == tier),
        "{provider:?} {symbol} {tier}: asked {asked:?}"
    );
    store.settled().expect("the write landed");
    let held = store
        .find(
            symbol,
            Interval::of(tier, None),
            adjustment,
            Some(provider),
            session,
        )
        .expect("the tier's series");
    let stored = store.read(&held, tier, from, to).expect("its rows");
    assert_eq!(
        stored, history.rows,
        "{provider:?} {symbol} {tier}: stored = answered"
    );
    assert!(
        !history.rows.is_empty(),
        "{provider:?} {symbol} {tier}: bars"
    );

    let finer = adapter
        .get_bars_session(&item, base, from, to, adjustment, session)
        .await
        .expect("the finer bars");
    let strict = tier == Timeframe::ThirtyMinute;
    if finer.is_empty() && !strict {
        // Past the vendor's reach for `base` (Yahoo's 30m: 60 days); the
        // starts the store kept are its grid's.
        println!(
            "{provider:?} {symbol} {tier} {session:?}: {} native bars stored (first {}), no {base} to fold",
            history.rows.len(),
            history.rows[0].time,
        );
        return;
    }
    let fold = aggregate_session(&finer, tier, symbol, class, session);
    // The fold of a vendor that sends extended bars is not cut to the
    // session; `serve` cuts the answer, so the fold is read at its times.
    let folded: Vec<&OHLCV> = history
        .rows
        .iter()
        .filter_map(|r| fold.iter().find(|f| f.time == r.time))
        .collect();
    assert_eq!(
        folded.len(),
        history.rows.len(),
        "{provider:?} {symbol} {tier}: a fold bar at each native start"
    );
    let ohlc = |b: &OHLCV| (b.time, b.open, b.high, b.low, b.close);
    let (mut widest, mut differ) = (Decimal::ZERO, 0);
    for (n, f) in history.rows.iter().zip(&folded) {
        if strict {
            assert_eq!(
                ohlc(n),
                ohlc(f),
                "{provider:?} {symbol}: native = fold of {base}"
            );
        } else if ohlc(n) != ohlc(f) {
            differ += 1;
            println!(
                "  {provider:?} {symbol} {tier} {}: native {:?} fold {:?}",
                n.time,
                ohlc(n),
                ohlc(f)
            );
        }
        widest = widest.max((n.volume - f.volume).abs());
        assert!(
            volume_slack.is_none_or(|slack| (n.volume - f.volume).abs() <= slack),
            "{provider:?} {symbol} {}: volume {} vs fold {}",
            n.time,
            n.volume,
            f.volume
        );
    }
    println!(
        "{provider:?} {symbol} {tier} {session:?}: {} native bars stored (first {}, last {}), {base} {} -> fold {}; OHLC differs on {differ}, widest volume gap {widest}; asked {asked:?}",
        history.rows.len(),
        history.rows.first().map_or(0, |b| b.time),
        history.rows.last().map_or(0, |b| b.time),
        finer.len(),
        folded.len(),
    );
}

fn tradestation() -> Arc<dyn HistoricalData> {
    use taji_tradestation::auth::{CLIENT_ID, CLIENT_SECRET, REFRESH_TOKEN, TokenStore};
    use taji_tradestation::hist::TsBars;
    use taji_tradestation::ratelimit::RateLimits;
    let get = |k: &str| zeroize::Zeroizing::new(std::env::var(k).expect(k));
    let login = taji_brokerage::egress::Egress::new().admit(taji_brokerage::egress::Grant {
        plugin: "tradestation",
        record: "tradestation",
        identity: &[CLIENT_ID, REFRESH_TOKEN],
        fields: vec![
            (CLIENT_ID, get("TRADESTATION_API_KEY")),
            (CLIENT_SECRET, get("TRADESTATION_API_SECRET")),
            (REFRESH_TOKEN, get("TRADESTATION_REFRESH_TOKEN")),
        ],
        hosts: taji_tradestation::HOSTS,
        reveal: &[],
    });
    let tokens = TokenStore::new(login, reqwest::Client::new());
    Arc::new(TsBars::new(
        "tier-native-live",
        tokens,
        Arc::new(RateLimits::new()),
    ))
}

fn massive() -> Arc<dyn HistoricalData> {
    let key = std::env::var("MASSIVE_API_KEY").expect("MASSIVE_API_KEY");
    let login = taji_brokerage::egress::Egress::new().admit(taji_brokerage::egress::Grant {
        plugin: "massive",
        record: "massive",
        identity: &["key"],
        fields: vec![("key", zeroize::Zeroizing::new(key))],
        hosts: &["api.massive.com"],
        reveal: &[],
    });
    Arc::new(taji_massive::MassiveClient::new(
        login,
        taji_massive::BASE_URL,
    ))
}

fn yahoo() -> Arc<dyn HistoricalData> {
    let data = std::env::temp_dir().join(format!("tier-native-live-{}", std::process::id()));
    let worker = taji_python::Worker::direct(&taji_python::dev_home(), &[], &data);
    let client = taji_yahoo::Client::new(worker.expect("a worker"));
    Arc::new(taji_yahoo::source::YahooBars(Arc::new(client)))
}

#[tokio::test]
#[ignore = "TradeStation key, secret and refresh token"]
async fn tradestation_thirty_minutes_are_stored_native() {
    let adapter = tradestation();
    for (item, window) in [
        (
            (InstrumentClass::Equity, "SPY"),
            (et(10, 29, 0), et(10, 31, 0)),
        ),
        (
            (InstrumentClass::Future, "ESZ26"),
            (et(10, 28, 18), et(10, 30, 17)),
        ),
    ] {
        check(
            adapter.clone(),
            taji_tradestation::provider(),
            item,
            Adjustment::SplitSpinoff,
            window,
            THIRTY,
            Some(Decimal::ZERO),
        )
        .await;
    }
}

#[tokio::test]
#[ignore = "Massive key"]
async fn massive_thirty_minutes_are_stored_native() {
    check(
        massive(),
        taji_massive::provider(),
        (InstrumentClass::Equity, "SPY"),
        Adjustment::Raw,
        (et(10, 29, 0), et(10, 31, 0)),
        THIRTY,
        // 30 minutes of fractional volumes, each rounded to a share by the adapter.
        Some(Decimal::from(15)),
    )
    .await;
}

#[tokio::test]
#[ignore = "reads Yahoo, no key"]
async fn yahoo_thirty_minutes_are_stored_native() {
    check(
        yahoo(),
        taji_yahoo::provider(),
        (InstrumentClass::Equity, "SPY"),
        Adjustment::Split,
        (et(10, 28, 0), et(10, 31, 0)),
        THIRTY,
        None,
    )
    .await;
}

/// A winter week (EST) and a summer one (EDT), Monday to Friday: a 4h grid
/// counted from midnight UTC shows as the session's own in one of them only.
fn weeks() -> [(i64, i64); 2] {
    [(et(1, 12, 0), et(1, 17, 0)), (et(10, 26, 0), et(10, 31, 0))]
}

/// `adapter`'s SPY in `session` at each of `tiers`, over each of [`weeks`],
/// `pause` seconds between the weeks.
async fn hours_native(
    adapter: Arc<dyn HistoricalData>,
    provider: ProviderId,
    (adjustment, session): (Adjustment, EquitySession),
    tiers: &[Timeframe],
    pause: u64,
) {
    for (n, window) in weeks().into_iter().enumerate() {
        if n > 0 {
            tokio::time::sleep(std::time::Duration::from_secs(pause)).await;
        }
        for &tier in tiers {
            check(
                adapter.clone(),
                provider,
                (InstrumentClass::Equity, "SPY"),
                adjustment,
                window,
                hours(tier, session),
                None,
            )
            .await;
        }
    }
}

const BOTH: [Timeframe; 2] = [Timeframe::OneHour, Timeframe::FourHour];

#[tokio::test]
#[ignore = "Alpaca key and secret"]
async fn alpaca_extended_hours_are_stored_native() {
    let key = std::env::var("ALPACA_API_KEY").expect("ALPACA_API_KEY");
    let secret = std::env::var("ALPACA_API_SECRET").expect("ALPACA_API_SECRET");
    let login = taji_brokerage::egress::Egress::new().admit(taji_brokerage::egress::Grant {
        plugin: "alpaca",
        record: "alpaca",
        identity: &["key"],
        fields: vec![
            ("key", zeroize::Zeroizing::new(key)),
            ("secret", zeroize::Zeroizing::new(secret)),
        ],
        hosts: &[
            "data.alpaca.markets",
            "stream.data.alpaca.markets",
            "paper-api.alpaca.markets",
        ],
        reveal: &[],
    });
    let adapter: Arc<dyn HistoricalData> = Arc::new(taji_alpaca::AlpacaClient::new(
        login,
        taji_alpaca::PAPER_TRADING_URL,
        Arc::new(taji_alpaca::ratelimit::RateLimits::new()),
    ));
    let read = (Adjustment::SplitSpinoff, EquitySession::Extended);
    // Its `4Hour` counts from midnight UTC, off the session in winter: 4h folds from 1h.
    let tiers = [Timeframe::OneHour];
    hours_native(adapter, taji_alpaca::provider(), read, &tiers, 0).await;
}

#[tokio::test]
#[ignore = "TradeStation key, secret and refresh token"]
async fn tradestation_regular_and_extended_hours_are_stored_native() {
    let adapter = tradestation();
    for session in [EquitySession::Regular, EquitySession::Extended] {
        let (provider, read) = (
            taji_tradestation::provider(),
            (Adjustment::SplitSpinoff, session),
        );
        hours_native(adapter.clone(), provider, read, &BOTH, 0).await;
    }
}

#[tokio::test]
#[ignore = "reads Yahoo, no key"]
async fn yahoo_regular_hours_are_stored_native() {
    let read = (Adjustment::Split, EquitySession::Regular);
    let hour = &[Timeframe::OneHour];
    hours_native(yahoo(), taji_yahoo::provider(), read, hour, 0).await;
}

#[tokio::test]
#[ignore = "Massive key"]
async fn massive_extended_hours_are_stored_native() {
    let read = (Adjustment::Raw, EquitySession::Extended);
    // Four requests a week against the free tier's five a minute.
    hours_native(massive(), taji_massive::provider(), read, &BOTH, 61).await;
}
