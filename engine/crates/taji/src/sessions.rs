//! `taji.sessions`: one row per symbol per regular session, the gap and the
//! prior session's, week's, month's and swing levels, each stamped at the
//! latest instant its inputs were knowable (`milestones/sessions-design.md`
//! § The knowable rule). [`rows`] and [`fold`] are pure; the compiled-in
//! plugin `taji` ([`Sessions`]) owns the product and reads their bars
//! through the kernel's hub; its source serves `taji.paths`
//! ([`crate::path_bands`]) too.

use std::sync::{Arc, OnceLock};

use jiff::civil::Date;
use jiff::tz::TimeZone;
use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;
use serde_json::{Value, json};
use taji_brokerage::calendar::SessionCalendar;
use taji_brokerage::{DataProduct, EquitySession, InstrumentClass, Lane, Subject};
use taji_indicators::atr;
use taji_plugin::vendor::{Facts, Plan, READ, Seated, Span, Unit, VendorError};
use taji_plugin::{Build, Cx, Manifest};
use taji_trading::hub::HistoryPlane;
use taji_types::{OHLCV, Timeframe};

/// Session bars a row reads back, at most.
const DEPTH: usize = 250;
/// Sessions each side a swing high (low) must exceed.
const SWING: usize = 5;

/// One regular session's range.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SessionBar {
    pub date: Date,
    pub open: Decimal,
    pub high: Decimal,
    pub low: Decimal,
    pub close: Decimal,
}

/// Session `date`'s first regular bar at tier `bar`: its open and its store instant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct First {
    pub date: Date,
    pub open: Decimal,
    pub knowable_utc: i64,
}

/// One `taji.sessions` row; instants are UTC seconds.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub ts_utc: i64,
    pub knowable_utc: i64,
    pub open: Decimal,
    pub prior_close: Decimal,
    pub prior_high: Decimal,
    pub prior_low: Decimal,
    pub week_high: Option<Decimal>,
    pub week_low: Option<Decimal>,
    pub month_high: Option<Decimal>,
    pub month_low: Option<Decimal>,
    pub swing_above: Option<Decimal>,
    pub swing_below: Option<Decimal>,
    pub gap_pct: f64,
    pub gap_atr: Option<f64>,
    /// `above`, `below` or `inside` the prior session's range.
    pub outside: &'static str,
    pub basis: String,
}

/// `cal`'s session bars from `bars` (ascending): on a calendar with no Globex
/// hours its `D` bars as given; on a Globex one its regular intraday bars folded
/// per [`SessionCalendar::session`], so a Globex bar never reaches a row.
#[must_use]
pub fn fold(cal: SessionCalendar, bars: &[OHLCV]) -> Vec<SessionBar> {
    let mut out: Vec<SessionBar> = Vec::new();
    for b in bars {
        let Ok(ts) = jiff::Timestamp::from_second(b.time) else {
            continue;
        };
        let date = if cal.globex().is_none() {
            ts.to_zoned_datetime(TimeZone::UTC).date()
        } else {
            ts.to_zoned_datetime(ny()).date()
        };
        let Some(session) = cal.session(date) else {
            continue;
        };
        if cal.globex().is_some() && !(session.open <= ts && ts < session.close) {
            continue;
        }
        match out.last_mut() {
            Some(last) if last.date == date => {
                last.high = last.high.max(b.high);
                last.low = last.low.min(b.low);
                last.close = b.close;
            }
            _ => out.push(SessionBar {
                date,
                open: b.open,
                high: b.high,
                low: b.low,
                close: b.close,
            }),
        }
    }
    out
}

/// One row per `firsts` entry (ascending, as `prior`) that has a prior session
/// bar and is a session of `cal`; anything else has no row.
#[must_use]
pub fn rows(cal: SessionCalendar, prior: &[SessionBar], firsts: &[First], basis: &str) -> Vec<Row> {
    firsts
        .iter()
        .filter_map(|first| row(cal, prior, first, basis))
        .collect()
}

fn row(cal: SessionCalendar, prior: &[SessionBar], first: &First, basis: &str) -> Option<Row> {
    let session = cal.session(first.date)?;
    let end = prior.partition_point(|b| b.date < first.date);
    let back = &prior[end.saturating_sub(DEPTH)..end];
    let last = back.last()?;
    let prior_close_utc = cal.session(last.date)?.close.as_second();
    let open = first.open;

    let monday = first
        .date
        .checked_sub(jiff::Span::new().days(first.date.weekday().to_monday_zero_offset()))
        .ok()?;
    let week = range(
        back,
        monday.checked_sub(jiff::Span::new().days(7)).ok()?,
        monday,
    );
    let month_start = first.date.first_of_month();
    let month = range(
        back,
        month_start.yesterday().ok()?.first_of_month(),
        month_start,
    );

    let (highs, lows) = swings(back);
    let swing_above = highs.into_iter().filter(|h| *h > open).min();
    let swing_below = lows.into_iter().filter(|l| *l < open).max();

    let gap = (open - last.close).to_f64()?;
    let outside = if open > last.high {
        "above"
    } else if open < last.low {
        "below"
    } else {
        "inside"
    };
    Some(Row {
        ts_utc: session.open.as_second(),
        knowable_utc: prior_close_utc.max(first.knowable_utc),
        open,
        prior_close: last.close,
        prior_high: last.high,
        prior_low: last.low,
        week_high: week.map(|(h, _)| h),
        week_low: week.map(|(_, l)| l),
        month_high: month.map(|(h, _)| h),
        month_low: month.map(|(_, l)| l),
        swing_above,
        swing_below,
        gap_pct: gap / last.close.to_f64()? * 100.0,
        gap_atr: atr_at_last(back).map(|atr| gap / atr),
        outside,
        basis: basis.to_owned(),
    })
}

/// The high and low of `bars` dated `from..to`; `None` when none is.
fn range(bars: &[SessionBar], from: Date, to: Date) -> Option<(Decimal, Decimal)> {
    bars.iter()
        .filter(|b| from <= b.date && b.date < to)
        .fold(None, |acc, b| match acc {
            None => Some((b.high, b.low)),
            Some((h, l)) => Some((b.high.max(h), b.low.min(l))),
        })
}

/// Confirmed swing highs and lows of `bars`: beyond the [`SWING`] sessions each
/// side, all of them inside `bars`.
fn swings(bars: &[SessionBar]) -> (Vec<Decimal>, Vec<Decimal>) {
    let (mut highs, mut lows) = (Vec::new(), Vec::new());
    for s in SWING..bars.len().saturating_sub(SWING) {
        let sides = || bars[s - SWING..s].iter().chain(&bars[s + 1..=s + SWING]);
        if sides().all(|b| b.high < bars[s].high) {
            highs.push(bars[s].high);
        }
        if sides().all(|b| b.low > bars[s].low) {
            lows.push(bars[s].low);
        }
    }
    (highs, lows)
}

/// ATR(14, RMA) of `bars` at its last bar; `None` before it is valid.
fn atr_at_last(bars: &[SessionBar]) -> Option<f64> {
    let f = |pick: fn(&SessionBar) -> Decimal| -> Vec<f64> {
        bars.iter()
            .map(|b| pick(b).to_f64().unwrap_or(f64::NAN))
            .collect()
    };
    let (high, low, close) = (f(|b| b.high), f(|b| b.low), f(|b| b.close));
    let input = taji_indicators::Bars {
        high: &high,
        low: &low,
        close: &close,
        ..Default::default()
    };
    let atr = *atr::compute(&input, &close, &atr::Params::default())[0].last()?;
    atr.is_finite().then_some(atr)
}

fn ny() -> TimeZone {
    TimeZone::get("America/New_York").expect("tzdb has America/New_York")
}

/// The provider of the source `taji`.
#[must_use]
pub fn provider() -> taji_brokerage::ProviderId {
    taji_brokerage::ProviderId::register("taji").expect("a provider id")
}

/// The kernel's own plugin's id, which no switch turns off.
pub const ID: &str = "taji";

/// The compiled-in plugin `taji`, whose source serves `taji.sessions` and
/// `taji.paths`.
#[derive(Default)]
pub struct Sessions;

impl taji_plugin::Plugin for Sessions {
    fn manifest(&self) -> Manifest {
        Manifest::parse(include_str!("sessions.toml"))
    }

    fn build(&self, b: &mut Build) {
        let hub = (b.native())
            .and_then(|door| door.downcast::<crate::native::Native>().ok())
            .expect("a compiled-in plugin is handed the kernel's door");
        let manifest = self.manifest();
        let facts = facts(&manifest);
        let version: &'static str = Box::leak(manifest.version.into_boxed_str());
        b.source(move || Source {
            native: hub.clone(),
            facts,
            version,
        });
    }
}

/// The source's facts off its manifest row, leaked once per process: the
/// product is registered before the first `build`.
fn facts(m: &Manifest) -> &'static Facts {
    static FACTS: OnceLock<&'static Facts> = OnceLock::new();
    FACTS.get_or_init(|| {
        let reads: Vec<_> = (m.sources.iter())
            .flat_map(|s| s.reads.iter().flatten())
            .map(|r| {
                let class = InstrumentClass::of_wire(&r.class).expect("a class word");
                let product = DataProduct::of_wire(&r.product).expect("registered before build");
                let span = match r.span.as_str() {
                    "live" => Span::Live,
                    _ => Span::History,
                };
                (class, product, span)
            })
            .collect();
        Box::leak(Box::new(Facts {
            id: "taji",
            reads: Box::leak(reads.into_boxed_slice()),
            derives_from: &[DataProduct::Bars],
            ..Facts::NONE
        }))
    })
}

struct Source {
    native: Arc<crate::native::Native>,
    facts: &'static Facts,
    version: &'static str,
}

#[async_trait::async_trait]
impl taji_plugin::vendor::Source for Source {
    fn facts(&self) -> &'static Facts {
        self.facts
    }

    fn seat(&self, _: &Cx) -> Option<Seated> {
        Some(Seated {
            history: None,
            live: None,
            kept: true,
        })
    }

    async fn probe(&self, _: &Cx) -> Option<Plan> {
        None
    }

    /// `{rows}` of the asked symbol's sessions opening in `[from, to)`, or
    /// with no `from` the newest before `to`; its bars read on the read's lane.
    /// A `taji.paths` read's, [`crate::path_bands::served`] off every desk.
    async fn read(&self, _: &Cx, unit: &Unit) -> Result<Value, VendorError> {
        if unit.product.wire() == crate::path_bands::PRODUCT {
            let desks: Vec<_> = (self.native.desk_dirs().into_iter())
                .map(|(_, dir)| dir)
                .collect();
            let now = taji_types::clock::now().as_second();
            return crate::path_bands::served(&desks, unit, now, self.version);
        }
        let item = (unit.asked.clone())
            .ok_or_else(|| VendorError::Config("taji.sessions reads one symbol".into()))?;
        let bar = unit.words.get("bar").map_or("1m", String::as_str);
        let tier = Timeframe::from_word(bar)
            .ok_or_else(|| VendorError::Config(format!("bar {bar}: not a tier")))?;
        let lane = READ.try_with(|r| r.lane).unwrap_or(Lane::Interactive);
        let now = taji_types::clock::now().as_second();
        let span = (unit.from, unit.to.unwrap_or(now));
        let hub = self.native.hub();
        let version = self.version;
        let rows = tokio::task::spawn_blocking(move || {
            session_rows(&*hub, &item, tier, span, (lane, now))
        })
        .await
        .map_err(|e| VendorError::Vendor(format!("taji.sessions: {e}")))??;
        let rows: Vec<Value> = rows.iter().map(|r| row_json(r, version)).collect();
        Ok(json!({ "rows": rows }))
    }
}

/// How far before the first session asked the session bars are read: past
/// [`DEPTH`] sessions.
const BACK_S: i64 = 400 * 86_400;
/// How far before `to` a read with no `from` looks for the newest session.
const NEWEST_S: i64 = 10 * 86_400;

/// `item`'s rows for sessions opening in `[from, to)` (no `from`: the newest
/// before `to`), off the hub's bars: its session bars (an equity's `D`, a
/// Globex calendar's `30m` regular) and its first regular bar at `tier`.
///
/// # Errors
/// A bars read's refusal in the wire's words; an equity whose two reads state
/// different adjustments, naming both.
fn session_rows(
    hub: &dyn HistoryPlane,
    item: &Subject,
    tier: Timeframe,
    (from, to): (Option<i64>, i64),
    (lane, now): (Lane, i64),
) -> Result<Vec<Row>, VendorError> {
    let class = item
        .class()
        .ok_or_else(|| VendorError::Config(format!("{item}: taji.sessions reads an instrument")))?;
    let cal = SessionCalendar::of_item(item)
        .ok_or_else(|| VendorError::Config(format!("{item}: no session calendar")))?;
    let start = from.unwrap_or(to - NEWEST_S);
    let read = |tf: Timeframe, session: Option<EquitySession>, from: i64| {
        let g = taji_brokerage::Get {
            timeframe: Some(tf),
            session,
            ..taji_brokerage::Get::new(DataProduct::Bars, vec![item.clone()], to)
        };
        crate::watches::read_span(&g, (None, lane), from, hub, now)
            .map(|(bars, basis, ..)| (bars, basis))
            .map_err(|unread| VendorError::NoSource(unread.why))
    };
    let regular = Some(EquitySession::Regular);
    let (prior, prior_basis) = match cal.globex() {
        None => read(Timeframe::Daily, None, start - BACK_S)?,
        Some(_) => read(Timeframe::ThirtyMinute, regular, start - BACK_S)?,
    };
    let (bars, first_basis) = read(tier, regular, start)?;
    let basis = if class == InstrumentClass::Future {
        "raw".to_string()
    } else if prior_basis == first_basis {
        prior_basis.unwrap_or_else(|| "raw".into())
    } else {
        let said = |b: Option<String>| b.unwrap_or_else(|| "none".into());
        return Err(VendorError::Vendor(format!(
            "{item}: its D bars are on adjustment {} and its {tier} bars on {}: taji.sessions reads one",
            said(prior_basis),
            said(first_basis)
        )));
    };
    let symbol = item.key();
    let mut firsts: Vec<First> = Vec::new();
    for b in &bars {
        let Some(session) = jiff::Timestamp::from_second(b.time)
            .ok()
            .and_then(|ts| taji_brokerage::calendar::session_at(cal, ts))
        else {
            continue;
        };
        let inside = session.open.as_second() <= b.time && b.time < session.close.as_second();
        if inside && firsts.last().is_none_or(|f| f.date != session.date) {
            firsts.push(First {
                date: session.date,
                open: b.open,
                knowable_utc: taji_trading::hub::store::knowable::bar(
                    tier,
                    &symbol,
                    class,
                    EquitySession::Regular,
                    b.time,
                ),
            });
        }
    }
    let mut out: Vec<Row> = rows(cal, &fold(cal, &prior), &firsts, &basis)
        .into_iter()
        .filter(|r| start <= r.ts_utc && r.ts_utc < to)
        .collect();
    if from.is_none() {
        out = out.pop().into_iter().collect();
    }
    Ok(out)
}

/// `r` as its product's row object, the kernel's columns included.
fn row_json(r: &Row, version: &str) -> Value {
    let price = |d: Decimal| Value::String(d.to_string());
    let maybe = |d: Option<Decimal>| d.map_or(Value::Null, price);
    json!({
        "ts_utc": r.ts_utc,
        "open": price(r.open),
        "prior_close": price(r.prior_close),
        "prior_high": price(r.prior_high),
        "prior_low": price(r.prior_low),
        "week_high": maybe(r.week_high),
        "week_low": maybe(r.week_low),
        "month_high": maybe(r.month_high),
        "month_low": maybe(r.month_low),
        "swing_above": maybe(r.swing_above),
        "swing_below": maybe(r.swing_below),
        "gap_pct": r.gap_pct,
        "gap_atr": r.gap_atr,
        "outside": r.outside,
        "basis": r.basis,
        "knowable_utc": r.knowable_utc,
        "recorded": false,
        "version": version,
        "stated": false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;
    use taji_brokerage::calendar::sessions;

    fn d(v: i64) -> Decimal {
        Decimal::from(v)
    }

    /// Every US-equities session `from..=to`, high 110, low 90, close 100.
    fn equity_bars(from: Date, to: Date) -> Vec<SessionBar> {
        sessions(SessionCalendar::UsEquities, from, to)
            .into_iter()
            .map(|s| SessionBar {
                date: s.date,
                open: d(100),
                high: d(110),
                low: d(90),
                close: d(100),
            })
            .collect()
    }

    fn set(bars: &mut [SessionBar], on: Date, f: impl FnOnce(&mut SessionBar)) {
        f(bars.iter_mut().find(|b| b.date == on).expect("a session"));
    }

    fn first(on: Date, open: i64) -> First {
        First {
            date: on,
            open: d(open),
            knowable_utc: et(on, 9, 31),
        }
    }

    fn et(on: Date, h: i8, m: i8) -> i64 {
        on.at(h, m, 0, 0)
            .to_zoned_datetime(ny())
            .unwrap()
            .timestamp()
            .as_second()
    }

    fn one(prior: &[SessionBar], f: First) -> Row {
        let mut out = rows(SessionCalendar::UsEquities, prior, &[f], "split");
        assert_eq!(out.len(), 1, "one row");
        out.remove(0)
    }

    fn bar(time: i64, open: i64, high: i64, low: i64, close: i64) -> OHLCV {
        OHLCV {
            time,
            open: d(open),
            high: d(high),
            low: d(low),
            close: d(close),
            ..OHLCV::default()
        }
    }

    #[test]
    fn a_row_holds_the_prior_session_the_gap_and_the_later_stamp() {
        let mut prior = equity_bars(date(2026, 2, 2), date(2026, 3, 3));
        let early = First {
            knowable_utc: 0,
            ..first(date(2026, 3, 4), 100)
        };
        assert_eq!(
            one(&prior, early).knowable_utc,
            et(date(2026, 3, 3), 16, 0),
            "the prior close is later than the first bar's instant"
        );
        set(&mut prior, date(2026, 3, 3), |b| {
            b.high = d(120);
            b.low = d(95);
            b.close = d(118);
        });
        let r = one(&prior, first(date(2026, 3, 4), 125));
        assert_eq!(r.ts_utc, et(date(2026, 3, 4), 9, 30));
        assert_eq!(r.knowable_utc, et(date(2026, 3, 4), 9, 31));
        assert_eq!(
            (r.open, r.prior_close, r.prior_high, r.prior_low),
            (d(125), d(118), d(120), d(95))
        );
        assert!((r.gap_pct - 7.0 / 118.0 * 100.0).abs() < 1e-12);
        assert_eq!((r.outside, r.basis.as_str()), ("above", "split"));
        assert_eq!(one(&prior, first(date(2026, 3, 4), 90)).outside, "below");
        assert_eq!(one(&prior, first(date(2026, 3, 4), 100)).outside, "inside");
    }

    #[test]
    fn the_week_and_month_before() {
        let mut prior = equity_bars(date(2025, 12, 1), date(2026, 3, 3));
        let mut plant = |on, high, low| {
            set(&mut prior, on, |b| {
                b.high = d(high);
                b.low = d(low);
            });
        };
        plant(date(2026, 2, 25), 150, 70); // prior week and month
        plant(date(2026, 2, 3), 155, 80); // prior month
        plant(date(2026, 3, 2), 160, 60); // D's own week
        plant(date(2026, 1, 15), 170, 50); // two months back
        let r = one(&prior, first(date(2026, 3, 4), 100));
        assert_eq!((r.week_high, r.week_low), (Some(d(150)), Some(d(70))));
        assert_eq!((r.month_high, r.month_low), (Some(d(155)), Some(d(70))));
    }

    #[test]
    fn a_row_reads_the_history_there_is_up_to_its_depth() {
        let cal = SessionCalendar::UsEquities;
        let prior = equity_bars(date(2026, 3, 2), date(2026, 3, 4));
        for (case, prior, firsts) in [
            (
                "no session before it",
                &prior[..],
                vec![first(date(2026, 3, 2), 100)],
            ),
            ("no bars", &prior[..0], vec![first(date(2026, 3, 5), 100)]),
            ("no first", &prior[..], vec![]),
            ("a Saturday", &prior[..], vec![first(date(2026, 3, 7), 100)]),
        ] {
            assert!(
                rows(cal, prior, &firsts, "split").is_empty(),
                "{case}: no row"
            );
        }

        let r = one(&prior, first(date(2026, 3, 5), 100));
        assert_eq!(r.prior_close, d(100));
        assert_eq!((r.week_high, r.week_low), (None, None));
        assert_eq!((r.month_high, r.month_low), (None, None));
        assert_eq!((r.swing_above, r.swing_below), (None, None));
        assert_eq!(r.gap_atr, None);

        let mut prior = equity_bars(date(2025, 1, 2), date(2026, 3, 3));
        assert!(prior.len() > DEPTH + SWING);
        let before = one(&prior, first(date(2026, 3, 4), 100));
        let n = prior.len();
        prior[n - DEPTH - 1].high = d(1000);
        prior[n - DEPTH - 1].low = d(1);
        assert_eq!(
            one(&prior, first(date(2026, 3, 4), 100)),
            before,
            "a session past the depth is not read"
        );
    }

    #[test]
    fn gap_atr_is_atr_compute_at_the_prior_session() {
        let mut prior = equity_bars(date(2026, 1, 2), date(2026, 2, 27));
        for (i, b) in prior.iter_mut().enumerate() {
            let i = i64::try_from(i).unwrap();
            b.high = d(110 + i % 7);
            b.low = d(90 - i % 5);
            b.close = d(100 + i % 3);
        }
        let r = one(&prior, first(date(2026, 3, 2), 112));
        let f = |pick: fn(&SessionBar) -> Decimal| -> Vec<f64> {
            prior.iter().map(|b| pick(b).to_f64().unwrap()).collect()
        };
        let (high, low, close) = (f(|b| b.high), f(|b| b.low), f(|b| b.close));
        let bars = taji_indicators::Bars {
            high: &high,
            low: &low,
            close: &close,
            ..Default::default()
        };
        let params = atr::Params {
            period: 14,
            smoothing: atr::Smoothing::Rma,
        };
        let atr = *atr::compute(&bars, &close, &params)[0].last().unwrap();
        let gap = 112.0 - close.last().unwrap();
        assert_eq!(r.gap_atr, Some(gap / atr));

        assert_eq!(
            one(&prior[..13], first(date(2026, 3, 2), 112)).gap_atr,
            None
        );
        assert!(
            one(&prior[..14], first(date(2026, 3, 2), 112))
                .gap_atr
                .is_some()
        );
    }

    #[test]
    fn swings_are_confirmed_five_sessions_on_and_nearest_the_open() {
        let mut prior = equity_bars(date(2026, 1, 2), date(2026, 3, 3));
        let n = prior.len();
        let mut plant = |i: usize, high: i64, low: i64| {
            prior[i].high = d(high);
            prior[i].low = d(low);
        };
        plant(n - 30, 140, 90); // a swing high
        plant(n - 25, 110, 70); // a swing low
        plant(n - 18, 110, 80); // a nearer one
        plant(n - 12, 125, 90); // a nearer high
        plant(n - 6, 130, 85); // five sessions on: confirmed, both ways
        plant(n - 5, 121, 88); // four on: nearer still, not yet confirmed
        let r = one(&prior, first(date(2026, 3, 4), 100));
        assert_eq!(r.swing_above, Some(d(125)));
        assert_eq!(r.swing_below, Some(d(85)));
        // Above every swing high, so none is above it.
        let r = one(&prior, first(date(2026, 3, 4), 141));
        assert_eq!(r.swing_above, None);
        assert_eq!(r.swing_below, Some(d(85)));
    }

    #[test]
    fn fold_takes_an_equitys_d_bars_on_its_sessions() {
        let midnight = |on: Date| {
            on.to_zoned_datetime(TimeZone::UTC)
                .unwrap()
                .timestamp()
                .as_second()
        };
        let bars = [
            bar(midnight(date(2026, 3, 6)), 1, 4, 1, 2),
            bar(midnight(date(2026, 3, 7)), 9, 9, 9, 9), // a Saturday
            bar(midnight(date(2026, 3, 9)), 2, 5, 1, 3),
        ];
        let got = fold(SessionCalendar::UsEquities, &bars);
        assert_eq!(
            got.iter()
                .map(|b| (b.date, b.open, b.high, b.low, b.close))
                .collect::<Vec<_>>(),
            [
                (date(2026, 3, 6), d(1), d(4), d(1), d(2)),
                (date(2026, 3, 9), d(2), d(5), d(1), d(3)),
            ]
        );
    }

    /// An ES regular session of 30m bars, each `step` above the last, plus the
    /// Globex bars around it.
    fn es_day(on: Date, base: i64) -> Vec<OHLCV> {
        let mut out = vec![bar(et(on.yesterday().unwrap(), 18, 0), 1, 999, 1, 2)];
        let open = et(on, 9, 30);
        for i in 0..14 {
            let p = base + i;
            out.push(bar(open + i * 1800, p, p + 1, p - 1, p));
        }
        out.push(bar(et(on, 16, 30), 7, 7, 7, 7));
        out
    }

    #[test]
    fn a_future_reads_its_regular_session_not_its_globex_day() {
        let cal = SessionCalendar::of_root("ES");
        assert!(cal.globex().is_some());
        let mut bars = es_day(date(2026, 3, 3), 100);
        bars.extend(es_day(date(2026, 3, 4), 200));
        let prior = fold(cal, &bars);
        assert_eq!(
            prior[0],
            SessionBar {
                date: date(2026, 3, 3),
                open: d(100),
                high: d(114),
                low: d(99),
                close: d(113),
            }
        );
        assert_eq!(prior.len(), 2);

        let (globex, regular) = (bars[16], bars[17]);
        assert_ne!(globex.open, regular.open);
        let f = First {
            date: date(2026, 3, 4),
            open: regular.open,
            knowable_utc: regular.time + 60,
        };
        let r = rows(cal, &prior[..1], &[f], "raw").remove(0);
        assert_eq!((r.open, r.prior_close), (d(200), d(113)));
        assert_eq!(r.ts_utc, et(date(2026, 3, 4), 9, 30));
        assert_eq!(r.knowable_utc, regular.time + 60);
        assert_eq!(r.basis, "raw");
    }

    #[test]
    fn appending_later_bars_changes_no_earlier_row() {
        let cal = SessionCalendar::UsEquities;
        let mut prior = equity_bars(date(2025, 6, 2), date(2026, 3, 31));
        for (i, b) in prior.iter_mut().enumerate() {
            let i = i64::try_from(i).unwrap();
            b.high = d(110 + (i * 7) % 13);
            b.low = d(90 - (i * 5) % 11);
            b.close = d(95 + (i * 3) % 10);
        }
        let firsts: Vec<First> = prior[1..]
            .iter()
            .enumerate()
            .map(|(i, b)| first(b.date, 90 + i64::try_from(i % 25).unwrap()))
            .collect();
        let all = rows(cal, &prior, &firsts, "split");
        for cut in [1, 20, 100, prior.len() - 1] {
            let some = rows(cal, &prior[..cut], &firsts[..cut], "split");
            assert_eq!(some, all[..cut], "cut at {cut}");
        }
    }

    /// A plane answering every bars read with one bar on the basis its
    /// interval states: `split` for `D`, `raw` for minutes.
    struct TwoBases;

    #[async_trait::async_trait]
    impl HistoryPlane for TwoBases {
        async fn get(
            &self,
            ask: &taji_brokerage::Get,
            _: &taji_brokerage::Policy,
            _: i64,
        ) -> Result<Result<taji_brokerage::Answer, taji_brokerage::Miss>, taji_brokerage::ReadError>
        {
            use taji_brokerage::read::meta;
            let daily = ask.timeframe == Some(Timeframe::Daily);
            let day = date(2026, 3, 3);
            let time = if daily {
                utc_midnight(day)
            } else {
                et(day, 9, 30)
            };
            let mut answer =
                taji_trading::hub::bars_answer(ask, None, &[bar(time, 100, 101, 99, 100)]);
            for part in &mut answer.parts {
                let batch = part.rows.batch().expect("a bars batch").clone();
                let mut said = batch.schema().metadata().clone();
                let basis = if daily { "split" } else { "raw" };
                said.insert(meta::ADJUSTMENT.to_owned(), basis.to_owned());
                let schema =
                    std::sync::Arc::new(batch.schema().as_ref().clone().with_metadata(said));
                part.rows =
                    taji_brokerage::Rows::Batch(batch.with_schema(schema).expect("one schema"));
            }
            Ok(Ok(answer))
        }
    }

    fn utc_midnight(on: Date) -> i64 {
        on.to_zoned_datetime(TimeZone::UTC)
            .unwrap()
            .timestamp()
            .as_second()
    }

    /// C3: an equity's `D` and minute bars on two bases are refused, both named.
    #[test]
    fn two_bases_are_refused_naming_both() {
        let item = crate::it("equity:SIMQ");
        let (from, to) = (
            utc_midnight(date(2026, 3, 2)),
            utc_midnight(date(2026, 3, 5)),
        );
        let refused = session_rows(
            &TwoBases,
            &item,
            Timeframe::OneMinute,
            (Some(from), to),
            (Lane::Interactive, to),
        )
        .expect_err("two bases");
        let said = refused.to_string();
        assert!(
            said.contains("adjustment split") && said.contains("on raw"),
            "{said}"
        );
    }
}
