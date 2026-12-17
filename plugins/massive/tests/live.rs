//! Massive's bars live suite (the contract: `taji-live`'s header), against the
//! user's own key on `api.massive.com`: `cargo test -p taji-massive --test
//! live -- --ignored --test-threads=1 [filter]`. Without
//! `MASSIVE_API_KEY` a test prints SKIP. Reads only; each bars test is paced under
//! Basic's 5 a minute, the `option_flow` one is not (it needs Advanced).

use std::time::Duration;

use taji_brokerage::egress::{Egress, Grant};
use taji_brokerage::{BrokerageError, EquitySession, HistoricalData, Subject};
use taji_massive::{BASE_URL, MassiveClient};
use taji_types::{Adjustment, Timeframe};
use zeroize::Zeroizing;

/// 2026-10-29 14:30 UTC, a Thursday session hour for every class below.
const FROM: i64 = 1_793_284_200;
const DAY: i64 = 86_400;

/// A client over `key`, admitted as the kernel admits a linked one.
fn client(key: String) -> MassiveClient {
    let login = Egress::new().admit(Grant {
        plugin: "massive",
        record: "massive",
        identity: &["key"],
        fields: vec![("key", Zeroizing::new(key))],
        hosts: &["api.massive.com"],
        reveal: &[],
    });
    MassiveClient::new(login, BASE_URL)
}

/// Pace one test under 5 requests a minute, then read `item` at `timeframe`
/// over `[from, to)` and print its CELL line.
async fn bars(class: &str, word: &str, item: &str, timeframe: Timeframe, from: i64, to: i64) {
    let Some(key) = taji_live::env::secret("MASSIVE_API_KEY") else {
        taji_live::cell("massive", class, word, "SKIP no MASSIVE_API_KEY");
        return;
    };
    tokio::time::sleep(Duration::from_secs(13)).await;
    let subject: Subject = item.parse().expect("a subject");
    let got = client(key).get_bars(&subject, timeframe, from, to).await;
    let rows = match got {
        Ok(rows) => rows,
        Err(e) => {
            taji_live::cell("massive", class, word, &format!("REFUSED {e}"));
            panic!("{item} {timeframe:?}: {e}");
        }
    };
    assert!(!rows.is_empty(), "{item} {timeframe:?}: no bars");
    let step = timeframe.seconds();
    if timeframe != Timeframe::Daily {
        assert!(
            rows.iter().all(|b| b.time.rem_euclid(step) == 0),
            "{item} {timeframe:?}: off the grid"
        );
    }
    taji_live::note(&format!(
        "{item} {timeframe:?}: {} bars, first {} last {}",
        rows.len(),
        rows[0].time,
        rows[rows.len() - 1].time
    ));
    taji_live::cell("massive", class, word, "PASS");
}

#[tokio::test]
#[ignore = "needs MASSIVE_API_KEY"]
async fn forex_bars_1m() {
    bars(
        "forex",
        "bars_1m",
        "forex:EUR/USD",
        Timeframe::OneMinute,
        FROM,
        FROM + 3_600,
    )
    .await;
}

#[tokio::test]
#[ignore = "needs MASSIVE_API_KEY"]
async fn equity_bars_1s() {
    bars(
        "equity",
        "bars_1s",
        "equity:AAPL",
        Timeframe::OneSecond,
        FROM,
        FROM + 300,
    )
    .await;
}

#[tokio::test]
#[ignore = "needs MASSIVE_API_KEY"]
async fn forex_bars_daily() {
    let day = FROM - FROM.rem_euclid(DAY);
    bars(
        "forex",
        "bars_daily",
        "forex:EUR/USD",
        Timeframe::Daily,
        day - 5 * DAY,
        day,
    )
    .await;
}

#[tokio::test]
#[ignore = "needs MASSIVE_API_KEY"]
async fn option_bars_30m() {
    bars(
        "option",
        "bars_30m",
        "option:SPY261120C00775000",
        Timeframe::ThirtyMinute,
        FROM,
        FROM + 7_200,
    )
    .await;
}

#[tokio::test]
#[ignore = "needs MASSIVE_API_KEY"]
async fn crypto_bars_30m() {
    bars(
        "crypto",
        "bars_30m",
        "crypto:BTC/USD",
        Timeframe::ThirtyMinute,
        FROM,
        FROM + 7_200,
    )
    .await;
}

#[tokio::test]
#[ignore = "needs MASSIVE_API_KEY"]
async fn future_bars_30m() {
    bars(
        "future",
        "bars_30m",
        "future:ESZ26",
        Timeframe::ThirtyMinute,
        FROM,
        FROM + 7_200,
    )
    .await;
}

#[tokio::test]
#[ignore = "needs MASSIVE_API_KEY"]
async fn future_bars_5m() {
    bars(
        "future",
        "bars_5m",
        "future:ESZ26",
        Timeframe::FiveMinute,
        FROM,
        FROM + 3_600,
    )
    .await;
}

/// An underlying's open interest needs Options Advanced: a Basic key's plan
/// refusal is printed as the cell, not failed.
#[tokio::test]
#[ignore = "needs MASSIVE_API_KEY"]
async fn equity_open_interest() {
    let Some(key) = taji_live::env::secret("MASSIVE_API_KEY") else {
        taji_live::cell(
            "massive",
            "equity",
            "open_interest",
            "SKIP no MASSIVE_API_KEY",
        );
        return;
    };
    tokio::time::sleep(Duration::from_secs(13)).await;
    let subject: Subject = "equity:SPY".parse().expect("a subject");
    let (from, to) = (
        FROM - FROM.rem_euclid(DAY) - 5 * DAY,
        FROM - FROM.rem_euclid(DAY),
    );
    match client(key).open_interest_raw(&subject, from, to).await {
        Ok(raw) => {
            let rows = taji_massive::open_interest_rows(&raw.pages, from, to).expect("rows");
            assert!(!rows.is_empty(), "no sessions");
            taji_live::cell("massive", "equity", "open_interest", "PASS");
        }
        Err(e) => match taji_massive::plan(&e) {
            Some(words) => taji_live::cell(
                "massive",
                "equity",
                "open_interest",
                &format!("PLAN_REFUSED {words}"),
            ),
            None => panic!("open interest: {e}"),
        },
    }
}

const CLOCK_24: [&str; 24] = [
    "00:00", "01:00", "02:00", "03:00", "04:00", "05:00", "06:00", "07:00", "08:00", "09:00",
    "10:00", "11:00", "12:00", "13:00", "14:00", "15:00", "16:00", "17:00", "18:00", "19:00",
    "20:00", "21:00", "22:00", "23:00",
];

/// `item` at each of `ticks` (a timeframe and its expected start set in
/// `zone`) under `session`, over 2026-10-29 00:00 ET to 2026-10-31 00:00 ET:
/// the start sets equal the hub's (`engine/crates/taji-trading/src/hub/tests/session_starts.rs`).
/// `equity` keeps the extended session's 04:00-20:00 ET, the rest of what
/// the vendor prints is the hub's cut.
async fn hour_starts(
    (class, item): (&str, &str),
    session: EquitySession,
    zone: &str,
    ticks: &[(Timeframe, &[&str])],
) {
    let Some(key) = taji_live::env::secret("MASSIVE_API_KEY") else {
        taji_live::cell("massive", class, "bars_hours", "SKIP no MASSIVE_API_KEY");
        return;
    };
    let at = |day| {
        jiff::civil::date(2026, 10, day)
            .at(0, 0, 0, 0)
            .in_tz("America/New_York")
            .expect("a New York time")
            .timestamp()
            .as_second()
    };
    let subject: Subject = item.parse().expect("a subject");
    let client = client(key);
    for &(timeframe, expected) in ticks {
        tokio::time::sleep(Duration::from_secs(13)).await;
        let rows = client
            .get_bars_session(
                &subject,
                timeframe,
                at(29),
                at(31),
                Adjustment::Raw,
                session,
            )
            .await
            .unwrap_or_else(|e| panic!("{item} {timeframe:?}: {e}"));
        let kept = rows.iter().map(|r| r.time).filter(|t| {
            class != "equity" || {
                let hour = jiff::Timestamp::from_second(*t)
                    .expect("an instant")
                    .in_tz("America/New_York")
                    .expect("a zone")
                    .hour();
                (4..20).contains(&hour)
            }
        });
        taji_live::assert_starts(
            &format!("massive {item} {timeframe:?}"),
            kept,
            zone,
            expected,
        );
    }
    taji_live::cell("massive", class, &format!("bars_hours_{session:?}"), "PASS");
}

/// SPY extended: clock hours 04:00 to 19:00 and 04:00, 08:00, 12:00, 16:00.
#[tokio::test]
#[ignore = "needs MASSIVE_API_KEY"]
async fn equity_extended_1h_4h() {
    hour_starts(
        ("equity", "equity:SPY"),
        EquitySession::Extended,
        "America/New_York",
        &[
            (Timeframe::OneHour, &CLOCK_24[4..20]),
            (Timeframe::FourHour, &["04:00", "08:00", "12:00", "16:00"]),
        ],
    )
    .await;
}

/// BTC/USD: the UTC clock and the UTC 4h grid.
#[tokio::test]
#[ignore = "needs MASSIVE_API_KEY"]
async fn crypto_1h_4h() {
    hour_starts(
        ("crypto", "crypto:BTC/USD"),
        EquitySession::Regular,
        "UTC",
        &[
            (Timeframe::OneHour, &CLOCK_24),
            (
                Timeframe::FourHour,
                &["00:00", "04:00", "08:00", "12:00", "16:00", "20:00"],
            ),
        ],
    )
    .await;
}

/// ES: the Globex clock hours, 17:00 ET halted; its 4h is a UTC grid, off
/// the hub's, so the adapter refuses it.
#[tokio::test]
#[ignore = "needs MASSIVE_API_KEY"]
async fn future_1h() {
    let halted: Vec<&str> = CLOCK_24.into_iter().filter(|h| *h != "17:00").collect();
    hour_starts(
        ("future", "future:ESZ26"),
        EquitySession::Regular,
        "America/New_York",
        &[(Timeframe::OneHour, &halted)],
    )
    .await;
    let subject: Subject = "future:ESZ26".parse().expect("a subject");
    let client = client("unused".into());
    assert!(
        client
            .get_bars(&subject, Timeframe::FourHour, FROM, FROM + 86_400)
            .await
            .is_err()
    );
}

/// A stock's regular and 24h hours are folded from 30m, never asked.
#[tokio::test]
#[ignore = "needs MASSIVE_API_KEY"]
async fn equity_regular_and_24h_1h_4h_refuse() {
    let subject: Subject = "equity:SPY".parse().expect("a subject");
    let client = client("unused".into());
    for session in [EquitySession::Regular, EquitySession::H24] {
        for timeframe in [Timeframe::OneHour, Timeframe::FourHour] {
            let refused = client
                .get_bars_session(
                    &subject,
                    timeframe,
                    FROM,
                    FROM + 86_400,
                    Adjustment::Raw,
                    session,
                )
                .await;
            assert!(refused.is_err(), "{timeframe:?} {session:?}");
        }
    }
}

/// One class, symbol, session and Taji's grid for it: the session's open as
/// a minute of day in `zone`, and the window its bars must overlap.
struct Probe {
    class: &'static str,
    item: &'static str,
    session: EquitySession,
    zone: &'static str,
    open: i64,
    window: Option<(i64, i64)>,
}

fn minute_in(t: i64, zone: &str) -> i64 {
    let z = jiff::Timestamp::from_second(t)
        .expect("an instant")
        .in_tz(zone)
        .expect("a zone");
    i64::from(z.hour()) * 60 + i64::from(z.minute())
}

/// The vendor's own answer, for a tier the adapter refuses in its own code:
/// the same path and query it would send, read as bar start seconds.
async fn vendor_starts(
    key: &str,
    item: &Subject,
    timeframe: Timeframe,
    (from, to): (i64, i64),
) -> Result<Vec<i64>, String> {
    let ticker = taji_massive::spell(item).expect("a ticker");
    let n = if timeframe == Timeframe::OneHour {
        1
    } else {
        4
    };
    let (url, field, per_sec) = if item.class() == Some(taji_brokerage::InstrumentClass::Future) {
        (
            format!(
                "{BASE_URL}/futures/v1/aggs/{ticker}?resolution={n}hour&window_start.gte={}&window_start.lt={}&sort=window_start.asc&limit=50000",
                i128::from(from) * 1_000_000_000,
                i128::from(to) * 1_000_000_000
            ),
            "window_start",
            1_000_000_000,
        )
    } else {
        (
            format!(
                "{BASE_URL}/v2/aggs/ticker/{ticker}/range/{n}/hour/{}/{}?sort=asc&limit=50000&adjusted=false",
                from * 1000,
                to * 1000
            ),
            "t",
            1000,
        )
    };
    let resp = reqwest::Client::new()
        .get(&url)
        .bearer_auth(key)
        .send()
        .await
        .map_err(|e| e.without_url().to_string())?;
    let status = resp.status();
    let body: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    if !status.is_success() {
        return Err(format!("{status} {body}"));
    }
    let rows = body["results"].as_array().cloned().unwrap_or_default();
    Ok(rows
        .iter()
        .filter_map(|r| r[field].as_i64())
        .map(|t| t / per_sec)
        .collect())
}

/// `TIER` line for `times`: first bar, up to 6 distinct ET starts, and whether
/// every bar starts on the session's grid (`open + n * period`) in its zone.
fn tier_line(p: &Probe, timeframe: Timeframe, times: &[i64], prefix: &str) -> String {
    let period = timeframe.seconds() / 60;
    let kept: Vec<i64> = times
        .iter()
        .copied()
        .filter(|t| {
            p.window.is_none_or(|(open, close)| {
                let m = minute_in(*t, "America/New_York");
                m < close && m + period > open
            })
        })
        .collect();
    let item = p.item.split_once(':').map_or(p.item, |(_, s)| s);
    let head = format!(
        "TIER {} {item} {} {:?}{prefix}",
        p.class,
        match timeframe {
            Timeframe::OneHour => "1h",
            _ => "4h",
        },
        p.session
    );
    let Some(first) = kept.first() else {
        return format!("{head} rows=0");
    };
    let mut starts: Vec<i64> = kept
        .iter()
        .map(|t| minute_in(*t, "America/New_York"))
        .collect();
    starts.sort_unstable();
    starts.dedup();
    let shown: Vec<String> = starts
        .iter()
        .take(6)
        .map(|m| format!("{:02}:{:02}", m / 60, m % 60))
        .collect();
    let on = kept
        .iter()
        .all(|t| (minute_in(*t, p.zone) - p.open).rem_euclid(period) == 0);
    let first = jiff::Timestamp::from_second(*first)
        .expect("an instant")
        .in_tz("America/New_York")
        .expect("a zone")
        .strftime("%Y-%m-%d %H:%M");
    format!(
        "{head} rows={} first={first} starts={} grid={}",
        kept.len(),
        shown.join(","),
        if on { "on" } else { "off" }
    )
}

/// Every named hour cell on the week 2026-11-02 to 2026-11-06 (ET, after the
/// clocks fell back), through the adapter's `get_bars_session`; where the
/// adapter refuses in its own code (`Unsupported` or `Provider`), the vendor's
/// own bars of the same ask on a second `RAW` line. A tier the vendor refuses
/// is `refusal=` with its words.
#[tokio::test]
#[ignore = "needs MASSIVE_API_KEY"]
async fn native_tiers_on_tajis_grid() {
    let Some(key) = taji_live::env::secret("MASSIVE_API_KEY") else {
        taji_live::cell("massive", "all", "native_tiers", "SKIP no MASSIVE_API_KEY");
        return;
    };
    let at = |day| {
        jiff::civil::date(2026, 11, day)
            .at(0, 0, 0, 0)
            .in_tz("America/New_York")
            .expect("a New York time")
            .timestamp()
            .as_second()
    };
    let span = (at(2), at(7));
    let equity = |session, open, window| Probe {
        class: "equity",
        item: "equity:AAPL",
        session,
        zone: "America/New_York",
        open,
        window,
    };
    let other = |class, item, zone, open| Probe {
        class,
        item,
        session: EquitySession::Regular,
        zone,
        open,
        window: None,
    };
    let probes = [
        equity(EquitySession::Regular, 570, Some((570, 960))),
        equity(EquitySession::Extended, 240, Some((240, 1200))),
        equity(EquitySession::H24, 1200, None),
        other(
            "option",
            "option:SPY261120C00735000",
            "America/New_York",
            570,
        ),
        other("forex", "forex:EUR/USD", "UTC", 0),
        other("future", "future:ESZ26", "America/New_York", 1080),
    ];
    let client = client(key.clone());
    let mut vendor: std::collections::HashMap<(&str, Timeframe), Result<Vec<i64>, String>> =
        std::collections::HashMap::new();
    for p in &probes {
        let subject: Subject = p.item.parse().expect("a subject");
        for timeframe in [Timeframe::OneHour, Timeframe::FourHour] {
            tokio::time::sleep(Duration::from_secs(13)).await;
            let got = client
                .get_bars_session(
                    &subject,
                    timeframe,
                    span.0,
                    span.1,
                    Adjustment::Raw,
                    p.session,
                )
                .await;
            let own = match got {
                Ok(rows) => {
                    let times: Vec<i64> = rows.iter().map(|b| b.time).collect();
                    taji_live::note(&tier_line(p, timeframe, &times, ""));
                    continue;
                }
                Err(e @ (BrokerageError::Unsupported(_) | BrokerageError::Provider(_))) => e,
                Err(e) => {
                    let head = tier_line(p, timeframe, &[], "");
                    taji_live::note(&format!("{head} refusal=vendor {e}"));
                    continue;
                }
            };
            let head = tier_line(p, timeframe, &[], "");
            taji_live::note(&format!("{head} refusal=adapter {own}"));
            if let std::collections::hash_map::Entry::Vacant(slot) =
                vendor.entry((p.item, timeframe))
            {
                tokio::time::sleep(Duration::from_secs(13)).await;
                slot.insert(vendor_starts(&key, &subject, timeframe, span).await);
            }
            match &vendor[&(p.item, timeframe)] {
                Ok(times) => taji_live::note(&tier_line(p, timeframe, times, " RAW")),
                Err(e) => taji_live::note(&format!("{head} RAW refusal=vendor {e}")),
            }
        }
    }
    taji_live::cell("massive", "all", "native_tiers", "PASS");
}

/// 2026-11-25 15:00 UTC, five minutes of SPY's options.
const FLOW: i64 = 1_795_618_800;

/// `option_flow` over five minutes of SPY: every listed contract's trades, quotes for the
/// printed ones. Not paced: a Basic key's 5 a minute fails it as `RateLimited`. A print is
/// counted `quoted` when a quote at or before its `sip_timestamp` stands, which is what the
/// kernel classes its `side` by (a mid print goes to the tick rule).
#[tokio::test]
#[ignore = "needs MASSIVE_API_KEY on an Advanced plan"]
async fn option_flow_spy_states_quotes_where_the_plan_does() {
    let cell = |outcome: &str| taji_live::cell("massive", "option", "option_flow", outcome);
    let Some(key) = taji_live::env::secret("MASSIVE_API_KEY") else {
        cell("SKIP no MASSIVE_API_KEY");
        return;
    };
    let started = std::time::Instant::now();
    let pages = match client(key).option_flow("SPY", FLOW, FLOW + 300).await {
        Ok(pages) => pages,
        Err(e) => {
            cell(&format!("REFUSED {e}"));
            panic!("SPY option_flow: {e}");
        }
    };
    let wall = started.elapsed();
    let stamp = |row: &serde_json::Value, quote: bool| {
        row[taji_massive::stamp_key(taji_brokerage::InstrumentClass::Option, !quote)].as_i64()
    };
    let (mut rows, mut quoted) = (0, 0);
    for (ticker, prints, _) in &pages.trades {
        let held = pages.quotes.as_ref().and_then(|q| q.get(ticker));
        for print in prints {
            rows += 1;
            let at = stamp(print, false);
            quoted += held.is_some_and(|(quotes, _)| {
                quotes
                    .iter()
                    .any(|q| stamp(q, true).zip(at).is_some_and(|(q, at)| q <= at))
            }) as usize;
        }
    }
    taji_live::note(&format!(
        "SPY option_flow: {} contracts listed (one trades call each), {} printed (one quotes call each, plus a seed call where the span opens on a print), {rows} rows, {quoted} quoted, wall {wall:?}",
        pages.contracts.len(),
        pages.trades.len(),
    ));
    match pages.quotes {
        Some(_) => assert!(
            quoted > 0,
            "quotes were read but no print has a quote at or before it"
        ),
        None => taji_live::note("quoteless plan"),
    }
    cell("PASS");
}
