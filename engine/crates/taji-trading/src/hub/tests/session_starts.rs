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
const EURUSD: Item = ("EUR/USD", InstrumentClass::Forex, EquitySession::Regular);
const H1: Timeframe = Timeframe::OneHour;
const H4: Timeframe = Timeframe::FourHour;

/// Oct 29-30 are EDT, Mon Nov 2 is EST (the DST end fell in the weekend no
/// session spans): the starts in wall time do not move.
const DAYS: [&str; 3] = ["2026-10-29", "2026-10-30", "2026-11-02"];

#[test]
fn each_sessions_1h_and_4h_bars_start_at_its_open() {
    for (case, item, days, zone, h1, h4) in [
        (
            "an equity's regular session, 09:30",
            SPY,
            &DAYS[..],
            ET,
            at(&[
                "09:30", "10:30", "11:30", "12:30", "13:30", "14:30", "15:30",
            ]),
            at(&["09:30", "13:30"]),
        ),
        (
            "a half day closing at 13:00, cut short and not shifted",
            SPY,
            &["2026-11-27"][..],
            ET,
            at(&["09:30", "10:30", "11:30", "12:30"]),
            at(&["09:30"]),
        ),
        (
            "an equity's extended hours, 04:00 on the clock",
            SPY_ETH,
            &DAYS[..],
            ET,
            hours(4, 16),
            at(&["04:00", "08:00", "12:00", "16:00"]),
        ),
        (
            "an equity's 24h, 20:00",
            SPY_24H,
            &DAYS[..],
            ET,
            hours(20, 24),
            at(&["20:00", "00:00", "04:00", "08:00", "12:00", "16:00"]),
        ),
        (
            "a future, the Globex open at 18:00",
            ES,
            &DAYS[..],
            ET,
            hours(18, 23),
            at(&["18:00", "22:00", "02:00", "06:00", "10:00", "14:00"]),
        ),
        (
            "crypto, the UTC midnight",
            BTC,
            &DAYS[..],
            "UTC",
            hours(0, 24),
            at(&["00:00", "04:00", "08:00", "12:00", "16:00", "20:00"]),
        ),
        (
            "a pair, 17:00 New York in either clock",
            EURUSD,
            &[DAYS[0], DAYS[1], DAYS[2], "2026-07-08"][..],
            ET,
            hours(17, 24),
            at(&["17:00", "21:00", "01:00", "05:00", "09:00", "13:00"]),
        ),
    ] {
        for day in days {
            assert_eq!(starts(item, day, H1, zone), h1, "{case}: 1h, {day}");
            assert_eq!(starts(item, day, H4, zone), h4, "{case}: 4h, {day}");
        }
    }
}
