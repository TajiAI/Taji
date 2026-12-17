//! The 1h and 4h starts for SPY, ES1! and COINBASE:BTCUSD: the distinct starts
//! `bar_start` gives across a whole session, in New York wall time (crypto in
//! UTC), equal the listed ones.
use super::*;

type Item = (&'static str, InstrumentClass, EquitySession);

/// The distinct `bar_start`s of `tf` over every minute of the `item`'s session
/// holding 17:00 UTC of `day` (inside every session, a half day's too), in
/// order, as `HH:MM` in `zone`.
fn starts((symbol, class, session): Item, day: &str, tf: Timeframe, zone: &str) -> Vec<String> {
    let probe = format!("{day}T17:00:00Z")
        .parse::<jiff::Timestamp>()
        .expect("an instant")
        .as_second();
    let (open, close) = chart_session(symbol, class, session, probe)
        .unwrap_or_else(|| panic!("{symbol} {session:?} {day}: no session"));
    let mut seen: Vec<i64> = (open..close)
        .step_by(60)
        .map(|t| bar_start(symbol, class, session, t, tf))
        .collect();
    seen.dedup();
    seen.iter()
        .map(|t| {
            jiff::Timestamp::from_second(*t)
                .expect("an instant")
                .in_tz(zone)
                .expect("a zone")
                .strftime("%H:%M")
                .to_string()
        })
        .collect()
}

/// `count` clock hours from `from`, wrapping past midnight.
fn hours(from: u32, count: u32) -> Vec<String> {
    (0..count)
        .map(|i| format!("{:02}:00", (from + i) % 24))
        .collect()
}

fn at(times: &[&str]) -> Vec<String> {
    times.iter().map(|t| (*t).to_string()).collect()
}

const ET: &str = "America/New_York";
const SPY: Item = ("SPY", InstrumentClass::Equity, EquitySession::Regular);
const SPY_ETH: Item = ("SPY", InstrumentClass::Equity, EquitySession::Extended);
const SPY_24H: Item = ("SPY", InstrumentClass::Equity, EquitySession::H24);
const ES: Item = ("ESZ26", InstrumentClass::Future, EquitySession::Extended);
const BTC: Item = ("BTC/USD", InstrumentClass::Crypto, EquitySession::Regular);
const H1: Timeframe = Timeframe::OneHour;
const H4: Timeframe = Timeframe::FourHour;

/// Oct 29-30 are EDT, Mon Nov 2 is EST (the DST end fell in the weekend no
/// session spans): the starts in wall time do not move.
const DAYS: [&str; 3] = ["2026-10-29", "2026-10-30", "2026-11-02"];

#[test]
fn equity_regular_starts_at_0930() {
    for day in DAYS {
        assert_eq!(
            starts(SPY, day, H1, ET),
            at(&[
                "09:30", "10:30", "11:30", "12:30", "13:30", "14:30", "15:30"
            ]),
            "{day}"
        );
        assert_eq!(starts(SPY, day, H4, ET), at(&["09:30", "13:30"]), "{day}");
    }
}

/// 2026-11-27 closes at 13:00: one 4h bar, and the 1h bars stop at 12:30.
#[test]
fn a_half_day_is_cut_short_not_shifted() {
    assert_eq!(
        starts(SPY, "2026-11-27", H1, ET),
        at(&["09:30", "10:30", "11:30", "12:30"])
    );
    assert_eq!(starts(SPY, "2026-11-27", H4, ET), at(&["09:30"]));
}

#[test]
fn equity_extended_starts_at_0400_on_the_clock() {
    for day in DAYS {
        assert_eq!(starts(SPY_ETH, day, H1, ET), hours(4, 16), "{day}");
        assert_eq!(
            starts(SPY_ETH, day, H4, ET),
            at(&["04:00", "08:00", "12:00", "16:00"]),
            "{day}"
        );
    }
}

#[test]
fn equity_24h_starts_at_2000() {
    for day in DAYS {
        assert_eq!(starts(SPY_24H, day, H1, ET), hours(20, 24), "{day}");
        assert_eq!(
            starts(SPY_24H, day, H4, ET),
            at(&["20:00", "00:00", "04:00", "08:00", "12:00", "16:00"]),
            "{day}"
        );
    }
}

#[test]
fn a_future_starts_at_the_globex_open_1800() {
    for day in DAYS {
        assert_eq!(starts(ES, day, H1, ET), hours(18, 23), "{day}");
        assert_eq!(
            starts(ES, day, H4, ET),
            at(&["18:00", "22:00", "02:00", "06:00", "10:00", "14:00"]),
            "{day}"
        );
    }
}

#[test]
fn crypto_starts_at_the_utc_midnight() {
    for day in DAYS {
        assert_eq!(starts(BTC, day, H1, "UTC"), hours(0, 24), "{day}");
        assert_eq!(
            starts(BTC, day, H4, "UTC"),
            at(&["00:00", "04:00", "08:00", "12:00", "16:00", "20:00"]),
            "{day}"
        );
    }
}

/// FX:EURUSD 4h: from the 17:00 New York
/// open, in either clock.
#[test]
fn a_pair_starts_at_1700_new_york() {
    const EURUSD: Item = ("EUR/USD", InstrumentClass::Forex, EquitySession::Regular);
    for day in DAYS.into_iter().chain(["2026-07-08"]) {
        assert_eq!(starts(EURUSD, day, H1, ET), hours(17, 24), "{day}");
        assert_eq!(
            starts(EURUSD, day, H4, ET),
            at(&["17:00", "21:00", "01:00", "05:00", "09:00", "13:00"]),
            "{day}"
        );
    }
}
