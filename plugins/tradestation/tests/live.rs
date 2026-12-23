//! Market-data reads against the live host, no kernel. Run from the repo root:
//! `cargo test -p taji-tradestation --test live -- --ignored --test-threads=1 [filter]`.
//! The sign-in comes from `common::from_env` and is never printed; without it a test prints SKIP.

mod common;

use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use taji_tradestation::auth::TokenStore;
use taji_tradestation::http::TsClient;
use taji_tradestation::quotes::{
    MAX_QUOTE_SNAPSHOT_SYMBOLS, SpreadGreeksRequest, SpreadLeg, SpreadLegDirection, SpreadLegs,
    decode_quotes_response, decode_spread_quote, expirations_url, quotes_url, spread_stream_url,
    strikes_url,
};
use taji_tradestation::ratelimit::RateLimits;
use taji_tradestation::stream::FrameReader;

fn client() -> TsClient {
    let login = common::from_env(None).expect("TRADESTATION_API_KEY/_SECRET/_REFRESH_TOKEN");
    TsClient::new(
        "taji-tradestation-live",
        TokenStore::new(login, reqwest::Client::new()),
        Arc::new(RateLimits::new()),
    )
}

/// AAPL's first listed expiration and its single-leg strikes.
async fn aapl_strikes(client: &TsClient) -> (jiff::civil::Date, Vec<String>) {
    let expirations = client.get_json(&expirations_url("AAPL")).await.unwrap();
    let expiry: jiff::civil::Date = expirations["Expirations"][0]["Date"].as_str().unwrap()[..10]
        .parse()
        .unwrap();
    let strikes = client
        .get_json(&strikes_url("AAPL", Some(expiry)))
        .await
        .unwrap();
    let strikes = strikes["Strikes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|s| s[0].as_str().map(str::to_string))
        .collect();
    (expiry, strikes)
}

fn symbol(expiry: jiff::civil::Date, strike: &str) -> String {
    format!("AAPL {}C{strike}", expiry.strftime("%y%m%d"))
}

#[tokio::test]
#[ignore = "TradeStation key, secret and refresh token"]
async fn single_leg_spread_stream_carries_greeks() {
    if common::unkeyed("live", "single_leg_spread_stream_carries_greeks", &[]) {
        return;
    }
    let client = client();
    let (expiry, strikes) = aapl_strikes(&client).await;
    let leg = symbol(expiry, &strikes[strikes.len() / 2]);
    let legs = SpreadLegs::new(vec![
        SpreadLeg::new(SpreadLegDirection::Long, &leg).unwrap(),
    ])
    .unwrap();
    let url = spread_stream_url(&legs, SpreadGreeksRequest::Enabled);
    let mut resp = client.get_stream(&url).await.unwrap();
    let mut reader = FrameReader::new();
    let frame: Value = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let bytes = resp
                .chunk()
                .await
                .unwrap()
                .expect("the stream ended unanswered");
            for frame in reader.push(&bytes).unwrap() {
                let v = frame.into_data().unwrap();
                if v.get("Heartbeat").is_none() && v.get("StreamStatus").is_none() {
                    return v;
                }
            }
        }
    })
    .await
    .expect("no frame in 10 s");
    println!("{leg}: {frame}");
    let quote = decode_spread_quote(&frame).unwrap();
    quote.verify_echo(&legs).unwrap();
    assert!(quote.greeks.is_some(), "the frame carries no greeks");
    assert!(
        frame["StandardDeviation"].is_string(),
        "the frame carries no StandardDeviation"
    );
    for k in taji_tradestation::quotes::SPREAD_PROBABILITY_FIELDS {
        assert!(frame.get(*k).is_some(), "the frame carries no {k}");
    }
}

#[tokio::test]
#[ignore = "TradeStation key, secret and refresh token"]
async fn a_fractional_strike_quotes_spelled_with_its_decimal() {
    if common::unkeyed(
        "live",
        "a_fractional_strike_quotes_spelled_with_its_decimal",
        &[],
    ) {
        return;
    }
    let client = client();
    let (expiry, strikes) = aapl_strikes(&client).await;
    let strike = strikes
        .iter()
        .find(|s| s.contains('.'))
        .expect("no fractional strike listed on the first expiration");
    let leg = symbol(expiry, strike);
    let body = client
        .get_json(&quotes_url(std::slice::from_ref(&leg)).unwrap())
        .await
        .unwrap();
    println!("{leg}: {body}");
    let batch = decode_quotes_response(&body).unwrap();
    assert!(batch.refused.is_empty(), "refused: {:?}", batch.refused);
    assert_eq!(batch.resolved[0].symbol, leg);
}

const BASKET: [&str; 150] = [
    "AAPL", "MSFT", "NVDA", "AMZN", "GOOGL", "GOOG", "META", "TSLA", "AVGO", "SPY", "JPM", "LLY",
    "V", "UNH", "XOM", "MA", "JNJ", "PG", "HD", "COST", "ABBV", "MRK", "CVX", "KO", "PEP", "WMT",
    "BAC", "ADBE", "CRM", "NFLX", "TMO", "ORCL", "AMD", "ACN", "MCD", "CSCO", "ABT", "LIN", "DHR",
    "WFC", "DIS", "TXN", "INTU", "VZ", "PM", "IBM", "CAT", "QCOM", "AMGN", "NEE", "CMCSA", "PFE",
    "UNP", "GE", "SPGI", "LOW", "RTX", "HON", "AMAT", "T", "BKNG", "COP", "ISRG", "NKE", "ELV",
    "PLD", "SBUX", "MS", "GS", "BLK", "MDT", "DE", "SYK", "LMT", "TJX", "ADP", "GILD", "VRTX",
    "QQQ", "ADI", "CB", "CI", "MDLZ", "REGN", "C", "SCHW", "AMT", "LRCX", "MO", "SO", "BMY", "ZTS",
    "PGR", "DUK", "BSX", "ETN", "SLB", "EOG", "IWM", "CME", "MU", "PANW", "BDX", "ITW", "NOC",
    "SHW", "APD", "CL", "CSX", "USB", "WM", "ICE", "MCO", "HUM", "KLAC", "EQIX", "AON", "PNC",
    "TGT", "FCX", "ORLY", "MPC", "SNPS", "CDNS", "PSX", "GD", "EMR", "NSC", "MAR", "APH", "ROP",
    "HCA", "MSI", "PH", "AJG", "TT", "ECL", "CTAS", "CMG", "TDG", "ADSK", "AZO", "MCHP", "KMB",
    "AIG", "AFL", "WELL", "TRV", "SRE", "PCAR",
];

/// `quotes/` for 150 symbols in its batches, the read `Hub::fetch` makes of a
/// basket: nearly every symbol carries a trade (`Last`) or a session (`Close`).
#[tokio::test]
#[ignore = "TradeStation key, secret and refresh token"]
async fn a_basket_is_answered_in_its_batches() {
    if common::unkeyed("live", "a_basket_is_answered_in_its_batches", &[]) {
        return;
    }
    let client = client();
    let symbols: Vec<String> = BASKET.iter().map(|s| (*s).to_string()).collect();
    let mut rows = 0;
    for batch in symbols.chunks(MAX_QUOTE_SNAPSHOT_SYMBOLS) {
        let body = client.get_json(&quotes_url(batch).unwrap()).await.unwrap();
        let decoded = decode_quotes_response(&body).unwrap();
        println!(
            "{} symbols: {} resolved, refused {:?}",
            batch.len(),
            decoded.resolved.len(),
            decoded.refused
        );
        rows += body["Quotes"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|q| q["Last"].is_string() || q["Close"].is_string())
            .count();
    }
    assert!(rows >= 140, "{rows} of 150 carry a trade or a session");
}

/// The v2 symbol lists are undocumented on a deprecated generation: a 404 or
/// 410 on the catalog means TradeStation retired them, and `get/search`'s
/// `members` and `lists` with them.
#[tokio::test]
#[ignore = "TradeStation key, secret and refresh token"]
async fn the_symbol_lists_still_answer() {
    if common::unkeyed("live", "the_symbol_lists_still_answer", &[]) {
        return;
    }
    use taji_tradestation::error::TsError;
    use taji_tradestation::v2::{symbollist_members_url, symbollists_url};
    let client = client();
    let lists = match client.get_json(&symbollists_url(client.base())).await {
        Err(TsError::Api { status, message }) if matches!(status, 404 | 410) => {
            panic!("v2 symbollists retired ({status} {message}): drop get/search members and lists")
        }
        answer => answer.unwrap(),
    };
    let lists = lists.as_array().expect("an array of lists");
    assert!(lists.iter().any(|list| list["ID"] == "SP500"), "{lists:?}");
    let members = client
        .get_json(&symbollist_members_url(client.base(), "SP500"))
        .await
        .unwrap();
    let members = members.as_array().expect("an array of members");
    assert!(members.len() > 400, "{} SP500 members", members.len());
    assert!(members.iter().all(|m| m["Name"].is_string()), "{members:?}");
}

/// A pair's and a future option's daily bars decode, an EST month included
/// (the stamp is 16:59 ET all year; 17:00 ET for the option).
#[tokio::test]
#[ignore = "TradeStation key, secret and refresh token"]
async fn pair_and_future_option_daily_reads_decode() {
    if common::unkeyed("live", "pair_and_future_option_daily_reads_decode", &[]) {
        return;
    }
    use taji_brokerage::{HistoricalData, Subject};
    use taji_tradestation::hist::TsBars;
    use taji_types::Timeframe;

    let login = common::from_env(None).expect("TRADESTATION_API_KEY/_SECRET/_REFRESH_TOKEN");
    let bars = TsBars::new(
        "taji-tradestation-live",
        TokenStore::new(login, reqwest::Client::new()),
        Arc::new(RateLimits::new()),
    );
    let day = |y, m, d| {
        chrono::NaiveDate::from_ymd_opt(y, m, d)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp()
    };
    for (item, from, to, min) in [
        ("forex:EUR/USD", day(2026, 1, 1), day(2026, 2, 1), 20),
        ("crypto:BTC/USD", day(2026, 1, 1), day(2026, 2, 1), 20),
        ("forex:EUR/USD", day(2026, 7, 1), day(2026, 8, 1), 20),
        (
            "future_option:ESZ26 C7600",
            day(2026, 9, 1),
            day(2026, 10, 1),
            15,
        ),
    ] {
        let subject: Subject = item.parse().unwrap();
        let rows = bars
            .get_bars(&subject, Timeframe::Daily, from, to)
            .await
            .unwrap_or_else(|e| panic!("{item}: {e}"));
        assert!(rows.len() >= min, "{item}: {} bars", rows.len());
        println!(
            "{item}: {} bars, {} .. {}, first close {}",
            rows.len(),
            rows[0].time,
            rows[rows.len() - 1].time,
            rows[0].close
        );
        assert!(rows.iter().all(|r| (from..to).contains(&r.time)), "{item}");
    }
}

/// Each class's `PreviousClose` is one of its last daily closes, at any hour; which one is printed.
#[tokio::test]
#[ignore = "TradeStation key, secret and refresh token"]
async fn a_quotes_day_stands_on_a_daily_close() {
    use rust_decimal::Decimal;
    use taji_brokerage::{HistoricalData, InstrumentClass, Subject};
    use taji_types::Timeframe;
    if common::unkeyed("live", "a_quotes_day_stands_on_a_daily_close", &[]) {
        return;
    }
    let (client, bars) = (client(), hour_bars());
    let now = taji_plugin::clock::now().as_second();
    for (item, spelled, class) in [
        ("equity:AAPL", "AAPL", InstrumentClass::Equity),
        ("index:$SPX", "$SPX.X", InstrumentClass::Index),
        ("index:$VIX", "$VIX.X", InstrumentClass::Index),
        ("forex:EUR/USD", "EURUSD", InstrumentClass::Forex),
        ("crypto:BTC/USD", "BTCUSD", InstrumentClass::Crypto),
    ] {
        let url = quotes_url(&[spelled.to_string()]).unwrap();
        let body = client.get_json(&url).await.unwrap();
        let (quote, trade) =
            taji_tradestation::source::quote_ticks(item, class, &body["Quotes"][0], 0);
        let day = quote.and_then(|q| q.day);
        let subject: Subject = item.parse().unwrap();
        let rows = bars
            .get_bars(&subject, Timeframe::Daily, now - 9 * 86_400, now)
            .await
            .unwrap_or_else(|e| panic!("{item}: {e}"));
        let closes: Vec<_> = rows
            .iter()
            .rev()
            .take(4)
            .map(|r| (r.time, r.close))
            .collect();
        println!(
            "{item}: last {:?}, day {day:?}, closes {closes:?}",
            trade.map(|t| t.price)
        );
        let base = (day.and_then(|day| day.prev_close))
            .unwrap_or_else(|| panic!("{item} states no previous close"));
        // Its quote carries more decimals than its bars.
        assert!(
            closes
                .iter()
                .any(|(_, c)| (c - base).abs() * Decimal::from(100_000) <= base),
            "{item}: {base} is no daily close"
        );
    }
}

/// 2026-10-29 00:00 ET to 2026-10-31 00:00 ET: two Thursday-Friday sessions.
fn two_days() -> (i64, i64) {
    let at = |day| {
        jiff::civil::date(2026, 10, day)
            .at(0, 0, 0, 0)
            .in_tz("America/New_York")
            .unwrap()
            .timestamp()
            .as_second()
    };
    (at(29), at(31))
}

fn hour_bars() -> taji_tradestation::hist::TsBars {
    let secret = |name| taji_live::env::secret(name).unwrap_or_else(|| panic!("{name} is not set"));
    let login = common::login(
        secret("TRADESTATION_API_KEY"),
        secret("TRADESTATION_API_SECRET"),
        secret("TRADESTATION_REFRESH_TOKEN"),
        None,
    );
    taji_tradestation::hist::TsBars::new(
        "taji-tradestation-live",
        TokenStore::new(login, reqwest::Client::new()),
        Arc::new(RateLimits::new()),
    )
}

/// `item` at 1h and 4h under `session`: their start sets in New York equal
/// the hub's (`engine/crates/taji-trading/src/hub/tests/session_starts.rs`).
async fn hour_starts(
    (class, item): (&str, &str),
    session: taji_brokerage::EquitySession,
    (one, four): (&[&str], &[&str]),
) {
    use taji_brokerage::{HistoricalData, Subject};
    use taji_types::{Adjustment, Timeframe};

    let bars = hour_bars();
    let subject: Subject = item.parse().unwrap();
    let (from, to) = two_days();
    for (timeframe, expected) in [(Timeframe::OneHour, one), (Timeframe::FourHour, four)] {
        let rows = bars
            .get_bars_session(
                &subject,
                timeframe,
                from,
                to,
                Adjustment::SplitSpinoff,
                session,
            )
            .await
            .unwrap_or_else(|e| panic!("{item} {timeframe:?}: {e}"));
        assert!(rows.windows(2).all(|w| w[0].time < w[1].time));
        taji_live::assert_starts(
            &format!("tradestation {item} {session:?} {timeframe:?}"),
            // The extended session is 04:00-20:00 ET.
            rows.iter().map(|r| r.time).filter(|t| {
                session != taji_brokerage::EquitySession::Extended || {
                    let hour = jiff::Timestamp::from_second(*t)
                        .unwrap()
                        .in_tz("America/New_York")
                        .unwrap()
                        .hour();
                    (4..20).contains(&hour)
                }
            }),
            "America/New_York",
            expected,
        );
    }
    taji_live::cell(
        "tradestation",
        class,
        &format!("bars_hours_{session:?}"),
        "PASS",
    );
}

const CLOCK_24: [&str; 24] = [
    "00:00", "01:00", "02:00", "03:00", "04:00", "05:00", "06:00", "07:00", "08:00", "09:00",
    "10:00", "11:00", "12:00", "13:00", "14:00", "15:00", "16:00", "17:00", "18:00", "19:00",
    "20:00", "21:00", "22:00", "23:00",
];

/// SPY under `Default`: 09:30 to 15:30, and 09:30 and 13:30, the last bar of
/// each cut short by the close but started on the grid.
#[tokio::test]
#[ignore = "TradeStation key, secret and refresh token"]
async fn equity_regular_1h_4h() {
    if common::unkeyed("live", "equity_regular_1h_4h", &[]) {
        return;
    }
    hour_starts(
        ("equity", "equity:SPY"),
        taji_brokerage::EquitySession::Regular,
        (
            &[
                "09:30", "10:30", "11:30", "12:30", "13:30", "14:30", "15:30",
            ],
            &["09:30", "13:30"],
        ),
    )
    .await;
}

/// ES under the default template: Globex opens at 18:00 ET and halts 17:00.
#[tokio::test]
#[ignore = "TradeStation key, secret and refresh token"]
async fn future_1h_4h() {
    if common::unkeyed("live", "future_1h_4h", &[]) {
        return;
    }
    let halted: Vec<&str> = CLOCK_24.into_iter().filter(|h| *h != "17:00").collect();
    hour_starts(
        ("future", "future:ESZ26"),
        taji_brokerage::EquitySession::Regular,
        (
            &halted,
            &["02:00", "06:00", "10:00", "14:00", "18:00", "22:00"],
        ),
    )
    .await;
}

/// SPY under `USEQ24Hour` (04:00-20:00 ET, no overnight): clock hours 04:00
/// to 19:00 with no 09:30 break, and 04:00, 08:00, 12:00, 16:00.
#[tokio::test]
#[ignore = "TradeStation key, secret and refresh token"]
async fn equity_extended_1h_4h() {
    if common::unkeyed("live", "equity_extended_1h_4h", &[]) {
        return;
    }
    hour_starts(
        ("equity", "equity:SPY"),
        taji_brokerage::EquitySession::Extended,
        (&CLOCK_24[4..20], &["04:00", "08:00", "12:00", "16:00"]),
    )
    .await;
}

/// `USEQ24Hour` carries no overnight bar, so the 24-hour session's hours fold
/// from 30m and the adapter refuses them.
#[tokio::test]
#[ignore = "TradeStation key, secret and refresh token"]
async fn equity_24h_1h_4h_refuse() {
    if common::unkeyed("live", "equity_24h_1h_4h_refuse", &[]) {
        return;
    }
    use taji_brokerage::HistoricalData;
    let bars = hour_bars();
    let (from, to) = two_days();
    for timeframe in [
        taji_types::Timeframe::OneHour,
        taji_types::Timeframe::FourHour,
    ] {
        let refused = bars
            .get_bars_session(
                &"equity:SPY".parse().unwrap(),
                timeframe,
                from,
                to,
                taji_types::Adjustment::SplitSpinoff,
                taji_brokerage::EquitySession::H24,
            )
            .await;
        assert!(refused.is_err(), "{timeframe:?}");
    }
}

/// 2026-11-02 00:00 ET to 2026-11-07 00:00 ET: one full Monday-Friday week.
fn full_week() -> (i64, i64) {
    let at = |day| {
        jiff::civil::date(2026, 11, day)
            .at(0, 0, 0, 0)
            .in_tz("America/New_York")
            .unwrap()
            .timestamp()
            .as_second()
    };
    (at(2), at(7))
}

/// One TIER line per cell: the adapter's own `get_bars_session` at the native
/// tier, the bars' start minutes in New York, and whether each is on Taji's
/// grid (`substrate/taji-types/src/boundary.rs`): an hour tier counts from
/// its class's open (option and index 09:30 ET, a future 18:00 ET, spot
/// crypto and forex 00:00Z), a 5m or 30m bar from any whole 5 or 30 minutes.
#[tokio::test]
#[ignore = "TradeStation key, secret and refresh token"]
async fn native_tiers_on_tajis_grid() {
    if common::unkeyed("live", "native_tiers_on_tajis_grid", &[]) {
        return;
    }
    use taji_brokerage::{EquitySession, HistoricalData, Subject};
    use taji_types::{Adjustment, Timeframe};

    let bars = Arc::new(hour_bars());
    let (from, to) = full_week();
    // Spawned, so the crate's debug-build drift assertion on an off-grid bar
    // is a refusal line, not the end of the run.
    let read = |item: String, timeframe| {
        let bars = Arc::clone(&bars);
        async move {
            tokio::spawn(async move {
                let subject: Subject = item.parse().unwrap();
                bars.get_bars_session(
                    &subject,
                    timeframe,
                    from,
                    to,
                    Adjustment::SplitSpinoff,
                    EquitySession::Regular,
                )
                .await
            })
            .await
        }
    };

    // SPY options near the money, on the first weekly expiry listed all week.
    let client = client();
    let spot = read("equity:SPY".into(), Timeframe::ThirtyMinute)
        .await
        .unwrap()
        .unwrap()
        .last()
        .expect("SPY has no 30m bar in the week")
        .close;
    let expirations = client.get_json(&expirations_url("SPY")).await.unwrap();
    let expiry = expirations["Expirations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            e["Date"].as_str().unwrap()[..10]
                .parse::<jiff::civil::Date>()
                .unwrap()
        })
        .find(|d| *d >= jiff::civil::date(2026, 11, 13))
        .expect("no SPY expiry from 2026-11-13");
    let strikes = client
        .get_json(&strikes_url("SPY", Some(expiry)))
        .await
        .unwrap();
    let strike = strikes["Strikes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|s| s[0].as_str())
        .min_by_key(|s| {
            let k: rust_decimal::Decimal = s.parse().unwrap();
            (k - spot).abs()
        })
        .unwrap()
        .to_string();
    let option = format!("option:SPY {}C{strike}", expiry.strftime("%y%m%d"));

    let cells: [(&str, String, &[Timeframe]); 5] = [
        ("index", "index:$SPX.X".into(), &HOURS),
        ("option", option, &HOURS),
        ("crypto", "crypto:BTC/USD".into(), &HOURS),
        ("forex", "forex:EUR/USD".into(), &HOURS),
        (
            "future_option",
            "future_option:ESZ26 C7600".into(),
            &[Timeframe::FiveMinute, Timeframe::ThirtyMinute],
        ),
    ];
    const HOURS: [Timeframe; 4] = [
        Timeframe::FiveMinute,
        Timeframe::ThirtyMinute,
        Timeframe::OneHour,
        Timeframe::FourHour,
    ];
    for (class, item, tiers) in cells {
        for &timeframe in tiers {
            let period = match timeframe {
                Timeframe::FiveMinute => 5,
                Timeframe::ThirtyMinute => 30,
                Timeframe::OneHour => 60,
                _ => 240,
            };
            let tier = format!("{timeframe:?}");
            let line = match read(item.clone(), timeframe).await {
                Err(panic) => format!("TIER {class} {item} {tier} Regular refusal={panic}"),
                Ok(Err(e)) => format!("TIER {class} {item} {tier} Regular refusal={e}"),
                Ok(Ok(rows)) => {
                    let ny = |t: i64| {
                        jiff::Timestamp::from_second(t)
                            .unwrap()
                            .in_tz("America/New_York")
                            .unwrap()
                    };
                    let minute = |t: i64| i64::from(ny(t).hour()) * 60 + i64::from(ny(t).minute());
                    // Minutes the class's day opens at, in the zone its grid counts in.
                    let on_grid = |t: i64| match (timeframe, class) {
                        (Timeframe::FiveMinute | Timeframe::ThirtyMinute, _) => {
                            minute(t) % period == 0
                        }
                        (_, "crypto" | "forex") => (t / 60) % period == 0,
                        _ => (minute(t) - 570).rem_euclid(period) == 0,
                    };
                    let mut starts: Vec<i64> = rows.iter().map(|r| minute(r.time)).collect();
                    starts.sort_unstable();
                    starts.dedup();
                    let starts: Vec<String> = starts
                        .iter()
                        .take(6)
                        .map(|m| format!("{:02}:{:02}", m / 60, m % 60))
                        .collect();
                    format!(
                        "TIER {class} {item} {tier} Regular rows={} first={} starts={} grid={} dup={}",
                        rows.len(),
                        rows.first().map_or("-".into(), |r| ny(r.time).to_string()),
                        starts.join(","),
                        if rows.iter().all(|r| on_grid(r.time)) {
                            "on"
                        } else {
                            "off"
                        },
                        rows.windows(2).filter(|w| w[0].time == w[1].time).count(),
                    )
                }
            };
            taji_live::note(&line);
        }
    }
}

/// A seeded access token the vendor never issued is refused for real, and the 401
/// retry refreshes and still answers: the retry loop's model of a 401 against the host.
#[tokio::test]
#[ignore = "TradeStation key, secret and refresh token"]
async fn a_corrupted_access_token_recovers_via_refresh_and_the_call_still_succeeds() {
    if common::unkeyed(
        "live",
        "a_corrupted_access_token_recovers_via_refresh_and_the_call_still_succeeds",
        &[],
    ) {
        return;
    }
    let login = common::from_env(Some("w0-deliberately-invalid-access-token")).unwrap();
    let mut tokens = TokenStore::new(login, reqwest::Client::new());
    // Plenty of life, so the SERVER and not the local clock rejects it.
    tokens.seed_for_test(Duration::from_secs(1200));
    let client = TsClient::new(
        "taji-tradestation-live",
        tokens,
        Arc::new(RateLimits::new()),
    );
    let batch = taji_tradestation::symbols::get_symbol_details(&client, &["AAPL".to_string()])
        .await
        .expect("the seeded 401 should refresh and the re-sent request go through");
    assert!(!batch.resolved.is_empty(), "AAPL should resolve");
}

/// MNQZ26's `marketdepth/aggregates` on SIM: the first book frame carries
/// levels of `Price`, `TotalSize`, `TotalOrderCount` and `LatestTime`, best
/// price first (bids falling, asks rising). Futures trade nearly around the clock.
#[tokio::test]
#[ignore = "TradeStation key, secret and refresh token"]
async fn a_futures_book_streams_aggregated_levels() {
    if common::unkeyed("live", "a_futures_book_streams_aggregated_levels", &[]) {
        return;
    }
    let login = common::from_env(None).expect("TRADESTATION_API_KEY/_SECRET/_REFRESH_TOKEN");
    let client = TsClient::with_http_and_env(
        "taji-tradestation-live",
        taji_tradestation::Env::Sim,
        reqwest::Client::new(),
        TokenStore::new(login, reqwest::Client::new()),
        Arc::new(RateLimits::new()),
    );
    let url = taji_tradestation::quotes::depth_stream_url("MNQZ26")
        .replace(taji_tradestation::API_BASE, taji_tradestation::SIM_API_BASE);
    let mut resp = client.get_stream(&url).await.unwrap();
    let mut reader = FrameReader::new();
    let frame: Value = tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let bytes = resp
                .chunk()
                .await
                .unwrap()
                .expect("the stream ended unanswered");
            for frame in reader.push(&bytes).unwrap() {
                let v = frame.into_data().unwrap();
                if v["Bids"].is_array() && v["Asks"].is_array() {
                    return v;
                }
            }
        }
    })
    .await
    .expect("no book in 15 s");
    for (side, rising) in [("Bids", false), ("Asks", true)] {
        let levels = frame[side].as_array().unwrap();
        assert!(!levels.is_empty(), "{side} is empty");
        let prices: Vec<f64> = levels
            .iter()
            .map(|l| l["Price"].as_str().unwrap().parse().unwrap())
            .collect();
        println!("{side}: {} levels, best {}", levels.len(), prices[0]);
        assert!(
            prices.windows(2).all(|w| (w[0] < w[1]) == rising),
            "{side} not best first: {prices:?}"
        );
        for l in levels {
            for k in ["TotalSize", "LatestTime"] {
                assert!(l[k].is_string(), "{side} level lacks {k}: {l}");
            }
            assert!(l["TotalOrderCount"].is_i64(), "{l}");
            l["LatestTime"]
                .as_str()
                .unwrap()
                .parse::<jiff::Timestamp>()
                .unwrap();
        }
    }
}

/// A SIM account holding a multi-leg position reads it as one custom group of two or more
/// members, in the shape of `tests/fixtures/positiongroups/`.
#[tokio::test]
#[ignore = "TradeStation key, secret and refresh token; a SIM account holding a spread"]
async fn position_groups() {
    use taji_plugin::vendor::brokerage::VenueReads;
    use taji_tradestation::venue_reads::TsVenueReads;

    if common::unkeyed("live", "position_groups", &[]) {
        return;
    }
    let login = common::from_env(None).expect("TRADESTATION_API_KEY/_SECRET/_REFRESH_TOKEN");
    let tokens = || TokenStore::new(login.clone(), reqwest::Client::new());
    let sim = TsClient::with_http_and_env(
        "taji-tradestation-live",
        taji_tradestation::Env::Sim,
        reqwest::Client::new(),
        tokens(),
        Arc::new(RateLimits::new()),
    );
    let listing = sim
        .get_json(&sim.v3_url("brokerage/accounts"))
        .await
        .unwrap();
    let mut spreads = 0;
    for account in listing["Accounts"].as_array().unwrap() {
        let id = account["AccountID"].as_str().unwrap();
        let reads = TsVenueReads::new(
            "taji-tradestation-live",
            taji_tradestation::Env::Sim,
            tokens(),
            Arc::new(RateLimits::new()),
            id,
            id,
        );
        let Ok(Some(groups)) = reads.groups(id).await else {
            continue;
        };
        spreads += groups.iter().filter(|g| g.members.len() >= 2).count();
    }
    assert!(spreads >= 1, "no SIM account holds a group of two or more");
}

/// On the SIM margin account holding a two-leg option group, split a group of two or more into
/// singles and merge them back, or else update a group of one to two; either way the account ends
/// holding one group of those two instruments. Prints quantities, never an id.
#[tokio::test]
#[ignore = "TradeStation key, secret and refresh token; a SIM margin account holding a spread"]
async fn position_group_writes() {
    use rust_decimal::Decimal;
    use taji_plugin::vendor::brokerage::{
        ExecutionOps, GroupEdit, Member, Membership, Regroup, VenueReads,
    };
    use taji_tradestation::equity_broker::TsEquityBroker;
    use taji_tradestation::venue_reads::TsVenueReads;

    if common::unkeyed("live", "position_group_writes", &[]) {
        return;
    }
    let login = common::from_env(None).expect("TRADESTATION_API_KEY/_SECRET/_REFRESH_TOKEN");
    let tokens = || TokenStore::new(login.clone(), reqwest::Client::new());
    let env = taji_tradestation::Env::Sim;
    let sim = TsClient::with_http_and_env(
        "taji-tradestation-live",
        env,
        reqwest::Client::new(),
        tokens(),
        Arc::new(RateLimits::new()),
    );
    let listing = sim
        .get_json(&sim.v3_url("brokerage/accounts"))
        .await
        .unwrap();
    let is_vertical = |g: &Membership| {
        g.members.len() == 2
            && g.members.iter().any(|m| m.qty.is_sign_positive())
            && g.members.iter().any(|m| m.qty.is_sign_negative())
            && g.members.iter().all(|m| m.instrument_id.contains(' '))
    };
    let mut found = None;
    for account in listing["Accounts"].as_array().unwrap() {
        if account["AccountType"] != "Margin" {
            continue;
        }
        let id = account["AccountID"].as_str().unwrap();
        let reads = TsVenueReads::new(
            "taji-tradestation-live",
            env,
            tokens(),
            Arc::new(RateLimits::new()),
            id,
            id,
        );
        if let Ok(Some(groups)) = reads.groups(id).await
            && let Some(g) = groups.into_iter().find(is_vertical)
        {
            found = Some((id.to_string(), reads, g));
            break;
        }
    }
    let (id, reads, group) = found.expect("no SIM margin account holds a two-leg option group");
    let broker = TsEquityBroker::new(
        "taji-tradestation-live",
        env,
        tokens(),
        Arc::new(RateLimits::new()),
        id.as_str(),
        id.as_str(),
    )
    .unwrap();
    let legs = |g: &Membership| {
        g.members
            .iter()
            .map(|m| m.instrument_id.clone())
            .collect::<Vec<_>>()
    };
    let verticals = || async {
        // Each change shows at the next dial.
        tokio::time::sleep(Duration::from_secs(3)).await;
        let held = reads.groups(&id).await.unwrap().unwrap();
        held.into_iter()
            .filter(|g| is_vertical(g) && legs(g) == legs(&group))
            .collect::<Vec<_>>()
    };
    let of = |k: i64| -> Vec<Member> {
        group
            .members
            .iter()
            .map(|m| Member {
                instrument_id: m.instrument_id.clone(),
                qty: Decimal::from(if m.qty.is_sign_negative() { -k } else { k }),
            })
            .collect()
    };
    let send = |edit: GroupEdit| {
        let req = Regroup {
            account: id.clone(),
            edit,
        };
        let broker = &broker;
        async move { broker.regroup("t", &req).await.unwrap() }
    };
    let held = group.members[0]
        .qty
        .abs()
        .to_string()
        .parse::<i64>()
        .unwrap();
    println!("the vertical group holds {held}");
    if held >= 2 {
        let ids = send(GroupEdit::Split {
            id: group.id.clone(),
            parts: vec![of(held - 1), of(1)],
        })
        .await;
        assert_eq!(ids.len(), 2, "the split answers two groups");
        let after = verticals().await;
        println!("after the split: {} groups", after.len());
        assert_eq!(after.len(), 2);
        let merged = send(GroupEdit::Merge { ids }).await;
        assert_eq!(merged.len(), 1, "the merge answers one group");
    } else {
        let ids = send(GroupEdit::Update {
            id: group.id.clone(),
            members: of(2),
        })
        .await;
        assert_eq!(
            ids,
            std::slice::from_ref(&group.id),
            "an update keeps its id"
        );
    }
    let end = verticals().await;
    println!(
        "the end: {} group of {:?}",
        end.len(),
        end.first().map(|g| g.members[0].qty.abs().to_string())
    );
    assert_eq!(end.len(), 1, "the account ends holding one group");
}
