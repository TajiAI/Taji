//! Robinhood's hour tiers against the Agentic session (the contract:
//! `taji-live`'s header): `TAJI_LIVE_SIGNIN=1 cargo test -p taji-open
//! --test robinhood_agentic_live -- --ignored --test-threads=1 [filter]`, the
//! person at the browser for the one sign-in (`signed_in`, the kernel's own
//! OAuth code, which is why this suite sits beside the kernel and not in the
//! plugin); its tokens are held in memory only, never in a file. Without the
//! flag a test prints SKIP. Reads only.

mod signed_in;

use std::collections::BTreeSet;

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Span, Timestamp};
use taji_brokerage::{EquitySession, HistoricalData, Subject};
use taji_robinhood::mcp::history::RhAgenticBars;
use taji_robinhood::mcp::{HistoricalsRequest, Interval};
use taji_types::{Adjustment, Timeframe};

fn bars() -> Option<RhAgenticBars> {
    signed_in::session().map(RhAgenticBars::new)
}

/// 2026-10-29 00:00 ET to 2026-10-31 00:00 ET: two Thursday-Friday sessions.
fn two_days() -> (i64, i64) {
    let at = |day| {
        jiff::civil::date(2026, 10, day)
            .at(0, 0, 0, 0)
            .in_tz("America/New_York")
            .expect("a New York time")
            .timestamp()
            .as_second()
    };
    (at(29), at(31))
}

const CLOCK_24: [&str; 24] = [
    "00:00", "01:00", "02:00", "03:00", "04:00", "05:00", "06:00", "07:00", "08:00", "09:00",
    "10:00", "11:00", "12:00", "13:00", "14:00", "15:00", "16:00", "17:00", "18:00", "19:00",
    "20:00", "21:00", "22:00", "23:00",
];

/// SPY under `session` at each of `ticks`: the start sets in New York equal
/// the hub's (`engine/crates/taji-trading/src/hub/tests/session_starts.rs`). The vendor's bars past
/// the session's own hours are the hub's cut: `keep` is the session's
/// `[open, close)` hours.
async fn hour_starts(session: EquitySession, keep: (i8, i8), ticks: &[(Timeframe, &[&str])]) {
    let Some(bars) = bars() else {
        taji_live::cell("robinhood", "equity", "bars_hours", "SKIP no_credentials");
        return;
    };
    let subject: Subject = "equity:SPY".parse().expect("a subject");
    let (from, to) = two_days();
    for &(timeframe, expected) in ticks {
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
            .unwrap_or_else(|e| panic!("SPY {timeframe:?}: {e}"));
        let kept = rows.iter().map(|r| r.time).filter(|t| {
            let hour = jiff::Timestamp::from_second(*t)
                .expect("an instant")
                .in_tz("America/New_York")
                .expect("a zone")
                .hour();
            if keep.0 < keep.1 {
                (keep.0..keep.1).contains(&hour)
            } else {
                hour >= keep.0 || hour < keep.1
            }
        });
        taji_live::assert_starts(
            &format!("robinhood SPY {session:?} {timeframe:?}"),
            kept,
            "America/New_York",
            expected,
        );
    }
    taji_live::cell(
        "robinhood",
        "equity",
        &format!("bars_hours_{session:?}"),
        "PASS",
    );
}

/// `bounds: extended`: clock hours 04:00 to 19:00, and 04:00, 08:00, 12:00,
/// 16:00. (2026-11-01 measured: SPY `hour` 2026-10-29 11:00 ET carries a volume
/// far below its neighbours', a value reported, not folded.)
#[tokio::test]
#[ignore = "needs the Agentic client id and refresh token"]
async fn equity_extended_1h_4h() {
    hour_starts(
        EquitySession::Extended,
        (4, 20),
        &[
            (Timeframe::OneHour, &CLOCK_24[4..20]),
            (Timeframe::FourHour, &["04:00", "08:00", "12:00", "16:00"]),
        ],
    )
    .await;
}

/// `bounds: 24_5`: clock hours from 20:00 ET, and the 4h grid from 20:00.
#[tokio::test]
#[ignore = "needs the Agentic client id and refresh token"]
async fn equity_24h_1h_4h() {
    hour_starts(
        EquitySession::H24,
        (0, 24),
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

/// The regular session's hours start off the hub's grid (`regular` drops
/// the 09:00 bar holding 09:30-10:00): it refuses, so the hub folds from 30m.
#[tokio::test]
#[ignore = "needs the Agentic client id and refresh token"]
async fn equity_regular_hours_refuse() {
    let Some(bars) = bars() else {
        taji_live::cell(
            "robinhood",
            "equity",
            "bars_hours_refuse",
            "SKIP no_credentials",
        );
        return;
    };
    let subject: Subject = "equity:SPY".parse().expect("a subject");
    let (from, to) = two_days();
    for (timeframe, session) in [
        (Timeframe::OneHour, EquitySession::Regular),
        (Timeframe::FourHour, EquitySession::Regular),
    ] {
        let refused = bars
            .get_bars_session(
                &subject,
                timeframe,
                from,
                to,
                Adjustment::SplitSpinoff,
                session,
            )
            .await;
        assert!(refused.is_err(), "{timeframe:?} {session:?}");
    }
    taji_live::cell("robinhood", "equity", "bars_hours_refuse", "PASS");
}

/// 30 days of daily bars, both bounds on midnight UTC.
///
/// Calendar units are defined on [`Date`] and not on [`Timestamp`] —
/// `Timestamp::checked_sub(30.days())` compiles and fails at runtime.
fn window() -> (Timestamp, Timestamp) {
    let today: Date = taji_types::clock::now()
        .to_zoned_datetime(TimeZone::UTC)
        .date();
    let end = today.tomorrow().expect("tomorrow exists");
    let start = end
        .checked_sub(Span::new().days(30))
        .expect("30 days before tomorrow exists");
    let at_midnight = |d: Date| {
        d.to_zoned_datetime(TimeZone::UTC)
            .expect("midnight UTC is unambiguous")
            .timestamp()
    };
    (at_midnight(start), at_midnight(end))
}

/// Eight large caps and two names the vendor does not carry: `BK` and `ADAMO`, measured
/// 2026-08-21, when a mixed batch came back 200 with `not_found: ["BK","ADAMO"]`. A name
/// belongs here only because a measurement put it here.
const BATCH_SYMBOLS: &[&str] = &[
    "BK", "ADAMO", "AAPL", "MSFT", "SPY", "HOOD", "NVDA", "AMZN", "GOOGL", "META",
];

/// One full-cap batch, end to end, through the shipping path.
///
/// The ten names are `BATCH_SYMBOLS`. Two of them are dead on purpose: a live run that
/// could not tell "the vendor does not carry this" from "we forgot to ask" would be the
/// population bug this whole pathway exists to make impossible.
#[tokio::test]
#[ignore = "needs the Agentic client id and refresh token"]
async fn a_live_batch_accounts_for_every_symbol_it_asked_about() {
    let Some(session) = signed_in::session() else {
        taji_live::cell(
            "robinhood",
            "equity",
            "batch_accounts",
            "SKIP no_credentials",
        );
        return;
    };

    let (start, end) = window();
    let requested: Vec<String> = BATCH_SYMBOLS.iter().map(|s| (*s).to_string()).collect();
    let req = HistoricalsRequest::new(&requested, start, end, Interval::Day)
        .expect("build the batch request");

    let raw = session.historicals(req).await.expect("fetch daily bars");

    assert!(
        !raw.results.is_empty(),
        "a ten-name batch returned no series at all"
    );

    // The reconciliation, live. `not_found` is a MANDATORY read: a consumer that
    // skipped it would hand back eight names believing it asked for eight.
    let asked: BTreeSet<&str> = requested.iter().map(String::as_str).collect();
    let answered: BTreeSet<&str> = raw
        .results
        .iter()
        .map(|s| s.symbol.as_str())
        .chain(raw.missing.iter().map(String::as_str))
        .collect();
    assert_eq!(
        asked, answered,
        "symbols requested and symbols accounted for disagree"
    );

    let total: usize = raw.results.iter().map(|s| s.bars.len()).sum();
    let synthesized = raw
        .results
        .iter()
        .flat_map(|s| s.bars.iter())
        .filter(|b| b.interpolated)
        .count();
    for series in &raw.results {
        assert!(
            !series.bars.is_empty(),
            "{}: a live series with no bars",
            series.symbol
        );
    }
    println!(
        "{} series, {total} bars, {synthesized} interpolated, missing {:?}",
        raw.results.len(),
        raw.missing
    );
    // Counted and asserted rather than merely reported: a daily RTH request coming
    // back gap-filled is a repricing, and nothing else in the crate would notice it.
    assert_eq!(
        synthesized, 0,
        "{synthesized} of {total} live daily RTH bars were synthesized gap-fill"
    );
    taji_live::cell("robinhood", "equity", "batch_accounts", "PASS");
}
