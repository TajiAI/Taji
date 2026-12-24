//! Alpaca's hour tiers and the option and equity tiers' grids against the live data host (the contract: `taji-live`'s
//! header): from the main workspace, `cargo test -p taji-alpaca --test live --
//! --ignored --test-threads=1 [filter]`. Market data only, any key; without
//! `ALPACA_API_KEY`/`ALPACA_API_SECRET` a test prints SKIP. Reads only.

mod common;

use std::sync::Arc;

use taji_alpaca::reads::ChainFilter;
use taji_alpaca::source::{history_tick, print_at};
use taji_alpaca::{AlpacaClient, HistoryFeed, PAPER_TRADING_URL, provider};
use taji_plugin::vendor::brokerage::{
    Aggressor, BrokerageError, EquitySession, HistoricalData, InstrumentClass, Subject,
};
use taji_plugin::vendor::types::{Adjustment, Timeframe};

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

/// `item` at 1h and 4h under `session`: their start sets in `zone` equal
/// the hub's (`engine/crates/taji-trading/src/hub/tests/session_starts.rs`).
/// A `four` of `None` is a stock's 4h the adapter refuses as `Unsupported`:
/// the vendor's UTC grid is not Taji's (03:00 ET starts in winter, 04:00 in
/// summer), so the hub folds it from 30m.
async fn hour_starts(
    (class, item): (&str, &str),
    session: EquitySession,
    zone: &str,
    (one, four): (&[&str], Option<&[&str]>),
) {
    let (Some(key), Some(secret)) = (
        taji_live::env::secret("ALPACA_API_KEY"),
        taji_live::env::secret("ALPACA_API_SECRET"),
    ) else {
        taji_live::cell("alpaca", class, "bars_hours", "SKIP no ALPACA key");
        return;
    };
    let client = AlpacaClient::new(
        common::login(key, secret),
        PAPER_TRADING_URL,
        Arc::new(taji_alpaca::ratelimit::RateLimits::new()),
    );
    let subject: Subject = item.parse().expect("a subject");
    let (from, to) = two_days();
    for (timeframe, expected) in [(Timeframe::OneHour, Some(one)), (Timeframe::FourHour, four)] {
        let read = client
            .get_bars_session(
                &subject,
                timeframe,
                from,
                to,
                Adjustment::SplitSpinoff,
                session,
            )
            .await;
        let Some(expected) = expected else {
            assert!(
                matches!(read, Err(BrokerageError::Unsupported(_))),
                "{item} {timeframe:?}: not refused as unsupported: {:?}",
                read.map(|rows| rows.len())
            );
            continue;
        };
        let rows = read.unwrap_or_else(|e| panic!("{item} {timeframe:?}: {e}"));
        // SIP also prints overnight (a 23:00 and a 00:00 hour on SPY); the
        // hub cuts every bar to its session, so the extended one's is 04:00-20:00.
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
            &format!("alpaca {item} {session:?} {timeframe:?}"),
            kept,
            zone,
            expected,
        );
    }
    taji_live::cell("alpaca", class, &format!("bars_hours_{session:?}"), "PASS");
}

/// SPY on `sip`, extended: clock hours 04:00 to 19:00 (no 09:30 break) and a
/// refused 4h. BTC/USD: the UTC clock and the UTC 4h grid.
#[tokio::test]
#[ignore = "needs ALPACA_API_KEY"]
async fn equity_extended_and_crypto_1h_4h_start_on_the_hubs_hours() {
    for (item, session, zone, starts) in [
        (
            ("equity", "equity:SPY"),
            EquitySession::Extended,
            "America/New_York",
            (&CLOCK_24[4..20], None),
        ),
        (
            ("crypto", "crypto:BTC/USD"),
            EquitySession::Regular,
            "UTC",
            (
                &CLOCK_24[..],
                Some(&["00:00", "04:00", "08:00", "12:00", "16:00", "20:00"][..]),
            ),
        ),
    ] {
        hour_starts(item, session, zone, starts).await;
    }
}

fn client() -> Option<AlpacaClient> {
    let (Some(key), Some(secret)) = (
        taji_live::env::secret("ALPACA_API_KEY"),
        taji_live::env::secret("ALPACA_API_SECRET"),
    ) else {
        taji_live::cell("alpaca", "all", "native_tiers", "SKIP no ALPACA key");
        return None;
    };
    Some(AlpacaClient::new(
        common::login(key, secret),
        PAPER_TRADING_URL,
        Arc::new(taji_alpaca::ratelimit::RateLimits::new()),
    ))
}

/// 2026-11-01 00:00 ET (a Sunday) to 2026-11-07 00:00 ET: the week of Nov 2-6,
/// every session's open in it.
fn week() -> (i64, i64) {
    let at = |month, day| {
        jiff::civil::date(2026, month, day)
            .at(0, 0, 0, 0)
            .in_tz("America/New_York")
            .expect("a New York time")
            .timestamp()
            .as_second()
    };
    (at(11, 1), at(11, 7))
}

/// One `TIER` line for `bars` (or the refusal) of `tier` minutes under
/// `session`, whose Taji grid opens at `open` minutes ET (`period` apart for
/// an hour tier, any whole `tier` mark for a 5m or 30m). Only the bars that
/// overlap the session count: SIP's night prints and the hub's cut are not the
/// vendor's grid.
fn tier_line(
    (class, symbol, label): (&str, &str, &str),
    session: EquitySession,
    (tier, open): (i64, i64),
    bars: &Result<
        Vec<taji_plugin::vendor::types::OHLCV>,
        taji_plugin::vendor::brokerage::BrokerageError,
    >,
) {
    let line = match bars {
        Err(e) => format!("TIER {class} {symbol} {label} {session:?} refusal={e}"),
        Ok(rows) => {
            let (from, to) = match session {
                EquitySession::Extended => (240, 1200),
                EquitySession::H24 => (0, 1440),
                _ => (570, 960),
            };
            let in_zone = |t: i64| {
                jiff::Timestamp::from_second(t)
                    .expect("an instant")
                    .in_tz("America/New_York")
                    .expect("a zone")
            };
            let minute = |t: i64| {
                let z = in_zone(t);
                i64::from(z.hour()) * 60 + i64::from(z.minute())
            };
            let kept: Vec<_> = rows
                .iter()
                .filter(|r| {
                    let m = minute(r.time);
                    session == EquitySession::H24 || (m < to && m + tier > from)
                })
                .collect();
            let starts: std::collections::BTreeSet<i64> =
                kept.iter().map(|r| minute(r.time)).collect();
            let on = !kept.is_empty()
                && starts.iter().all(|m| {
                    if tier >= 60 {
                        (m - open).rem_euclid(tier) == 0
                    } else {
                        m % tier == 0
                    }
                });
            let shown: Vec<String> = starts
                .iter()
                .take(6)
                .map(|m| format!("{:02}:{:02}", m / 60, m % 60))
                .collect();
            let more = starts.len().saturating_sub(6);
            format!(
                "TIER {class} {symbol} {label} {session:?} rows={} first={} starts={}{} grid={}",
                kept.len(),
                kept.first().map_or("-".into(), |r| in_zone(r.time)
                    .strftime("%F %H:%M")
                    .to_string()),
                shown.join(","),
                if more > 0 {
                    format!("+{more}")
                } else {
                    String::new()
                },
                if on { "on" } else { "off" },
            )
        }
    };
    taji_live::note(&line);
}

/// Each tier's bars of the week through the adapter's own `get_bars`
/// (`get_bars_session` for a stock's session), their starts against Taji's
/// grid, one `TIER` line a cell. A stock's `1Hour` outside the extended and `24h`
/// sessions and its `4Hour` outside the extended one the adapter refuses itself; `vendor` lines read the same tier with
/// no session (SIP, and Blue Ocean's night beside it for `24h`) for the grid
/// the vendor serves. Reads only.
#[tokio::test]
#[ignore = "needs ALPACA_API_KEY"]
async fn native_tiers_on_tajis_grid() {
    let Some(client) = client() else { return };
    let (from, to) = week();
    let adj = Adjustment::SplitSpinoff;

    let spy: Subject = "equity:SPY".parse().expect("a subject");
    let closes = client
        .get_bars(&spy, Timeframe::Daily, from, to)
        .await
        .expect("SPY dailies");
    let spot = closes.last().expect("a daily bar").close;
    let spot: f64 = spot.to_string().parse().expect("a price");
    let (lo, hi) = (format!("{:.0}", spot - 5.0), format!("{:.0}", spot + 5.0));
    // The window is past, so its options are inactive: the nearest expiry after it traded in it.
    let last_day = jiff::Timestamp::from_second(to)
        .expect("an instant")
        .in_tz("America/New_York")
        .expect("a zone")
        .date()
        .to_string();
    let listing = client
        .option_contracts_raw(
            "SPY",
            &ChainFilter {
                expiry_from: Some(last_day),
                status: Some("inactive".into()),
                right: Some("call".into()),
                strike_min: Some(lo),
                strike_max: Some(hi),
                ..ChainFilter::default()
            },
        )
        .await
        .expect("SPY's contracts");
    let rows = taji_alpaca::reads::rows_under(&listing.pages, "option_contracts", None)
        .expect("SPY's contracts");
    let strike = |row: &serde_json::Value| -> f64 {
        row["strike_price"]
            .as_str()
            .and_then(|s| s.parse().ok())
            .expect("a strike")
    };
    let expiry = |row: &serde_json::Value| row["expiration_date"].as_str().map(str::to_owned);
    let first = rows
        .iter()
        .filter_map(expiry)
        .min()
        .expect("a listed expiry");
    let near = rows
        .iter()
        .filter(|row| expiry(row).as_deref() == Some(first.as_str()))
        .min_by(|a, b| {
            (strike(a) - spot)
                .abs()
                .total_cmp(&(strike(b) - spot).abs())
        })
        .expect("a contract near the money");
    let occ = near["symbol"].as_str().expect("an OCC symbol");
    taji_live::note(&format!("TIER pick SPY spot={spot} contract={occ}"));
    let option: Subject = format!("option:{occ}").parse().expect("a subject");

    for (timeframe, label, tier) in [
        (Timeframe::FiveMinute, "5m", 5),
        (Timeframe::ThirtyMinute, "30m", 30),
        (Timeframe::OneHour, "1h", 60),
        (Timeframe::FourHour, "4h", 240),
    ] {
        let bars = client.get_bars(&option, timeframe, from, to).await;
        tier_line(
            ("option", occ, label),
            EquitySession::Regular,
            (tier, 570),
            &bars,
        );
    }

    let aapl: Subject = "equity:AAPL".parse().expect("a subject");
    for (session, open) in [
        (EquitySession::Regular, 570),
        (EquitySession::Extended, 240),
        (EquitySession::H24, 1200),
    ] {
        for (timeframe, label, tier) in [
            (Timeframe::OneHour, "1h", 60),
            (Timeframe::FourHour, "4h", 240),
        ] {
            if label == "1h" && session == EquitySession::Extended {
                continue;
            }
            let bars = client
                .get_bars_session(&aapl, timeframe, from, to, adj, session)
                .await;
            tier_line(("equity", "AAPL", label), session, (tier, open), &bars);
            if bars.is_err() {
                let mut vendor = client
                    .bars_on(HistoryFeed::Sip, &aapl, timeframe, from, to, adj)
                    .await;
                if session == EquitySession::H24 {
                    let night = client
                        .bars_on(HistoryFeed::Boats, &aapl, timeframe, from, to, adj)
                        .await;
                    vendor = vendor.and_then(|mut sip| {
                        sip.extend(night?);
                        sip.sort_by_key(|r| r.time);
                        Ok(sip)
                    });
                }
                tier_line(
                    ("equity", "AAPL", &format!("{label}-vendor")),
                    session,
                    (tier, open),
                    &vendor,
                );
            }
        }
    }
}

/// Taji's own mapping of Alpaca's trades states both values of `off_exchange`
/// on SPY's SIP prints (exchange `D`, FINRA's ADF, or not) and both of
/// `aggressor` on BTC/USD's (taker side `B`, `S`).
#[tokio::test]
#[ignore = "needs ALPACA_API_KEY"]
async fn trades_state_off_exchange_and_aggressor() {
    let Some(client) = client() else { return };
    let utc = |h, m| {
        chrono::DateTime::from_timestamp(
            jiff::civil::date(2026, 11, 25)
                .at(h, m, 0, 0)
                .in_tz("America/New_York")
                .expect("a New York time")
                .timestamp()
                .as_second(),
            0,
        )
        .expect("a UTC time")
    };
    let spy: Subject = "equity:SPY".parse().expect("a subject");
    let prints = client
        .trades_on(HistoryFeed::Sip, &spy, utc(15, 0), utc(15, 2))
        .await
        .unwrap_or_else(|e| panic!("SPY SIP trades: {e}"));
    let of = ("SPY", InstrumentClass::Equity, provider());
    let (mut off, mut on) = (0, 0);
    for print in &prints {
        match history_tick(of, print).and_then(|t| t.off_exchange) {
            Some(true) => off += 1,
            Some(false) => on += 1,
            None => {}
        }
    }
    taji_live::note(&format!(
        "TRADES SPY sip 2026-11-25 15:00-15:02 ET prints={} off_exchange={off} on_exchange={on}",
        prints.len()
    ));
    let both = off > 0 && on > 0;
    taji_live::cell(
        "alpaca",
        "equity",
        "trades_off_exchange",
        &format!("{} off={off} on={on}", if both { "PASS" } else { "FAIL" }),
    );

    let (from, to) = ("2026-11-25T20:00:00Z", "2026-11-25T20:02:00Z");
    let prints = client
        .trades_of(InstrumentClass::Crypto, "BTC/USD", from, to)
        .await
        .unwrap_or_else(|e| panic!("BTC/USD trades: {e}"));
    let of = ("BTC/USD", InstrumentClass::Crypto, provider());
    let (mut buy, mut sell) = (0, 0);
    for print in &prints {
        match print_at(of, print).and_then(|t| t.aggressor) {
            Some(Aggressor::Buy) => buy += 1,
            Some(Aggressor::Sell) => sell += 1,
            None => {}
        }
    }
    taji_live::note(&format!(
        "TRADES BTC/USD {from} to {to} prints={} buy={buy} sell={sell}",
        prints.len()
    ));
    let sided = buy > 0 && sell > 0;
    taji_live::cell(
        "alpaca",
        "crypto",
        "trades_aggressor",
        &format!(
            "{} buy={buy} sell={sell}",
            if sided { "PASS" } else { "FAIL" }
        ),
    );
    assert!(both, "SPY off_exchange: off={off} on={on}");
    assert!(sided, "BTC/USD aggressor: buy={buy} sell={sell}");
}

/// SPY's option volume off the real reads: its expired and active contracts
/// listed, a sample of them through `option_bars_raw` 100 a call, summed by
/// [`option_volume_rows`](taji_alpaca::source::option_volume_rows) as the source does.
/// The sums are the sample's, not the day's; the numbers print.
#[tokio::test]
#[ignore = "needs ALPACA_API_KEY"]
async fn spy_option_volume_sums_from_batched_contract_bars() {
    let Some(client) = client() else { return };
    let today = taji_plugin::clock::now()
        .in_tz("America/New_York")
        .expect("a zone")
        .date();
    let first = today.saturating_sub(jiff::Span::new().days(30));
    let mut pages = Vec::new();
    for status in ["active", "inactive"] {
        let listing = client
            .option_contracts_raw(
                "SPY",
                &ChainFilter {
                    expiry_from: Some(first.to_string()),
                    expiry_to: Some("9999-12-31".into()),
                    status: Some(status.into()),
                    ..ChainFilter::default()
                },
            )
            .await
            .unwrap_or_else(|e| panic!("SPY's {status} contracts: {e}"));
        pages.extend(listing.pages);
    }
    let listed =
        taji_alpaca::reads::rows_under(&pages, "option_contracts", None).expect("SPY's contracts");
    taji_live::note(&format!("PROBE contracts_listed={}", listed.len()));
    assert!(!listed.is_empty(), "SPY has listed contracts");

    let midnight = |date: jiff::civil::Date| {
        date.at(0, 0, 0, 0)
            .in_tz("America/New_York")
            .expect("a New York time")
            .timestamp()
            .as_second()
    };
    // Not past 15 minutes ago: a key without OPRA refuses a window that reaches it.
    let (start, until) = (midnight(first), midnight(today));
    let stride = listed.len().div_ceil(200).max(1);
    let sample: Vec<String> = (listed.iter().step_by(stride))
        .filter_map(|row| Some(row["symbol"].as_str()?.to_owned()))
        .collect();
    for batch in sample.chunks(taji_alpaca::reads::MAX_OPTION_BARS_SYMBOLS) {
        let bars = client
            .option_bars_raw(batch, start, until)
            .await
            .unwrap_or_else(|e| panic!("option bars of {} contracts: {e}", batch.len()));
        pages.extend(bars.pages);
    }
    let told = serde_json::json!({"option_volume": {"until": until, "unanswered": []}});
    pages.push(told.to_string().into());
    let rows = taji_alpaca::source::option_volume_rows(&pages).expect("the sums");
    for row in &rows {
        taji_live::note(&format!(
            "PROBE date={} {}={}",
            row["date"], row["stat"], row["price"]
        ));
    }
    assert!(
        rows.iter().any(|row| row["price"].as_u64() > Some(0)),
        "a session of the sample trades"
    );
}
