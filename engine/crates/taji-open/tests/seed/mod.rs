//! A store of synthetic bars for the tests that boot a kernel on a chart with data.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

/// The chart's symbol: its bars are the seeded store's.
pub const SYMBOL: &str = "SIMQ";

/// How many [`drifted`] symbols the store holds.
pub const DRIFTED: usize = 50;

/// A study's event on a [`drifted`] symbol: a jump of this size on one
/// daily bar, every tenth bar from its own phase.
pub const JUMP: f64 = 0.05;

/// The planted post-event drift: each of the five bars after the jump's
/// entry bar rises this much more than its noise, the other four bars of the
/// ten giving jump and drift back, so drift is not trend.
pub const DRIFT: f64 = 0.01;

/// A synthetic symbol holding one minute bar and no daily ones: the store
/// alone answers it, so a daily read of it is a refusal naming the store.
pub const BARLESS: &str = "SIMNIL";

/// The `k`th drifted symbol, `SIM00` on.
pub fn drifted(k: usize) -> String {
    format!("SIM{k:02}")
}

/// How many [`ranked`] symbols the store holds.
pub const RANKED: usize = 5;

/// The `k`th ranked symbol, `SIMR0` on: daily bars from 2021 to the store's
/// last day, each closing at `10 × (k + 1)`, so a table as of that day reads
/// a thousand days back within them and ranks them by `k`.
pub fn ranked(k: usize) -> String {
    format!("SIMR{k}")
}

/// A store holding `SYMBOL`'s synthetic bars: 1m over every US-equity session
/// of 2025 Q1, folded to the 5m and 30m tiers as `hub::serve` stores them, and
/// daily from mid-2023, one seeded walk; and each [`drifted`] symbol's daily
/// bars over the same days, carrying [`JUMP`] and [`DRIFT`]. Written once per
/// test process, checkpointed, and copied to each kernel's store dir: this
/// process keeps its connection to it open.
static SEEDED: LazyLock<PathBuf> = LazyLock::new(|| {
    use taji_brokerage::{EquitySession, InstrumentClass, Interval, ProviderId};
    use taji_trading::hub::store::{Fetch, Series, Store};
    let root = tempfile::tempdir().unwrap().keep().join("store");
    let store = Store::new(root.clone());
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;
    let mut walk = move |price: &mut f64, vol: f64| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let (a, b) = (
            (state >> 11) as f64 / (1u64 << 53) as f64,
            (state & 0xffff) as f64 / 65_536.0,
        );
        let open = *price;
        *price *= 1.0 + vol * (2.0 * a - 1.0);
        let close = *price;
        let spread = open.max(close) * vol * b;
        let cents = |v: f64| rust_decimal::Decimal::new((v * 100.0).round() as i64, 2);
        taji_types::OHLCV {
            time: 0,
            open: cents(open),
            high: cents(open.max(close) + spread),
            low: cents(open.min(close) - spread),
            close: cents(close),
            volume: rust_decimal::Decimal::from(1_000 + (state % 9_000) as i64),
            vwap: None,
            ..taji_types::OHLCV::default()
        }
    };
    let us = taji_brokerage::calendar::SessionCalendar::UsEquities;
    let write =
        |symbol: &str, interval, session, bars: Vec<taji_types::OHLCV>, piece: (i64, i64)| {
            let series = Series {
                symbol: symbol.into(),
                class: InstrumentClass::Equity,
                interval,
                adjustment: taji_types::Adjustment::SplitSpinoff,
                provider: ProviderId::SYNTHETIC,
                session,
            };
            let fetch = Fetch {
                at_utc: piece.1,
                from: piece.0,
                to: piece.1,
                rows: bars.len(),
                cost_usd: rust_decimal::Decimal::ZERO,
            };
            store
                .seed(&series, &bars, piece, false, fetch, None, None)
                .unwrap();
        };
    let mut price = 400.0;
    let days: Vec<_> = taji_brokerage::calendar::sessions(
        us,
        jiff::civil::date(2023, 6, 1),
        jiff::civil::date(2025, 3, 31),
    )
    .iter()
    .map(|s| {
        let midnight = s.date.to_zoned_datetime(jiff::tz::TimeZone::UTC).unwrap();
        taji_types::OHLCV {
            time: midnight.timestamp().as_second(),
            ..walk(&mut price, 0.02)
        }
    })
    .collect();
    let piece = (days[0].time, days[days.len() - 1].time + 86_400);
    let dates: Vec<i64> = days.iter().map(|day| day.time).collect();
    let daily = piece;
    write(SYMBOL, Interval::Daily, EquitySession::Regular, days, piece);
    let sessions = taji_brokerage::calendar::sessions(
        us,
        jiff::civil::date(2025, 1, 2),
        jiff::civil::date(2025, 3, 31),
    );
    let minutes: Vec<_> = sessions
        .iter()
        .flat_map(|s| (s.open.as_second()..s.close.as_second()).step_by(60))
        .map(|time| taji_types::OHLCV {
            time,
            ..walk(&mut price, 0.001)
        })
        .collect();
    let piece = (
        sessions[0].open.as_second(),
        sessions[sessions.len() - 1].close.as_second(),
    );
    for tier in [Interval::FiveMinute, Interval::HalfHour] {
        let folded = taji_trading::hub::aggregate_session(
            &minutes,
            tier.timeframe(),
            SYMBOL,
            InstrumentClass::Equity,
            EquitySession::Extended,
        );
        write(SYMBOL, tier, EquitySession::Extended, folded, piece);
    }
    let one = vec![minutes[0]];
    write(
        BARLESS,
        Interval::OneMinute,
        EquitySession::Extended,
        one,
        (piece.0, piece.0 + 60),
    );
    write(
        SYMBOL,
        Interval::OneMinute,
        EquitySession::Extended,
        minutes,
        piece,
    );
    // After SIMQ's walk, which other tests read, so it draws the same bars.
    for k in 0..DRIFTED {
        let mut price = 100.0;
        let bars = (dates.iter().enumerate())
            .map(|(i, day)| {
                let noise = walk(&mut price, 0.006);
                let open = taji_types::px::to_f64(noise.open);
                let step = match (i + k) % 10 {
                    _ if i < 10 => 0.0,
                    0 => JUMP,
                    2..=6 => DRIFT,
                    _ => -(JUMP + 5.0 * DRIFT) / 4.0,
                };
                price *= 1.0 + step;
                let close = price;
                let cents = |v: f64| rust_decimal::Decimal::new((v * 100.0).round() as i64, 2);
                taji_types::OHLCV {
                    time: *day,
                    open: noise.open,
                    high: cents(open.max(close) * 1.002),
                    low: cents(open.min(close) * 0.998),
                    close: cents(close),
                    ..noise
                }
            })
            .collect();
        write(
            &drifted(k),
            Interval::Daily,
            EquitySession::Regular,
            bars,
            daily,
        );
    }
    let since = taji_brokerage::calendar::sessions(
        us,
        jiff::civil::date(2021, 1, 4),
        jiff::civil::date(2025, 3, 31),
    );
    for k in 0..RANKED {
        let close = rust_decimal::Decimal::from(10 * (k as i64 + 1));
        let bars: Vec<_> = (since.iter())
            .map(|s| taji_types::OHLCV {
                time: (s.date.to_zoned_datetime(jiff::tz::TimeZone::UTC).unwrap())
                    .timestamp()
                    .as_second(),
                open: close,
                high: close,
                low: close,
                close,
                volume: rust_decimal::Decimal::from(1_000),
                ..taji_types::OHLCV::default()
            })
            .collect();
        let piece = (bars[0].time, bars[bars.len() - 1].time + 86_400);
        write(
            &ranked(k),
            Interval::Daily,
            EquitySession::Regular,
            bars,
            piece,
        );
    }
    store.checkpoint().unwrap();
    root
});

/// The seeded store laid at `SEED_STORE`, for `scripts/series_ab.py`.
#[test]
#[ignore = "lays a store for a script"]
fn lay_at_seed_store() {
    lay(Path::new(&std::env::var("SEED_STORE").expect("SEED_STORE")));
}

/// The seeded store as `dir`'s, unless `dir` holds one: a relaunch keeps its own.
pub fn lay(dir: &Path) {
    if dir.exists() {
        return;
    }
    std::fs::create_dir_all(dir).unwrap();
    for file in taji_trading::hub::store::FILES {
        std::fs::copy(SEEDED.join(file), dir.join(file)).unwrap();
    }
}
