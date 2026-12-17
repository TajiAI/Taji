//! A [`FeatureOf`] read at each bar of a study's symbol, as it stood at that
//! bar's close (C4): what `splits` judge an event by and `near` ranks days on.

use taji_indicators::stream::Bar;

use super::events::{self, ReadRows};
use super::path;
use super::run::{self, Plan, ReadBars};
use super::{Feature, FeatureOf, Only, SplitBy};
use crate::data::SubscriptionKey;
use taji_brokerage::Subject;
use taji_chart_objects::DeskId;
use taji_indicators_host::IndicatorHost;
use taji_pane_layout::Trigger;
use taji_script::Lane;

/// What a feature reads beyond its symbol's bars: another symbol's bars,
/// product rows, and what a trigger's indicators compute on, as of `now`.
pub struct Reads<'a> {
    pub bars: &'a ReadBars<'a>,
    pub rows: &'a ReadRows<'a>,
    pub host: &'a IndicatorHost,
    pub desk: DeskId,
    pub lane: &'a Lane,
    pub now: i64,
}

/// `of` at each of `bars` (closing at `ends`), NaN where unread.
///
/// # Errors
/// A product column's check or read, another symbol's bars unread, a trigger
/// that does not replay, or a column: an event's own row's, read by
/// [`run::measure`] alone.
pub fn series(
    of: &FeatureOf,
    plan: &Plan,
    key: &SubscriptionKey,
    bars: &[Bar],
    ends: &[i64],
    reads: &Reads,
) -> Result<Vec<f64>, String> {
    let close = |i: usize| bars[i].close;
    // Each bar's session's first bar.
    let mut open = 0;
    let first: Vec<usize> = (0..bars.len())
        .map(|i| {
            if path::opens(bars, i) {
                open = i;
            }
            open
        })
        .collect();
    Ok(match of {
        FeatureOf::Time => (0..bars.len())
            .map(|i| (bars[i].time - bars[first[i]].time) as f64 / 60.0)
            .collect(),
        FeatureOf::Gap => (first.iter())
            .map(|&s| {
                if s == 0 {
                    f64::NAN
                } else {
                    bars[s].open / close(s - 1) - 1.0
                }
            })
            .collect(),
        FeatureOf::Trend(n) => (0..bars.len())
            .map(|i| {
                if i < *n {
                    f64::NAN
                } else {
                    close(i) / close(i - n) - 1.0
                }
            })
            .collect(),
        FeatureOf::Product {
            product: column,
            on,
        } => product(column, on.as_ref(), plan, key, bars, ends, reads.rows)?,
        FeatureOf::Distance {
            distance: column,
            on,
        } => (product(column, on.as_ref(), plan, key, bars, ends, reads.rows)?.into_iter())
            .enumerate()
            .map(|(i, level)| close(i) - level)
            .collect(),
        FeatureOf::Trigger(trigger) => {
            let mut held = vec![0.0; bars.len()];
            for i in run::fires(trigger, key, bars, ends, reads)?.0 {
                held[i] = 1.0;
            }
            held
        }
        FeatureOf::Column { column } => {
            return Err(format!("{column} is read off each event's own row"));
        }
        FeatureOf::Close { symbol, timeframe } => {
            let timeframe = timeframe
                .as_deref()
                .map_or(Ok(plan.timeframe), run::timeframe)?;
            let other = plan.key_on(symbol.clone(), timeframe);
            // From the bar holding the span's start: a daily bar starts before its session opens.
            let from = taji_types::bar_start(plan.from, timeframe);
            let ohlcv = (reads.bars)(&other, from, plan.to)
                .map_err(|unread| format!("{symbol}: {}", unread.why))?;
            let (theirs, mut their_ends) = crate::indicators::classified_on(&other, &ohlcv.ohlcv);
            their_ends.truncate(their_ends.partition_point(|&end| end <= reads.now));
            // On ends, not starts: a bar on another calendar closing later is not yet known.
            (ends.iter())
                .map(|&end| match their_ends.partition_point(|&e| e <= end) {
                    0 => f64::NAN,
                    n => theirs[n - 1].close,
                })
                .collect()
        }
    })
}

/// `column` on `on`, else the study's symbol, at each bar's end. Rows are read
/// from the plan's start, so a row stamped before `bars` (a re-read's, past
/// the run's first) is the as-of row the run read.
fn product(
    column: &taji_pane_layout::ProductColumn,
    on: Option<&Subject>,
    plan: &Plan,
    key: &SubscriptionKey,
    bars: &[Bar],
    ends: &[i64],
    rows: &ReadRows,
) -> Result<Vec<f64>, String> {
    let Some(first) = bars.first() else {
        return Ok(Vec::new());
    };
    events::column(
        column,
        on.unwrap_or(&key.symbol),
        plan.from.min(first.time),
        ends,
        rows,
    )
}

/// The bars before a session's first `features` read: a trend's, and the
/// gap's last close before it.
#[must_use]
pub fn back(features: &[Feature]) -> usize {
    (features.iter())
        .map(|feature| match feature.of {
            FeatureOf::Trend(n) => n,
            _ => 1,
        })
        .max()
        .unwrap_or(1)
}

/// `feature`'s name on the card: its `as`, else the kernel's words.
#[must_use]
pub fn name(feature: &Feature) -> String {
    feature.name.clone().unwrap_or_else(|| word(&feature.of))
}

/// `split`'s sides, above then at or below: its `as`, else the kernel's
/// words, a trigger's where it holds and where it does not.
#[must_use]
pub fn sides(split: &SplitBy) -> [String; 2] {
    split.sides.clone().unwrap_or_else(|| {
        let (name, above) = (word(&split.of), split.above);
        match split.of {
            FeatureOf::Trigger(_) => {
                [true, false].map(|holds| format!("where {}", held(&name, holds)))
            }
            _ => [
                format!("{name} above {above}"),
                format!("{name} at or below {above}"),
            ],
        }
    })
}

/// `only` in words: "Only where gap is above 0 and trend over 5 bars is at or below 1"; `None` with none.
#[must_use]
pub fn narrowed(only: &[Only]) -> Option<String> {
    let clauses: Vec<String> = (only.iter())
        .map(|o| match o.of {
            FeatureOf::Trigger(_) => held(&word(&o.of), o.holds),
            _ => {
                let side = if o.holds { "above" } else { "at or below" };
                format!("{} is {side} {}", word(&o.of), o.above)
            }
        })
        .collect();
    (!clauses.is_empty()).then(|| format!("Only where {}", clauses.join(" and ")))
}

/// A trigger's words, where it `holds` or where it does not.
fn held(trigger: &str, holds: bool) -> String {
    let verb = if holds { "holds" } else { "does not hold" };
    format!("{trigger} {verb}")
}

fn word(of: &FeatureOf) -> String {
    match of {
        FeatureOf::Time => "time".into(),
        FeatureOf::Gap => "gap".into(),
        FeatureOf::Trend(n) => format!("trend over {n} bars"),
        FeatureOf::Product { product, .. } => {
            product.label.clone().unwrap_or(product.column.clone())
        }
        FeatureOf::Distance { distance, .. } => format!("distance to {}", distance.column),
        FeatureOf::Trigger(trigger) => match &**trigger {
            Trigger::Level { condition, and, .. } => (std::iter::once(condition).chain(and))
                .map(taji_pane_layout::Condition::words)
                .collect::<Vec<_>>()
                .join(" and "),
            Trigger::Instant { .. } => "time alert".into(),
        },
        FeatureOf::Column { column } => column.clone(),
        FeatureOf::Close {
            symbol,
            timeframe: None,
        } => symbol.to_string(),
        FeatureOf::Close {
            symbol,
            timeframe: Some(timeframe),
        } => format!("{symbol} {timeframe} close"),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use taji_brokerage::calendar::{SessionCalendar, sessions};
    use taji_types::{OHLCV, px};

    use super::*;
    use crate::study::Spec;
    use crate::study::run;

    fn no_rows(_: &taji_brokerage::Get) -> Result<Vec<events::Served>, crate::watches::Unread> {
        Ok(Vec::new())
    }

    fn bar(time: i64, open: f64, close: f64) -> OHLCV {
        let d = |v: f64| px::from_f64(v).unwrap();
        OHLCV {
            time,
            open: d(open),
            high: d(open.max(close)),
            low: d(open.min(close)),
            close: d(close),
            volume: d(1_000.0),
            ..OHLCV::default()
        }
    }

    /// The first `n` US-equity session opens of 2024.
    fn opens(n: usize) -> Vec<i64> {
        let days = sessions(
            SessionCalendar::UsEquities,
            jiff::civil::date(2024, 1, 2),
            jiff::civil::date(2024, 2, 28),
        );
        (days.into_iter().take(n))
            .map(|s| s.open.as_second())
            .collect()
    }

    /// `of` read on `ours` under a study of `timeframe`, other symbols' bars `theirs`.
    fn read(
        of: FeatureOf,
        timeframe: &str,
        ours: &[OHLCV],
        theirs: &[OHLCV],
    ) -> (Vec<f64>, Vec<i64>) {
        let spec: Spec = serde_json::from_value(json!({
            "events": {"list": [{"symbol": "equity:AAPL", "at_utc": ours[0].time}], "timeframe": timeframe},
            "horizons": [1],
            "from_utc": 0,
        }))
        .expect("a spec");
        let plan = run::plan(&spec, 2_000_000_000).expect("plans");
        let key = plan.key(crate::it("equity:AAPL"));
        let (bars, ends) = crate::indicators::classified_on(&key, ours);
        let bars_of: &ReadBars = &|_, _, _| Ok(theirs.to_vec().into());
        let host = IndicatorHost::of(taji_indicators::defs::DEFS);
        let cx = Reads {
            host: &host,
            desk: DeskId::new(),
            lane: Lane::shared(),
            bars: bars_of,
            rows: &no_rows,
            now: 2_000_000_000,
        };
        let series = series(&of, &plan, &key, &bars, &ends, &cx).expect("reads");
        (series, ends)
    }

    #[test]
    fn time_gap_and_trend_read_off_planted_5m_sessions() {
        // Session d, bar k: closes at 100 + 10d + k, opening half below.
        let ours: Vec<OHLCV> = (opens(3).into_iter().enumerate())
            .flat_map(|(d, open)| {
                (0..6).map(move |k| {
                    let close = 100.0 + 10.0 * d as f64 + k as f64;
                    bar(open + 300 * k as i64, close - 0.5, close)
                })
            })
            .collect();
        let close = |i: usize| 100.0 + 10.0 * (i / 6) as f64 + (i % 6) as f64;
        let (time, _) = read(FeatureOf::Time, "5m", &ours, &[]);
        assert_eq!(
            time,
            (0..18).map(|i| 5.0 * (i % 6) as f64).collect::<Vec<_>>()
        );
        let (gap, _) = read(FeatureOf::Gap, "5m", &ours, &[]);
        assert!(gap[..6].iter().all(|g| g.is_nan()));
        for (i, &g) in gap.iter().enumerate().skip(6) {
            let s = i - i % 6;
            assert_eq!(g, (close(s) - 0.5) / close(s - 1) - 1.0, "bar {i}");
        }
        let (trend, _) = read(FeatureOf::Trend(2), "5m", &ours, &[]);
        assert!(trend[..2].iter().all(|t| t.is_nan()));
        for (i, &t) in trend.iter().enumerate().skip(2) {
            assert_eq!(t, close(i) / close(i - 2) - 1.0, "bar {i}");
        }
    }

    /// A trigger is a series as any feature is: 1 at each bar at whose close
    /// it holds, else 0.
    #[test]
    fn a_trigger_reads_1_where_it_holds_at_each_bar() {
        let days = opens(4);
        let closes = [99.0, 101.0, 98.0, 102.0];
        let ours: Vec<OHLCV> = (days.iter().zip(closes))
            .map(|(&open, close)| bar(open, 100.0, close))
            .collect();
        let of: FeatureOf = serde_json::from_value(json!({"trigger": {"symbol": "equity:AAPL", "when": "above", "price": 100, "session": "regular"}})).expect("a feature");
        let (held, _) = read(of, "D", &ours, &[]);
        assert_eq!(held, [0.0, 1.0, 0.0, 1.0]);
    }

    #[test]
    fn another_symbols_close_comes_from_no_bar_ending_after_ours() {
        // Equity sessions close at 16:00 New York; a crypto day ends at the next UTC midnight.
        let days = opens(5);
        let midnight = |open: i64| open - open.rem_euclid(86_400);
        let ours: Vec<OHLCV> = (days.iter())
            .map(|&open| bar(midnight(open), 100.0, 100.0))
            .collect();
        let first = midnight(days[0]) - 3 * 86_400;
        let theirs: Vec<OHLCV> = (0..40)
            .map(|k| bar(first + k * 86_400, 0.0, 1_000.0 + k as f64))
            .collect();
        let (close, ends) = read(
            FeatureOf::Close {
                symbol: crate::it("crypto:BTC/USD"),
                timeframe: None,
            },
            "D",
            &ours,
            &theirs,
        );
        assert_eq!(close.len(), 5);
        for (i, (&value, &end)) in close.iter().zip(&ends).enumerate() {
            let k = (value - 1_000.0) as i64;
            let their_end = first + (k + 1) * 86_400;
            assert!(their_end <= end, "bar {i}: {their_end} ends after {end}");
            // The bar of the day before ours: our date's own ends at the next midnight.
            assert_eq!(first + k * 86_400, midnight(days[i]) - 86_400, "bar {i}");
        }
    }

    /// A 5m study's daily close of another symbol is the newest session's
    /// that closed by each bar's end, asked as daily bars from the one holding
    /// the span's start: never the session the bar is in, nor one forming at
    /// `now`.
    #[test]
    fn an_intraday_studys_daily_close_is_the_prior_sessions() {
        let days = opens(3);
        let midnight = |open: i64| open - open.rem_euclid(86_400);
        let ours: Vec<OHLCV> = (days.iter())
            .flat_map(|&open| (0..6).map(move |k| bar(open + 300 * k, 100.0, 100.0)))
            .collect();
        let theirs: Vec<OHLCV> = (days.iter().enumerate())
            .map(|(d, &open)| bar(midnight(open), 0.0, 10.0 + d as f64))
            .collect();
        let spec: Spec = serde_json::from_value(json!({
            "events": {"list": [{"symbol": "equity:AAPL", "at_utc": ours[0].time}], "timeframe": "5m"},
            "horizons": [1],
            "splits": [{"of": {"close": {"symbol": "index:$VIX", "timeframe": "D"}}, "above": 20}],
            // The first session's open: its daily bar starts at the midnight before.
            "from_utc": days[0],
        }))
        .expect("a spec");
        let plan = run::plan(&spec, 2_000_000_000).expect("plans");
        let key = plan.key(crate::it("equity:AAPL"));
        let (bars, ends) = crate::indicators::classified_on(&key, &ours);
        let bars_of: &ReadBars = &|asked, from, to| {
            assert_eq!(asked.timeframe, taji_types::Timeframe::Daily, "{asked:?}");
            Ok((theirs.iter())
                .filter(|b| (from..to).contains(&b.time))
                .cloned()
                .collect::<Vec<_>>()
                .into())
        };
        let host = IndicatorHost::of(taji_indicators::defs::DEFS);
        let cx = Reads {
            host: &host,
            desk: DeskId::new(),
            lane: Lane::shared(),
            bars: bars_of,
            rows: &no_rows,
            // Inside the last session: its daily bar is forming.
            now: days[2] + 3_600,
        };
        let close = series(&spec.splits[0].of, &plan, &key, &bars, &ends, &cx).expect("reads");
        assert!(close[..6].iter().all(|c| c.is_nan()), "{close:?}");
        assert_eq!(close[6..12], [10.0; 6]);
        assert_eq!(close[12..], [11.0; 6]);
    }

    /// A vendor's VIX: a volumeless bar at `price` each 5 minutes of every
    /// regular session it is asked.
    struct Vix(f64);

    impl taji_brokerage::traits::HistoricalData for Vix {
        fn get_bars(
            &self,
            _: &taji_brokerage::Subject,
            _: taji_types::Timeframe,
            start: i64,
            end: i64,
        ) -> std::pin::Pin<
            Box<
                dyn std::future::Future<Output = Result<Vec<OHLCV>, taji_brokerage::BrokerageError>>
                    + Send
                    + '_,
            >,
        > {
            let bars = marks(start, end)
                .into_iter()
                .map(|t| OHLCV {
                    volume: rust_decimal::Decimal::ZERO,
                    ..bar(t, self.0, self.0)
                })
                .collect();
            Box::pin(async move { Ok(bars) })
        }

        fn get_bars_adjusted(
            &self,
            item: &taji_brokerage::Subject,
            timeframe: taji_types::Timeframe,
            start: i64,
            end: i64,
            _: taji_types::Adjustment,
        ) -> std::pin::Pin<
            Box<
                dyn std::future::Future<Output = Result<Vec<OHLCV>, taji_brokerage::BrokerageError>>
                    + Send
                    + '_,
            >,
        > {
            self.get_bars(item, timeframe, start, end)
        }
    }

    /// Each regular session's 5-minute marks in `[from, to)`.
    fn marks(from: i64, to: i64) -> Vec<i64> {
        let day = |t: i64| {
            (jiff::Timestamp::from_second(t).expect("an instant"))
                .in_tz("America/New_York")
                .expect("ET")
                .date()
        };
        (sessions(SessionCalendar::UsEquities, day(from), day(to)).into_iter())
            .flat_map(|s| (s.open.as_second()..s.close.as_second()).step_by(300))
            .filter(|t| (from..to).contains(t))
            .collect()
    }

    /// A 5m study's VIX close over 70 days from Massive's first index minute
    /// reads the hub's composed series: Schwab's 48 days at 20, and Massive's
    /// at 20.02 before them back to its floor.
    #[test]
    fn a_vix_close_over_a_long_span_reads_the_composed_series() {
        use taji_brokerage::InstrumentClass;
        use taji_trading::hub;
        let (massive, schwab) = (taji_massive::provider(), taji_schwab::provider());
        let registry = crate::wire::fixture::composed();
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("a runtime");
        let entered = runtime.enter();
        let linked = |p| (p, hub::fake::FakeStream::new() as _);
        let hub = hub::Hub::sourced(
            vec![linked(schwab), linked(massive)],
            registry.vendors().seat().0,
            tokio::runtime::Handle::current(),
            hub::store::Store::temp(),
        );
        drop(entered);
        let first = match hub::bars_cap(massive)
            .and_then(|cap| cap.depth(InstrumentClass::Index, taji_brokerage::Interval::OneMinute))
        {
            Some(taji_brokerage::data_request::Depth::Since(first)) => first,
            other => panic!("Massive declares no first index minute: {other:?}"),
        };
        let now = first + 70 * 86_400;
        hub.clock_at(now);
        hub.seat(schwab, std::sync::Arc::new(Vix(20.0)));
        hub.seat(massive, std::sync::Arc::new(Vix(20.02)));
        hub.seat_grants(
            schwab,
            std::collections::BTreeMap::from([(
                InstrumentClass::Index,
                Some(hub::grants::ClassGrant {
                    access: Some(taji_brokerage::data_request::Access::Realtime),
                    ..hub::grants::ClassGrant::default()
                }),
            )]),
        );
        let ours: Vec<OHLCV> = (marks(first, now).into_iter())
            .map(|t| bar(t, 100.0, 100.0))
            .collect();
        let spec: Spec = serde_json::from_value(json!({
            "events": {"list": [{"symbol": "equity:AAPL", "at_utc": ours[0].time}], "timeframe": "5m"},
            "horizons": [1],
            "splits": [{"of": {"close": {"symbol": "index:$VIX"}}, "above": 20.01}],
            "from_utc": first,
            "to_utc": now,
        }))
        .expect("a spec");
        let plan = run::plan(&spec, now).expect("plans");
        let key = plan.key(crate::it("equity:AAPL"));
        let (bars, ends) = crate::indicators::classified_on(&key, &ours);
        let hub_bars = run::hub_bars(hub.as_ref(), now);
        let host = IndicatorHost::of(taji_indicators::defs::DEFS);
        let cx = Reads {
            host: &host,
            desk: DeskId::new(),
            lane: Lane::shared(),
            bars: &hub_bars,
            rows: &no_rows,
            now,
        };
        let close = series(&spec.splits[0].of, &plan, &key, &bars, &ends, &cx).expect("reads");
        assert_eq!(close.len(), ours.len());
        let join = close
            .iter()
            .position(|&c| c == 20.0)
            .expect("Schwab's bars");
        assert!(join > 0, "Massive's bars first");
        assert!(close[..join].iter().all(|&c| c == 20.02), "{close:?}");
        assert!(close[join..].iter().all(|&c| c == 20.0), "{close:?}");
        assert!(
            ours[join].time >= now - 48 * 86_400,
            "Schwab's from its floor: {}",
            ours[join].time
        );
    }

    fn toy_levels() -> taji_brokerage::DataProduct {
        use arrow::datatypes::{DataType, Field, Schema};
        {
            static P: std::sync::OnceLock<taji_brokerage::DataProduct> = std::sync::OnceLock::new();
            *P.get_or_init(|| {
                let schema = std::sync::Arc::new(Schema::new(vec![
                    Field::new("knowable_utc", DataType::Int64, false),
                    Field::new("ts_utc", DataType::Int64, false),
                    Field::new("level", DataType::Float64, true),
                ]));
                crate::plugin::declare_product_words("toy-d3.levels", Vec::new());
                taji_brokerage::DataProduct::register("toy-d3.levels", "Toy.", &[], schema)
                    .expect("registers")
            })
        }
    }

    /// A re-read's first bar is later than the run's: a row stamped before it
    /// is still the as-of row.
    #[test]
    fn a_product_feature_reads_the_row_stamped_before_its_first_bar() {
        let product = toy_levels();
        let days = opens(2);
        let ours: Vec<OHLCV> = days.iter().map(|&t| bar(t, 100.0, 100.0)).collect();
        let stamp = days[0] - 5 * 86_400;
        let rows = |g: &taji_brokerage::Get| {
            let row = json!([{"knowable_utc": stamp, "ts_utc": stamp, "level": 7.0}]);
            let kept = if g.from.is_none_or(|from| stamp >= from) {
                row
            } else {
                json!([])
            };
            Ok(vec![product.batch(&kept).expect("a batch").into()])
        };
        let spec: Spec = serde_json::from_value(json!({
            "events": {"list": [{"symbol": "equity:AAPL", "at_utc": ours[0].time}], "timeframe": "D"},
            "horizons": [1],
            "from_utc": stamp - 86_400,
        }))
        .expect("a spec");
        let plan = run::plan(&spec, 2_000_000_000).expect("plans");
        let key = plan.key(crate::it("equity:AAPL"));
        let (bars, ends) = crate::indicators::classified_on(&key, &ours);
        let bars_of: &ReadBars = &|_, _, _| Ok(Vec::new().into());
        let host = IndicatorHost::of(taji_indicators::defs::DEFS);
        let cx = Reads {
            host: &host,
            desk: DeskId::new(),
            lane: Lane::shared(),
            bars: bars_of,
            rows: &rows,
            now: 2_000_000_000,
        };
        let column: taji_pane_layout::ProductColumn =
            serde_json::from_value(json!({"name": "toy-d3.levels", "column": "level"})).unwrap();
        let of = FeatureOf::Product {
            product: column,
            on: None,
        };
        let got = series(&of, &plan, &key, &bars, &ends, &cx);
        assert_eq!(got.expect("reads"), [7.0, 7.0]);
    }

    #[test]
    fn a_split_on_a_product_with_on_reads_that_symbols_rows() {
        use std::cell::RefCell;
        let product = toy_levels();
        let days = opens(2);
        let ours: Vec<OHLCV> = days.iter().map(|&t| bar(t, 100.0, 100.0)).collect();
        let asked: RefCell<Vec<String>> = RefCell::new(Vec::new());
        let rows = |g: &taji_brokerage::Get| {
            asked.borrow_mut().push(g.symbols[0].to_string());
            let level = if g.symbols[0] == crate::it("index:$VIX") {
                20.0
            } else {
                1.0
            };
            let row = json!([{"knowable_utc": 0, "ts_utc": 0, "level": level}]);
            Ok(vec![product.batch(&row).expect("a batch").into()])
        };
        let levels = json!({"name": "toy-d3.levels", "column": "level"});
        let spec: Spec = serde_json::from_value(json!({
            "events": {"list": [{"symbol": "equity:AAPL", "at_utc": ours[0].time}], "timeframe": "D"},
            "horizons": [1],
            "splits": [
                {"of": {"product": levels, "on": "index:$VIX"}, "above": 20},
                {"of": {"product": levels}, "above": 20},
            ],
            "from_utc": 0,
        }))
        .expect("a spec");
        let plan = run::plan(&spec, 2_000_000_000).expect("plans");
        let key = plan.key(crate::it("equity:AAPL"));
        let (bars, ends) = crate::indicators::classified_on(&key, &ours);
        let bars_of: &ReadBars = &|_, _, _| Ok(Vec::new().into());
        let host = IndicatorHost::of(taji_indicators::defs::DEFS);
        let cx = Reads {
            host: &host,
            desk: DeskId::new(),
            lane: Lane::shared(),
            bars: bars_of,
            rows: &rows,
            now: 2_000_000_000,
        };
        let [on, own] = [0, 1]
            .map(|k| series(&spec.splits[k].of, &plan, &key, &bars, &ends, &cx).expect("reads"));
        assert_eq!(on, [20.0, 20.0]);
        assert_eq!(own, [1.0, 1.0]);
        let asked = asked.into_inner();
        assert!(asked.contains(&"index:$VIX".to_owned()), "{asked:?}");
        assert!(asked.contains(&"equity:AAPL".to_owned()), "{asked:?}");
    }
}
