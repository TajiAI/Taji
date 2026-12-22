//! The source `fake`, seated on no key: one equity, [`SYMBOL`], a 1m bar each
//! minute of each session's regular hours and a daily bar each session day,
//! every price [`price`] of its open, and a quote now at [`QUOTE`], above
//! every bar so a fill says which priced it; [`book`] serves its depth and
//! trades, [`chains`] its option chain, [`filings`] its filings,
//! fundamentals, news, earnings, IPO and economic-calendar rows, [`reference`]
//! its reference and tick rows, [`crate::live`] each live product. Beside it,
//! the planted drift's symbols ([`drift`]): their 1m and daily bars
//! ([`planted_closes`], [`session_bars`]), and on each jump an earnings row
//! and `iv` and `iv_rank` statistics rows, and each year's fundamentals of
//! its [`drift::quality`] ([`planted_rows`]); the planted gap's
//! ([`gap_bars`]) and its `fake.levels` ([`levels`]), and two of
//! [`SYMBOL`]'s; the planted
//! breakouts', volatility's and VIX stand-in's bars ([`scheduled`]), the volatility's `iv` each
//! session; and [`drift::SLOW`]'s, [`SLOW_BY`] late, and
//! [`drift::SILENT`]'s, never. [`chains`] lists the same chain on every
//! planted symbol.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, LazyLock, OnceLock};

use jiff::civil::Date;
use rust_decimal::Decimal;
use serde_json::{Value, json};
use taji_plugin::Cx;
use taji_plugin::vendor::brokerage::chain::ChainRow;
use taji_plugin::vendor::brokerage::data_request::{CostClass, ProviderCap};
use taji_plugin::vendor::brokerage::reference::FundamentalKind;
use taji_plugin::vendor::brokerage::reference::details::Row as Details;
use taji_plugin::vendor::brokerage::traits::HistoricalData;
use taji_plugin::vendor::brokerage::{
    BrokerageError, DataProduct, InstrumentClass, Interval, ProviderId, Subject, calendar,
};
use taji_plugin::vendor::read;
use taji_plugin::vendor::releases::Role;
use taji_plugin::vendor::types::{Adjustment, OHLCV, Timeframe};
use taji_plugin::vendor::{
    Facts, Pair, Plan, Seated, Source, Span, TickAsk, TickTx, Unit, VendorError, Words, ticks,
};
use taji_plugin::{Build, Manifest};
use tokio::task::AbortHandle;

use crate::{book, chains, drift, filings, reference};

pub const ID: &str = "fake";
/// Its own product, which its manifest declares.
pub const LEVELS: &str = "fake.levels";
pub const SYMBOL: &str = "FAKE";
/// Bid, ask and last, in cents.
pub const QUOTE: [i64; 3] = [10_110, 10_120, 10_115];

#[derive(Default)]
pub struct Fake;

impl taji_plugin::Plugin for Fake {
    fn manifest(&self) -> Manifest {
        Manifest::parse(include_str!("taji-plugin.toml"))
    }

    fn build(&self, b: &mut Build) {
        b.source(|| Market);
    }
}

pub fn provider() -> ProviderId {
    ProviderId::register(ID).expect("a provider id")
}

/// The bar opening at `t`: open 100 plus its minute of the hour in cents, a
/// close a cent up, five cents either way, 1000 shares.
pub fn price(t: i64) -> OHLCV {
    let open = Decimal::new(10_000 + t.div_euclid(60).rem_euclid(60), 2);
    let cents = |c| Decimal::new(c, 2);
    OHLCV {
        time: t,
        open,
        high: open + cents(5),
        low: open - cents(5),
        close: open + cents(1),
        volume: Decimal::from(1000),
        ..OHLCV::default()
    }
}

/// The planted symbol `item` is, `k` of `FAKE<k>`.
fn planted(item: &Subject) -> Option<usize> {
    (item.class() == Some(InstrumentClass::Equity))
        .then(|| planted_key(&item.key()))
        .flatten()
}

/// The planted symbol `key` names, `k` of `FAKE<k>`.
pub fn planted_key(key: &str) -> Option<usize> {
    let k = key.strip_prefix(SYMBOL)?.parse().ok()?;
    (key == drift::symbol(k) && k < drift::SYMBOLS).then_some(k)
}

/// The planted breakouts' shape: each [`BASE`] sessions of a base easing
/// 0.02% a session, then a close 4% over the base's first, its first high in
/// 50 sessions, rising 0.4% a session until the next base opens back at the
/// base's level. Symbol `k` breaks out four sessions after symbol `k - 1`,
/// so one breaks out every fourth session; `FAKEBO00` on the last session.
const BASE: usize = 50;
/// The breakout's session and those rising after it.
const RUN: usize = 30;

/// Sessions since breakout symbol `k`'s base began at session `i`: [`BASE`] on a breakout.
fn breakout_phase(k: usize, i: usize) -> usize {
    let cycle = BASE + RUN;
    let last = drift::sessions().len() - 1;
    (i + BASE + cycle * (drift::BREAKOUTS + 1) - last % cycle - 4 * k) % cycle
}

/// Breakout symbol `k`'s close on session `i`.
fn breakout_close(k: usize, i: usize) -> f64 {
    let base = (50 + 5 * k) as f64;
    match breakout_phase(k, i) {
        p if p < BASE => base * (1.0 - 0.0002 * p as f64),
        p => base * 1.04 * 1.004_f64.powi((p - BASE) as i32),
    }
}

/// The fiscal years each planted symbol files, each known on 15 February
/// of the next; a quarter's is known on the 15th of the second month after
/// it ends, every fourth quarter a loss. From 2011, so ten are known by the
/// planted drift's first session, which a yearly replay ranks on.
const FISCAL_YEARS: std::ops::RangeInclusive<i16> = 2011..=2025;

/// [`drift::VOL`]'s regimes, [`REGIME`] sessions each by turns on each of
/// [`VOL_SESSIONS`], the last session half through a trending one.
/// Trending, it moves 1% a session (up, then down the next time), its
/// implied volatility [`drift::IV`]'s first, pricing far less; quiet, it
/// steps 0.1% back and forth under the second, twice as high.
const REGIME: usize = 100;

/// [`drift::VOL`]'s sessions, from 2010 to 2025, enough for 30 separate
/// 20-session periods of either regime.
static VOL_SESSIONS: LazyLock<Vec<Date>> = LazyLock::new(|| {
    (jiff::civil::date(2010, 1, 4).series(jiff::Span::new().days(1)))
        .take_while(|day| *day <= jiff::civil::date(2025, 12, 31))
        .filter(|day| calendar::session_open_utc(*day).is_some())
        .collect()
});

/// Whether session `i` of [`drift::VOL`] trends, and which trending regime it is in.
fn vol_regime(i: usize) -> (bool, usize) {
    let back = (VOL_SESSIONS.len() - 1 + REGIME * 100 + REGIME / 2 - i) / REGIME;
    (back.is_multiple_of(2), back / 2)
}

/// [`drift::VOL`]'s implied volatility at session `i`'s close.
fn vol_iv(i: usize) -> f64 {
    drift::IV[usize::from(!vol_regime(i).0)]
}

/// [`drift::VOL`]'s closes on every one of [`VOL_SESSIONS`], from 100.
fn vol_closes() -> Vec<f64> {
    let mut close = 100.0;
    (0..VOL_SESSIONS.len())
        .map(|i| {
            close *= match vol_regime(i) {
                (true, n) if n.is_multiple_of(2) => 1.01,
                (true, _) => 1.0 / 1.01,
                (false, _) if i.is_multiple_of(2) => 1.001,
                (false, _) => 1.0 / 1.001,
            };
            close
        })
        .collect()
}

/// How late each of [`drift::SLOW`]'s bars reads answers.
const SLOW_BY: std::time::Duration = std::time::Duration::from_secs(5);

/// The breakout symbol `key` names, `k` of `FAKEBO<k>`.
fn breakout_key(key: &str) -> Option<usize> {
    let k = key.strip_prefix("FAKEBO")?.parse().ok()?;
    (key == drift::breakout(k) && k < drift::BREAKOUTS).then_some(k)
}

/// `item`'s sessions and its close on each, where it is a planted symbol,
/// a planted breakout, [`drift::VOL`] or [`drift::VIX`].
fn scheduled(item: &Subject) -> Option<(&'static [Date], Vec<Decimal>)> {
    if item.class() != Some(InstrumentClass::Equity) {
        return None;
    }
    let key = item.key();
    let (days, closes): (_, Vec<f64>) = match (planted_key(&key), breakout_key(&key)) {
        (Some(k), _) => return Some((drift::sessions(), planted_closes(k))),
        (_, Some(k)) => (
            drift::sessions(),
            (0..drift::sessions().len())
                .map(|i| breakout_close(k, i))
                .collect(),
        ),
        _ if key == drift::VOL => (VOL_SESSIONS.as_slice(), vol_closes()),
        _ if key == drift::VIX => (
            drift::gap_sessions(),
            (0..drift::gap_sessions().len())
                .map(drift::vix_close)
                .collect(),
        ),
        _ => return None,
    };
    Some((days, closes.into_iter().map(cents).collect()))
}

/// Planted symbol `k`'s close on each session: 50 plus 5 per `k`, scaled by
/// its jump of `ln 1.05`, a drift of `ln 1.004` a session, then a straight
/// fall back to the jump's foot; and by a walk of [`wiggle`]s, so the
/// symbols' mean over any span moves as one symbol would.
fn planted_closes(k: usize) -> Vec<Decimal> {
    let (jump, step) = (1.05_f64.ln(), 1.004_f64.ln());
    let top = jump + step * (drift::DRIFT - 1) as f64;
    let mut walk = 0.0;
    (0..drift::sessions().len())
        .map(|i| {
            let p = drift::phase(k, i);
            let level = if p < drift::DRIFT {
                jump + step * p as f64
            } else {
                top * (drift::CYCLE - p) as f64 / (drift::CYCLE - drift::DRIFT + 1) as f64
            };
            walk += wiggle(k, i);
            cents((50 + 5 * k) as f64 * (level + walk).exp())
        })
        .collect()
}

/// Symbol `k`'s walk's step on session `i`, within 0.8% either way: a
/// splitmix64 of both, the same every run.
fn wiggle(k: usize, i: usize) -> f64 {
    let mut z = ((k as u64) << 32 | i as u64).wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    (z as f64 / u64::MAX as f64 - 0.5) * 0.016
}

/// A planted bar opening at `open` and closing at `close`, five cents
/// either way, 1000 shares.
fn bar(time: i64, open: Decimal, close: Decimal) -> OHLCV {
    OHLCV {
        time,
        open,
        high: open.max(close) + Decimal::new(5, 2),
        low: open.min(close) - Decimal::new(5, 2),
        close,
        volume: Decimal::from(1000),
        ..OHLCV::default()
    }
}

/// `dollars` to the cent.
fn cents(dollars: f64) -> Decimal {
    Decimal::from_f64_retain(dollars)
        .expect("a finite price")
        .round_dp(2)
}

/// Bars at `timeframe` opening in `[start, end)` closing at `closes`, one on
/// each of `days`: a day opens at the last close, and its minutes walk there
/// in even steps.
fn session_bars(
    (days, closes): (&[Date], Vec<Decimal>),
    timeframe: Timeframe,
    start: i64,
    end: i64,
) -> Vec<OHLCV> {
    let mut out = Vec::new();
    for (i, &day) in days.iter().enumerate() {
        let (open, close) = (drift::open_utc(day), drift::close_utc(day));
        let (last, now) = (closes[i.saturating_sub(1)], closes[i]);
        if timeframe == Timeframe::Daily {
            out.push(bar(open.div_euclid(86_400) * 86_400, last, now));
        } else if close > start && open < end {
            let minutes = (close - open) / 60;
            let at = |m: i64| last + (now - last) * Decimal::from(m) / Decimal::from(minutes);
            out.extend(
                (0..minutes).map(|m| bar(open + m * 60, at(m).round_dp(2), at(m + 1).round_dp(2))),
            );
        }
    }
    out.retain(|b| (start..end).contains(&b.time));
    out
}

/// The planted gap's bars at `timeframe` opening in `[start, end)`: each
/// minute opens at its [`drift::gap_price`] and closes at the next minute's,
/// five cents either way; a day is its minutes'. The last session stops at
/// [`drift::FORMING_MINUTES`].
fn gap_bars(timeframe: Timeframe, start: i64, end: i64) -> Vec<OHLCV> {
    let days = drift::gap_sessions();
    let mut out = Vec::new();
    for (i, &day) in days.iter().enumerate() {
        let (open, close) = (drift::open_utc(day), drift::close_utc(day));
        let minutes = if i + 1 == days.len() {
            drift::FORMING_MINUTES
        } else {
            (close - open) / 60
        };
        let at = |m: i64| cents(drift::gap_price(i, m));
        let day: Vec<OHLCV> = (0..minutes)
            .map(|m| bar(open + m * 60, at(m), at(m + 1)))
            .collect();
        if timeframe == Timeframe::Daily {
            out.push(OHLCV {
                time: open.div_euclid(86_400) * 86_400,
                high: day.iter().map(|b| b.high).max().expect("a minute"),
                low: day.iter().map(|b| b.low).min().expect("a minute"),
                close: day[day.len() - 1].close,
                ..day[0]
            });
        } else if close > start && open < end {
            out.extend(day);
        }
    }
    out.retain(|b| (start..end).contains(&b.time));
    out
}

/// `ask`'s earnings, statistics or fundamentals rows of a planted symbol,
/// or [`drift::VOL`]'s statistics, inside `[from, to)` by `ts_utc`; `None` for
/// any other ask. A jump's earnings row is reported before that session's
/// open on even jumps, after the prior session's close on odd ones; its
/// statistics rows are stamped at its close. Symbol 0's [`drift::late`]
/// jump also has an `iv_percentile` row stamped [`drift::LATE_BY`] after it.
/// [`drift::VOL`]'s `iv` is stamped at each session's close.
fn planted_rows(ask: &Unit) -> Option<Result<Value, VendorError>> {
    let asked = ask.asked.as_ref()?;
    const NS: i64 = 1_000_000_000;
    let stat = |symbol: &str, stat: &str, price: &str, ts: i64, init: i64| {
        json!({ "symbol": symbol, "ts_utc": ts, "ts_event": ts * NS, "ts_init": init * NS,
            "stat": stat, "price": price })
    };
    let rows: Vec<Value> = if asked.key() == drift::VOL {
        if ask.product != DataProduct::Statistics {
            return None;
        }
        (VOL_SESSIONS.iter().enumerate())
            .map(|(i, &day)| {
                let ts = drift::close_utc(day);
                stat(drift::VOL, "iv", &vol_iv(i).to_string(), ts, ts)
            })
            .collect()
    } else {
        planted_symbol_rows(ask.product, planted(asked)?, stat)?
    };
    // As a vendor: a fundamentals ask of no kind is refused, and one answers its kind's rows alone.
    let kind = match (ask.product == DataProduct::Fundamentals).then(|| read::kind(ask)) {
        Some(Err(refusal)) => return Some(Err(refusal)),
        kind => kind.and_then(Result::ok).map(FundamentalKind::word),
    };
    let (from, to) = (ask.from.unwrap_or(i64::MIN), ask.to.unwrap_or(i64::MAX));
    let rows: Vec<Value> = (rows.into_iter())
        .filter(|row| (from..to).contains(&row["ts_utc"].as_i64().unwrap_or_default()))
        .filter(|row| kind.is_none_or(|kind| row["kind"] == kind))
        .collect();
    Some(Ok(json!({ "rows": rows })))
}

/// Planted symbol `k`'s `product` rows, each statistics row through `stat`;
/// `None` for a product it has none of.
fn planted_symbol_rows(
    product: DataProduct,
    k: usize,
    stat: impl Fn(&str, &str, &str, i64, i64) -> Value,
) -> Option<Vec<Value>> {
    let (symbol, days) = (drift::symbol(k), drift::sessions());
    let item = format!("equity:{symbol}");
    let stat = |name: &str, price: &str, ts: i64, init: i64| stat(&symbol, name, price, ts, init);
    let rows: Vec<Value> = match product {
        DataProduct::Earnings => (drift::jumps(k).enumerate())
            .map(|(n, i)| {
                let (report, timing, known) = if n % 2 == 0 {
                    (days[i], "bmo", drift::open_utc(days[i]) - 7_200)
                } else {
                    (days[i - 1], "amc", drift::close_utc(days[i - 1]) + 3_600)
                };
                json!({ "ts_utc": known, "symbol": symbol, "item": item, "knowable_utc": known,
                    "report_date": report.to_string(), "timing": timing,
                    "fiscal_year": report.year(), "fiscal_period": format!("Q{}", n % 4 + 1),
                    "eps_estimate": "1.00", "eps_actual": "1.10" })
            })
            .collect(),
        DataProduct::Statistics => {
            let late = (k == 0).then(|| {
                let ts = drift::close_utc(days[drift::late()]);
                stat("iv_percentile", "90", ts, ts + drift::LATE_BY)
            });
            (drift::jumps(k))
                .flat_map(|i| {
                    let ts = drift::close_utc(days[i]);
                    [stat("iv", "0.45", ts, ts), stat("iv_rank", "85", ts, ts)]
                })
                .chain(late)
                .collect()
        }
        DataProduct::Fundamentals => fundamentals(k, &symbol, &item),
        _ => return None,
    };
    Some(rows)
}

/// Planted symbol `k`'s [`drift::quality`]: each fiscal year's ratios and
/// net income, known on 15 February after it, its loss years the latest,
/// and each quarter's net income, known on the 15th of the second month
/// after it ends, every fourth a loss.
fn fundamentals(k: usize, symbol: &str, item: &str) -> Vec<Value> {
    let q = drift::quality(k);
    let known = |year: i16, month: i8| {
        (jiff::civil::date(year, month, 15).at(21, 0, 0, 0))
            .in_tz("UTC")
            .expect("a date in range")
            .timestamp()
            .as_second()
    };
    let row = |year: i16,
               month: i8,
               quarter: Option<i8>,
               kind: &str,
               line: &str,
               value: f64,
               unit: &str| {
        let period = match (kind, quarter) {
            ("ratios", _) => "ttm",
            (_, Some(_)) => "quarterly",
            (_, None) => "annual",
        };
        let ends = quarter.map_or(jiff::civil::date(year, 12, 31), |q| {
            jiff::civil::date(year, q * 3, 1).last_of_month()
        });
        let at = known(year + i16::from(month < 3), month);
        json!({ "ts_utc": at, "symbol": symbol, "item": item, "knowable_utc": at, "kind": kind,
            "period": period, "period_end_date": ends.to_string(), "fiscal_year": year,
            "fiscal_quarter": quarter, "line": line, "value": format!("{value:.2}"), "unit": unit })
    };
    let years: Vec<i16> = FISCAL_YEARS.collect();
    let mut rows = Vec::new();
    for (back, &year) in years.iter().rev().enumerate() {
        let profit = if back < q.losses { -1.0 } else { 1.0 };
        rows.extend([
            row(
                year,
                2,
                None,
                "income",
                "consolidated_net_income_loss",
                profit * (1 + k) as f64 * 1e6,
                "usd",
            ),
            row(
                year,
                2,
                None,
                "ratios",
                "return_on_equity",
                q.roe,
                "percent",
            ),
            row(
                year,
                2,
                None,
                "ratios",
                "debt_to_equity",
                q.debt_to_equity,
                "ratio",
            ),
            row(
                year,
                2,
                None,
                "ratios",
                "operating_margin",
                q.operating_margin,
                "percent",
            ),
            row(year, 2, None, "ratios", "pe", q.pe, "ratio"),
        ]);
        for quarter in 1..=4 {
            let loss = if quarter == 4 { -0.05 } else { 0.25 };
            let month = (quarter * 3 + 2 - 1) % 12 + 1;
            rows.push(row(
                year,
                month,
                Some(quarter),
                "income",
                "consolidated_net_income_loss",
                loss * 1e6,
                "usd",
            ));
        }
    }
    rows
}

/// [`SYMBOL`]'s or a planted symbol's bars at `timeframe` opening in `[start, end)`.
fn bars(
    item: &Subject,
    timeframe: Timeframe,
    start: i64,
    end: i64,
) -> Result<Vec<OHLCV>, BrokerageError> {
    let equity = item.class() == Some(InstrumentClass::Equity);
    let scheduled = scheduled(item);
    let gap = equity && item.key() == drift::GAP;
    if gap || scheduled.is_some() {
        return match (timeframe, scheduled) {
            (Timeframe::OneMinute | Timeframe::Daily, Some(scheduled)) => {
                Ok(session_bars(scheduled, timeframe, start, end))
            }
            (Timeframe::OneMinute | Timeframe::Daily, None) => Ok(gap_bars(timeframe, start, end)),
            (other, _) => Err(BrokerageError::Unsupported(format!(
                "fake serves 1m and D, not {other:?}"
            ))),
        };
    }
    if !equity || (item.key() != SYMBOL && item.key() != drift::SLOW) {
        return Err(BrokerageError::NotFound(format!(
            "fake lists {SYMBOL}, FAKE00 to FAKE{:02}, FAKEBO00 to FAKEBO{:02}, {}, {}, {} and {}, not {item}",
            drift::SYMBOLS - 1,
            drift::BREAKOUTS - 1,
            drift::GAP,
            drift::VOL,
            drift::VIX,
            drift::SLOW
        )));
    }
    let day = |t: i64| {
        jiff::Timestamp::from_second(t)
            .expect("a second in range")
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .date()
    };
    let (mut date, last) = (day(start), day(end));
    let mut out = Vec::new();
    while date <= last {
        let (open, close) = (
            calendar::session_open_utc(date),
            calendar::session_end_utc(date),
        );
        if let (Some(open), Some(close)) = (open, close) {
            let opens: Vec<i64> = match timeframe {
                Timeframe::OneMinute => (open.as_second()..close.as_second()).step_by(60).collect(),
                Timeframe::Daily => vec![open.as_second().div_euclid(86_400) * 86_400],
                other => {
                    return Err(BrokerageError::Unsupported(format!(
                        "fake serves 1m and D, not {other:?}"
                    )));
                }
            };
            out.extend(
                opens
                    .into_iter()
                    .filter(|t| (start..end).contains(t))
                    .map(price),
            );
        }
        date = date.tomorrow().expect("a date in range");
    }
    Ok(out)
}

/// The version its own product's rows state: its manifest's.
static VERSION: LazyLock<String> = LazyLock::new(|| {
    use taji_plugin::Plugin;
    Fake.manifest().version
});

/// `ask`'s `fake.levels` rows by `ts_utc` inside `[from, to)`: [`drift::levels`]
/// of [`drift::GAP`], [`drift::live_levels`] of [`SYMBOL`]; none of any other.
fn levels(ask: &Unit) -> Value {
    let key = (ask.asked.as_ref())
        .filter(|item| item.class() == Some(InstrumentClass::Equity))
        .map(Subject::key);
    let planted: Vec<drift::Levels> = match key.as_deref() {
        Some(drift::GAP) => (0..drift::gap_sessions().len())
            .map(drift::levels)
            .collect(),
        Some(SYMBOL) => drift::live_levels().to_vec(),
        _ => return json!({ "rows": [] }),
    };
    let (from, to) = (ask.from.unwrap_or(i64::MIN), ask.to.unwrap_or(i64::MAX));
    let price = |dollars: f64| Value::String(cents(dollars).to_string());
    let rows: Vec<Value> = (planted.into_iter())
        .filter(|row| (from..to).contains(&row.ts_utc))
        .map(|row| {
            json!({ "ts_utc": row.ts_utc, "knowable_utc": row.knowable_utc,
                "spot": price(row.spot), "net": row.net, "call_wall": price(row.call_wall),
                "put_wall": price(row.put_wall), "recorded": false, "version": *VERSION,
                "stated": false })
        })
        .collect();
    json!({ "rows": rows })
}

/// A planted symbol's `quotes` tail: `limit` quotes, one on each of the last
/// `limit` seconds before `to`, at [`QUOTE`]'s bid and ask; none of any other
/// symbol.
fn quote_tail(ask: &Unit) -> Value {
    let (Some(item), Some(to), Some(limit)) = (ask.asked.as_ref(), ask.to, ask.limit) else {
        return json!({ "rows": [] });
    };
    let Some(_) = planted(item) else {
        return json!({ "rows": [] });
    };
    let key = item.key();
    let of = (key.as_str(), InstrumentClass::Equity, provider());
    let [bid, ask, _] = QUOTE.map(|c| Decimal::new(c, 2));
    let quotes = (1..=limit as i64).rev().map(|back| {
        let at = (to - back) * 1_000_000_000;
        ticks::quote_tick(
            of,
            [Some(bid), Some(ask), None, None],
            (Some(at), at),
            Some(false),
        )
    });
    json!({ "rows": ticks::span_rows(of, DataProduct::Quotes, quotes) })
}

static CAP: ProviderCap = ProviderCap {
    classes: &[InstrumentClass::Equity],
    // 5m is the hub's fold of the 1m tier: `native` names none.
    intervals: &[Interval::OneMinute, Interval::FiveMinute, Interval::Daily],
    first: &[],
    narrowed: &[],
    depth: &[],
    adjustments: &[
        Adjustment::Raw,
        Adjustment::Split,
        Adjustment::SplitSpinoff,
        Adjustment::SplitDividendSpinoff,
    ],
    volumeless: &[],
    cost: CostClass::Free,
    rate_per_min: 60,
    native: &[],
    clip_s: &[],
    basisless: false,
    forms_day: false,
};

static FACTS: Facts = Facts {
    id: ID,
    seat: taji_plugin::vendor::Seat::Keyless,
    reads: &[
        (InstrumentClass::Equity, DataProduct::Bars, Span::History),
        (InstrumentClass::Equity, DataProduct::Bars, Span::Live),
        (InstrumentClass::Equity, DataProduct::Quotes, Span::Now),
        (InstrumentClass::Equity, DataProduct::Quotes, Span::Live),
        (InstrumentClass::Equity, DataProduct::Quotes, Span::History),
        (InstrumentClass::Equity, DataProduct::Trades, Span::Live),
        (InstrumentClass::Equity, DataProduct::Depth, Span::Live),
        (InstrumentClass::Equity, DataProduct::Status, Span::Live),
        (InstrumentClass::Equity, DataProduct::Imbalance, Span::Live),
        (InstrumentClass::Equity, DataProduct::Statistics, Span::Live),
        (InstrumentClass::Equity, DataProduct::Trades, Span::History),
        (InstrumentClass::Equity, DataProduct::Depth, Span::History),
        (
            InstrumentClass::Equity,
            DataProduct::Instrument,
            Span::History,
        ),
        (InstrumentClass::Equity, DataProduct::Search, Span::History),
        (
            InstrumentClass::Equity,
            DataProduct::Screener,
            Span::History,
        ),
        (InstrumentClass::Equity, DataProduct::Status, Span::History),
        (
            InstrumentClass::Equity,
            DataProduct::Statistics,
            Span::History,
        ),
        (
            InstrumentClass::Equity,
            DataProduct::Imbalance,
            Span::History,
        ),
        (InstrumentClass::Option, DataProduct::Chains, Span::History),
        (InstrumentClass::Option, DataProduct::Quotes, Span::Now),
        (InstrumentClass::Equity, DataProduct::Filings, Span::History),
        (
            InstrumentClass::Equity,
            DataProduct::FilingSections,
            Span::History,
        ),
        (
            InstrumentClass::Equity,
            DataProduct::Fundamentals,
            Span::History,
        ),
        (
            InstrumentClass::Equity,
            DataProduct::ExecutiveComp,
            Span::History,
        ),
        (
            InstrumentClass::Equity,
            DataProduct::InsiderTrades,
            Span::History,
        ),
        (
            InstrumentClass::Equity,
            DataProduct::OwnershipStakes,
            Span::History,
        ),
        (
            InstrumentClass::Equity,
            DataProduct::Holdings,
            Span::History,
        ),
        (InstrumentClass::Equity, DataProduct::News, Span::History),
        (
            InstrumentClass::Equity,
            DataProduct::Earnings,
            Span::History,
        ),
        (
            InstrumentClass::Equity,
            DataProduct::CorporateActions,
            Span::History,
        ),
        (InstrumentClass::Equity, DataProduct::Ipos, Span::History),
    ],
    fills: &[
        (
            InstrumentClass::Equity,
            DataProduct::Trades,
            &["size", "delayed"],
        ),
        (
            InstrumentClass::Option,
            DataProduct::Chains,
            &["bid", "ask", "last", "volume", "open_interest"],
        ),
    ],
    unclassed: &[
        (DataProduct::Ipos, Span::History),
        (DataProduct::Economic, Span::History),
    ],
    words: &[
        (DataProduct::Fundamentals, Span::History, "kind"),
        (DataProduct::Screener, Span::History, "scan"),
    ],
    own_details: &[InstrumentClass::Equity],
    kinds: &[FundamentalKind::Income, FundamentalKind::Ratios],
    releases: Some(Role::Calendar(&[("cpi.mom", &["Fake Index MoM"])])),
    permits: 4,
    bars_cap: Some(&CAP),
    rows: filings::rows,
    ..Facts::NONE
};

/// [`FACTS`] and its reads of [`LEVELS`], leaked once: a compiled-in
/// plugin's product is registered before its `build`.
fn facts() -> &'static Facts {
    static WITH_LEVELS: OnceLock<&'static Facts> = OnceLock::new();
    WITH_LEVELS.get_or_init(|| {
        let levels = DataProduct::of_wire(LEVELS).expect("registered before build");
        let reads: Vec<_> = (FACTS.reads.iter().copied())
            .chain([
                (InstrumentClass::Equity, levels, Span::History),
                (InstrumentClass::Equity, levels, Span::Live),
            ])
            .collect();
        Box::leak(Box::new(Facts {
            reads: Box::leak(reads.into_boxed_slice()),
            ..FACTS
        }))
    })
}

struct Bars;

impl HistoricalData for Bars {
    fn get_bars(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<OHLCV>, BrokerageError>> + Send + '_>> {
        let slow = item.key() == drift::SLOW;
        let silent = item.key() == drift::SILENT;
        let bars = bars(item, timeframe, start, end);
        Box::pin(async move {
            if slow {
                tokio::time::sleep(SLOW_BY).await;
            }
            if silent {
                std::future::pending::<()>().await;
            }
            bars
        })
    }

    /// The fake has no corporate actions, so every basis is the same bars.
    fn get_bars_adjusted(
        &self,
        item: &Subject,
        timeframe: Timeframe,
        start: i64,
        end: i64,
        _adjustment: Adjustment,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<OHLCV>, BrokerageError>> + Send + '_>> {
        self.get_bars(item, timeframe, start, end)
    }
}

struct Market;

#[taji_plugin::async_trait]
impl Source for Market {
    fn facts(&self) -> &'static Facts {
        facts()
    }

    fn seat(&self, _cx: &Cx) -> Option<Seated> {
        Some(Seated {
            history: Some(Arc::new(Bars)),
            live: Some(Arc::new(crate::live::Bars::default())),
            kept: true,
        })
    }

    async fn probe(&self, _cx: &Cx) -> Option<Plan> {
        None
    }

    async fn quote(
        &self,
        _cx: &Cx,
        item: &Subject,
        _words: &Words,
        now: i64,
    ) -> Result<Pair, VendorError> {
        if item.class() != Some(InstrumentClass::Equity) || item.key() != SYMBOL {
            return Err(VendorError::NoSource(format!(
                "fake quotes {SYMBOL} alone, not {item}"
            )));
        }
        let of = (SYMBOL, InstrumentClass::Equity, provider());
        let [bid, ask, last] = QUOTE.map(|c| Decimal::new(c, 2));
        let quote = ticks::quote_tick(
            of,
            [Some(bid), Some(ask), None, None],
            (Some(now), now),
            Some(false),
        );
        let trade = ticks::trade_tick(of, (last, None), (Some(now), now), Some(false));
        Ok((quote, trade))
    }

    async fn details(&self, _cx: &Cx, _item: &Subject, _now: i64) -> Result<Vec<Details>, String> {
        Ok(vec![reference::details()])
    }

    async fn read(&self, _cx: &Cx, ask: &Unit) -> Result<Value, VendorError> {
        if ask.product.wire() == LEVELS {
            return Ok(levels(ask));
        }
        if ask.product == DataProduct::Quotes && ask.from.is_none() && ask.limit.is_some() {
            return Ok(quote_tail(ask));
        }
        if let Some(rows) = planted_rows(ask) {
            return rows;
        }
        match ask.product {
            DataProduct::Chains => chains::read(ask),
            p if reference::SERVES.contains(&p) => reference::read(ask),
            _ => filings::read(ask).unwrap_or_else(|| book::read(ask)),
        }
    }

    async fn quote_legs(
        &self,
        _cx: &Cx,
        rows: &mut [ChainRow],
    ) -> Result<Option<&'static str>, VendorError> {
        chains::quote_legs(rows);
        Ok(None)
    }

    fn open_ticks(&self, cx: &Cx, ask: &TickAsk, tx: TickTx) -> Result<AbortHandle, VendorError> {
        crate::live::open_ticks(cx, ask, tx)
    }
}
