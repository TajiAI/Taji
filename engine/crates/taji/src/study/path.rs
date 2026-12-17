//! What a study reads off a symbol's bars beyond a return: each entry's
//! session (the `session` horizon, the `touches` base rate at every session
//! open), whether price traded through a level, and a `path` measure's
//! [`Path`]; then a card row's [`Paths`] summary over the separate periods,
//! with `today`, the latest event whose span is still forming.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use taji_indicators::stream::Bar;

use super::Event;
use super::stat::{self, FLOOR, Frame};

/// The last bar of bar `e`'s session: the last of the run sharing its trading day.
#[must_use]
pub fn session_end(bars: &[Bar], e: usize) -> usize {
    let date = bars[e].date;
    e + bars[e + 1..].iter().take_while(|b| b.date == date).count()
}

/// Bar `e` is the first held of its trading day.
#[must_use]
pub fn opens(bars: &[Bar], e: usize) -> bool {
    e == 0 || bars[e - 1].date != bars[e].date
}

/// Each session's first bar start, ascending.
#[must_use]
pub fn sessions(bars: &[Bar]) -> Vec<i64> {
    (0..bars.len())
        .filter(|&e| opens(bars, e))
        .map(|e| bars[e].time)
        .collect()
}

/// The lowest and highest price from `close[from]` through bars
/// `from+1..=end`, so a gap counts as traded across.
#[must_use]
pub fn reach(bars: &[Bar], from: usize, end: usize) -> [f64; 2] {
    let span = &bars[from + 1..=end];
    let high = span.iter().map(|b| b.high).fold(bars[from].close, f64::max);
    let low = span.iter().map(|b| b.low).fold(bars[from].close, f64::min);
    [low, high]
}

/// Price traded through `level` within `reach`.
#[must_use]
pub fn through([low, high]: [f64; 2], level: f64) -> bool {
    low <= level && level <= high
}

/// One event's path, every figure from the entry bar's close.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Path {
    /// The item, `kind:key`.
    pub symbol: String,
    /// The entry bar's start.
    pub at: i64,
    /// `close[e+k] / close[e] - 1` for each offset `k` from `-before` to `after`.
    pub returns: Vec<f64>,
    /// The largest run in favour and against over the bars after entry; a
    /// `down` hit is in favour as price falls.
    pub favour: f64,
    /// The run against.
    pub against: f64,
    /// The offsets of the span's highest high and lowest low.
    pub high: i64,
    /// The lowest low's offset.
    pub low: i64,
    /// The largest fall of a close from the highest close before it, entry on.
    pub drawdown: f64,
    /// Bars from entry to that fall's lowest close; 0 with no fall.
    pub to_trough: usize,
    /// Bars from entry to the first close back at or above entry after the
    /// lowest close; 0 when no close fell below entry; `null`: not within the span.
    pub to_regain: Option<usize>,
    /// Each offset's low and high as `returns`: stored only, under [`PathLine::reach`].
    #[serde(skip)]
    pub reach: Reach,
}

/// The low and high of each offset's bar from the entry close, as `returns`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Reach {
    pub lows: Vec<f64>,
    pub highs: Vec<f64>,
}

/// The path of an entry at `e` over `[before, after]`; `None` where the span
/// does not fit the bars held.
#[must_use]
pub fn path(
    symbol: &str,
    bars: &[Bar],
    e: usize,
    [before, after]: [usize; 2],
    down: bool,
) -> Option<Path> {
    let span = bars.get(e.checked_sub(before)?..=e + after)?;
    let entry = bars[e].close;
    let after_entry = &span[before + 1..];
    let up = after_entry.iter().map(|b| b.high).fold(entry, f64::max) / entry - 1.0;
    let fall = 1.0 - after_entry.iter().map(|b| b.low).fold(entry, f64::min) / entry;
    let offset = |i: usize| i as i64 - before as i64;
    let extreme = |better: fn(f64, f64) -> bool, of: fn(&Bar) -> f64| {
        (1..span.len()).fold(0, |at, i| {
            if better(of(&span[i]), of(&span[at])) {
                i
            } else {
                at
            }
        })
    };
    let (mut peak, mut drawdown, mut to_trough) = (entry, 0.0, 0);
    for (k, bar) in span[before..].iter().enumerate() {
        peak = f64::max(peak, bar.close);
        if 1.0 - bar.close / peak > drawdown {
            (drawdown, to_trough) = (1.0 - bar.close / peak, k);
        }
    }
    let lowest = (1..=after).fold(0, |at, k| {
        if span[before + k].close < span[before + at].close {
            k
        } else {
            at
        }
    });
    let to_regain = if span[before + lowest].close >= entry {
        Some(0)
    } else {
        (lowest + 1..=after).find(|&k| span[before + k].close >= entry)
    };
    Some(Path {
        symbol: symbol.to_owned(),
        at: bars[e].time,
        returns: span.iter().map(|b| b.close / entry - 1.0).collect(),
        favour: if down { fall } else { up },
        against: if down { up } else { fall },
        high: offset(extreme(|a, b| a > b, |b| b.high)),
        low: offset(extreme(|a, b| a < b, |b| b.low)),
        drawdown,
        to_trough,
        to_regain,
        reach: Reach {
            lows: span.iter().map(|b| b.low / entry - 1.0).collect(),
            highs: span.iter().map(|b| b.high / entry - 1.0).collect(),
        },
    })
}

/// The latest event whose span is still forming, excluded from n.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Today {
    /// The item, `kind:key`.
    pub symbol: String,
    /// Its entry bar's start.
    pub at: i64,
    /// The latest bar's offset from entry.
    pub offset: usize,
    /// The entry bar's close, which `ret` and every path are measured from.
    pub price: f64,
    /// Its return from entry.
    pub ret: f64,
    /// The start of the bar `offset` names: what it was read through.
    pub through_utc: i64,
    /// The share of periods at that offset at or below `ret`; `null` under the floor.
    pub percentile: Option<f64>,
}

/// The entry at `e`, whose span is still forming, as [`Today`] at the last
/// bar held, never past `after`; `None` where its `before` does not fit.
#[must_use]
pub fn forming(symbol: &str, bars: &[Bar], e: usize, [before, after]: [usize; 2]) -> Option<Today> {
    let offset = (bars.len() - 1 - e).min(after);
    (e >= before).then(|| Today {
        symbol: symbol.to_owned(),
        at: bars[e].time,
        offset,
        price: bars[e].close,
        ret: bars[e + offset].close / bars[e].close - 1.0,
        through_utc: bars[e + offset].time,
        percentile: None,
    })
}

/// A `path` row's summary over its separate periods, each the mean path of
/// the events entering on its bar.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Paths {
    /// `[before, after]`.
    pub span: [usize; 2],
    /// Separate periods: the n of `quantiles` and `today`.
    pub n: usize,
    /// For each offset from `-before` to `after`, the periods' returns at the
    /// 10th, 25th, 50th, 75th and 90th percentiles; `null` under the floor of
    /// 30 periods.
    pub quantiles: Option<Vec<[f64; 5]>>,
    /// The events in those periods: the n of `highs` and `lows`.
    pub events: usize,
    /// How many events' highest high, and lowest low, came in each tenth of the span.
    pub highs: [usize; 10],
    /// The lows' count per tenth.
    pub lows: [usize; 10],
    /// Under the floor, each event's path, singly; empty otherwise.
    pub cases: Vec<Path>,
    pub today: Option<Today>,
    /// Each period with a full path, its mean path at `quantiles`' offsets: at every n.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<PathLine>,
    /// Periods whose end lies within the 25th–75th and the 10th–90th percentile at the end; null under the floor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inside: Option<[usize; 2]>,
}

/// One period's mean path.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PathLine {
    /// The period's entry bar start.
    pub at: i64,
    /// Its return from the entry close at each offset.
    pub returns: Vec<f64>,
    /// Its mean low and high at each offset: not served, kept in the stored
    /// study for `instruments/compare`.
    #[serde(skip)]
    pub reach: Reach,
}

/// A [`PathLine`] as the stored study keeps it beside the card, its reach
/// with it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeptLine {
    #[serde(flatten)]
    line: PathLine,
    #[serde(flatten)]
    reach: Reach,
}

impl From<&PathLine> for KeptLine {
    fn from(line: &PathLine) -> Self {
        Self {
            line: line.clone(),
            reach: line.reach.clone(),
        }
    }
}

impl From<KeptLine> for PathLine {
    fn from(KeptLine { line, reach }: KeptLine) -> Self {
        Self { reach, ..line }
    }
}

/// `events` with their paths summarised over the periods [`stat::score`]
/// keeps at the path's one horizon, with each period's mean path, which
/// [`placed`] reads `today` against.
#[must_use]
pub fn summarise(
    events: &[(Event, Path)],
    frame: &Frame,
    span: [usize; 2],
    today: Option<&Today>,
) -> Paths {
    let only: Vec<Event> = events.iter().map(|(event, _)| event.clone()).collect();
    let kept = stat::thin(
        stat::periods(&only, 0, &frame.hit),
        frame.horizons[0],
        frame,
    );
    let len = span[0] + span[1] + 1;
    let mut means: Vec<Vec<f64>> = Vec::with_capacity(kept.len());
    let mut reaches: Vec<Reach> = Vec::with_capacity(kept.len());
    let mut cases: Vec<Path> = Vec::new();
    for period in &kept {
        let (mut sum, mut lows, mut highs) = (vec![0.0; len], vec![0.0; len], vec![0.0; len]);
        for (_, path) in events.iter().filter(|(event, _)| event.at == period.at) {
            for (sum, ret) in [
                (&mut sum, &path.returns),
                (&mut lows, &path.reach.lows),
                (&mut highs, &path.reach.highs),
            ] {
                for (sum, ret) in sum.iter_mut().zip(ret) {
                    *sum += ret;
                }
            }
            cases.push(path.clone());
        }
        let mean = |sum: Vec<f64>| sum.into_iter().map(|s| s / period.events as f64).collect();
        means.push(mean(sum));
        reaches.push(Reach {
            lows: mean(lows),
            highs: mean(highs),
        });
    }
    let n = means.len();
    let column = |k: usize| means.iter().map(|m| m[k]).collect::<Vec<f64>>();
    let at = |offset: i64| usize::try_from(offset + span[0] as i64).unwrap_or(0);
    let over = n >= FLOOR;
    let quantiles: Option<Vec<[f64; 5]>> =
        over.then(|| (0..len).map(|k| stat::quantiles(&column(k))).collect());
    let inside = quantiles.as_ref().map(|q| {
        let end = q[len - 1];
        let within = |lo: f64, hi: f64| {
            means
                .iter()
                .filter(|m| (lo..=hi).contains(&m[len - 1]))
                .count()
        };
        [within(end[1], end[3]), within(end[0], end[4])]
    });
    let lines: Vec<PathLine> = (kept.iter().zip(means).zip(reaches))
        .map(|((period, returns), reach)| PathLine {
            at: period.at,
            returns,
            reach,
        })
        .collect();
    Paths {
        span,
        n,
        quantiles,
        events: cases.len(),
        highs: stat::deciles(&cases.iter().map(|p| at(p.high)).collect::<Vec<_>>(), len),
        lows: stat::deciles(&cases.iter().map(|p| at(p.low)).collect::<Vec<_>>(), len),
        today: today.map(|today| placed(today, &lines, span[0])),
        cases: if over { Vec::new() } else { cases },
        lines,
        inside,
    }
}

/// `today` with its percentile among `lines`' mean paths at its offset
/// (`before` the entry's index in each); `null` under the floor.
#[must_use]
pub fn placed(today: &Today, lines: &[PathLine], before: usize) -> Today {
    let column: Vec<f64> = lines
        .iter()
        .map(|l| l.returns[before + today.offset])
        .collect();
    Today {
        percentile: (lines.len() >= FLOOR).then(|| stat::percentile(today.ret, &column)),
        ..today.clone()
    }
}

/// The text form of a row's paths, a line each.
#[must_use]
pub fn text(paths: &Paths) -> Vec<String> {
    let [before, after] = paths.span;
    let pct = |v: f64| format!("{:.1}%", v * 100.0);
    let mut lines = vec![match &paths.quantiles {
        Some(quantiles) => {
            let end = quantiles[before + after];
            format!(
                "Path, {before} bars before entry to {after} after, over {} periods: {after} bars out, median {}, 10th to 90th percentile {} to {}.",
                paths.n,
                pct(end[2]),
                pct(end[0]),
                pct(end[4])
            )
        }
        None => format!(
            "Path, {before} bars before entry to {after} after: {} periods, under {FLOOR}, each case listed singly.",
            paths.n
        ),
    }];
    let most = |counts: &[usize; 10]| {
        (1..10).fold(0, |at, i| if counts[i] > counts[at] { i } else { at }) + 1
    };
    if paths.events > 0 {
        lines.push(format!(
            "Of {} events, highs came most in tenth {} of the span ({}), lows in tenth {} ({}).",
            paths.events,
            most(&paths.highs),
            paths.highs[most(&paths.highs) - 1],
            most(&paths.lows),
            paths.lows[most(&paths.lows) - 1]
        ));
    }
    if let Some(today) = &paths.today {
        let at = today.percentile.map_or_else(
            || "too few periods to rank it".to_owned(),
            |p| {
                format!(
                    "at or above {:.0}% of the {} periods there",
                    p * 100.0,
                    paths.n
                )
            },
        );
        lines.push(format!(
            "Today: {} is {} bars past its entry, {} from it, {at}.",
            today.symbol,
            today.offset,
            pct(today.ret)
        ));
    }
    lines
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use taji_chart_objects::DeskId;
    use taji_indicators::defs;
    use taji_indicators_host::IndicatorHost;
    use taji_script::Lane;
    use taji_types::{OHLCV, px};

    use super::*;
    use crate::study::card::Card;
    use crate::study::run::{self, Context};
    use crate::study::stat::Finding;
    use crate::study::{Hit, Horizon, Spec};

    /// A Monday, midnight UTC.
    const MONDAY: i64 = 1_704_067_200;

    /// A bar at `time` closing at `close`, its range `(low, high)`.
    fn bar(time: i64, close: f64, (low, high): (f64, f64)) -> OHLCV {
        let d = |v: f64| px::from_f64(v).unwrap();
        OHLCV {
            time,
            open: d(close),
            high: d(high),
            low: d(low),
            close: d(close),
            volume: d(1_000.0),
            ..OHLCV::default()
        }
    }

    /// The start of weekday bar `i` from [`MONDAY`].
    fn day(i: usize) -> i64 {
        MONDAY + ((i / 5) * 7 + i % 5) as i64 * 86_400
    }

    /// `closes` as daily bars, each ranging 0.1% either side.
    fn daily(closes: &[f64]) -> Vec<OHLCV> {
        (closes.iter().enumerate())
            .map(|(i, &c)| bar(day(i), c, (c * 0.999, c * 1.001)))
            .collect()
    }

    fn spec(body: serde_json::Value) -> Spec {
        serde_json::from_value(body).expect("a spec")
    }

    fn listed(bars: &[OHLCV], entries: &[usize]) -> serde_json::Value {
        (entries.iter())
            .map(|&e| json!({"symbol": "equity:AAPL", "at_utc": bars[e].time}))
            .collect()
    }

    static NO_WORLD: crate::plugin::readiness::World = crate::plugin::readiness::World {
        shipped: Vec::new(),
        servers: Vec::new(),
        plugins: Vec::new(),
        written: Vec::new(),
    };

    fn context<'a>(
        dir: &'a std::path::Path,
        host: &'a IndicatorHost,
        read: &'a run::ReadBars<'a>,
        now: i64,
    ) -> Context<'a> {
        Context {
            desk: DeskId::new(),
            dir,
            host,
            lane: Lane::shared(),
            bars: read,
            rows: &no_rows,
            hold: &run::alone,
            progress: &|_, _, _| true,
            assumed: &[],
            world: &NO_WORLD,
            store: None,
            implied: None,
            now,
        }
    }

    fn no_rows(
        _: &taji_brokerage::Get,
    ) -> Result<Vec<crate::study::events::Served>, crate::watches::Unread> {
        Ok(Vec::new())
    }

    fn card(spec: Spec, bars: &[OHLCV]) -> Card {
        let dir = tempfile::tempdir().unwrap();
        let host = IndicatorHost::of(defs::DEFS);
        let read = |_: &crate::data::SubscriptionKey, _: i64, _: i64| Ok(bars.to_vec().into());
        let cx = context(dir.path(), &host, &read, bars.last().unwrap().time + 86_400);
        run::run(spec, &cx).expect("runs").card
    }

    /// `n` events 30 bars apart from bar 10, event `i` rising evenly to
    /// `0.001 * i + 0.0005` ten bars past entry, flat otherwise at 100; then
    /// one forming event three bars from the end rising to `0.0205`.
    fn planted(n: usize) -> (Vec<OHLCV>, Vec<usize>) {
        let len = 10 + 30 * n + 4;
        let mut closes = vec![100.0; len];
        let mut entries: Vec<usize> = (0..n).map(|i| 10 + 30 * i).collect();
        entries.push(len - 4);
        for (i, &e) in entries.iter().enumerate() {
            let end = if i == n {
                0.0205
            } else {
                0.001 * i as f64 + 0.0005
            };
            for k in 1..=10 {
                if let Some(close) = closes.get_mut(e + k) {
                    *close = 100.0 * (1.0 + end * k as f64 / 10.0);
                }
            }
        }
        (daily(&closes), entries)
    }

    #[test]
    fn a_lines_lows_and_highs_are_stored_and_not_served() {
        let (bars, entries) = planted(3);
        let dir = tempfile::tempdir().unwrap();
        let host = IndicatorHost::of(defs::DEFS);
        let read = |_: &crate::data::SubscriptionKey, _: i64, _: i64| Ok(bars.to_vec().into());
        let cx = context(dir.path(), &host, &read, bars.last().unwrap().time + 86_400);
        let ran = run::run(
            spec(
                json!({"events": {"list": listed(&bars, &entries)}, "measure": {"path": {"span": [5, 10]}}}),
            ),
            &cx,
        )
        .expect("runs");
        let stored = crate::study::runs::study(dir.path(), ran.id.parse().unwrap()).unwrap();
        let card = stored.card.as_ref().unwrap();
        let line = &card.rows[0].paths.as_ref().unwrap().lines[2];
        // Each bar ranges 0.1% either side of its close.
        for (k, ret) in line.returns.iter().enumerate() {
            assert!((line.reach.highs[k] - ((1.0 + ret) * 1.001 - 1.0)).abs() < 1e-9);
            assert!((line.reach.lows[k] - ((1.0 + ret) * 0.999 - 1.0)).abs() < 1e-9);
        }
        assert!(!serde_json::to_string(&stored).unwrap().contains("reach"));
    }

    #[test]
    fn a_kept_file_with_a_line_missing_its_reach_is_refused() {
        let (bars, entries) = planted(3);
        let dir = tempfile::tempdir().unwrap();
        let host = IndicatorHost::of(defs::DEFS);
        let read = |_: &crate::data::SubscriptionKey, _: i64, _: i64| Ok(bars.to_vec().into());
        let cx = context(dir.path(), &host, &read, bars.last().unwrap().time + 86_400);
        let ran = run::run(
            spec(
                json!({"events": {"list": listed(&bars, &entries)}, "measure": {"path": {"span": [5, 10]}}}),
            ),
            &cx,
        )
        .expect("runs");
        let read = || crate::study::runs::study(dir.path(), ran.id.parse().unwrap()).unwrap();
        assert_eq!(read().refused, None);
        let path = (dir.path().join(crate::desks_dir::STUDIES)).join(format!("{}.json", ran.id));
        let mut body: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        body["reach"][0].as_array_mut().unwrap().remove(1);
        std::fs::write(&path, serde_json::to_vec(&body).unwrap()).unwrap();
        assert_eq!(read().refused, Some(crate::study::runs::older()));
    }

    #[test]
    fn a_planted_path_distribution_is_recovered_with_today_apart() {
        let (bars, entries) = planted(40);
        let card = card(
            spec(
                json!({"events": {"list": listed(&bars, &entries)}, "measure": {"path": {"span": [5, 10]}}}),
            ),
            &bars,
        );
        let [row] = &card.rows[..] else {
            panic!("one row")
        };
        assert_eq!(row.scored.horizon, Horizon::Bars(10));
        // The forming event is not counted.
        assert_eq!((row.scored.events, row.scored.all.n), (40, 40));
        let paths = row.paths.as_ref().expect("a path study");
        assert_eq!((paths.n, paths.events, paths.cases.len()), (40, 40, 0));
        let quantiles = paths.quantiles.as_ref().expect("over the floor");
        assert_eq!(quantiles.len(), 16);
        // Type 7 over 0.0005, 0.0015 .. 0.0395: at h = 39q.
        let end = [0.0044, 0.01025, 0.02, 0.02975, 0.0356];
        for (offset, scale) in [(10, 1.0), (5, 0.5), (1, 0.1), (0, 0.0), (-3, 0.0)] {
            for (got, want) in quantiles[(5 + offset) as usize].iter().zip(end) {
                assert!(
                    (got - want * scale).abs() < 1e-9,
                    "offset {offset}: {got} for {}",
                    want * scale
                );
            }
        }
        let d = row
            .distribution
            .as_ref()
            .expect("a path's end, binned at 1%");
        assert_eq!(
            (d.unit, d.width, d.from, &d.counts[..]),
            (stat::Unit::Percent, 1.0, 0.0, &[10, 10, 10, 10][..])
        );
        for (got, want) in d.quantiles.iter().zip(end) {
            assert!((got - want * 100.0).abs() < 1e-9, "{got} for {want}");
        }
        assert_eq!(d.base.len(), 4);
        assert_eq!(row.too_narrow, None);
        // Every high at the span's end, every low at its start.
        let mut last = [0; 10];
        last[9] = 40;
        let mut first = [0; 10];
        first[0] = 40;
        assert_eq!((paths.highs, paths.lows), (last, first));
        // A line per period, on its entry bar, its mean path the event's own.
        let ats: Vec<i64> = paths.lines.iter().map(|line| line.at).collect();
        let kept: Vec<i64> = entries[..40].iter().map(|&e| bars[e].time).collect();
        assert_eq!(ats, kept);
        let last_line = &paths.lines[39].returns;
        assert_eq!(last_line.len(), 16);
        assert!((last_line[15] - 0.0395).abs() < 1e-9);
        // Ends 0.0005 .. 0.0395: 0.0105 .. 0.0295 lie in 0.01025 to 0.02975,
        // 0.0045 .. 0.0355 in 0.0044 to 0.0356.
        assert_eq!(paths.inside, Some([20, 32]));
        let today = paths.today.as_ref().expect("a forming event");
        assert_eq!(
            (today.at, today.offset, today.price),
            (bars[entries[40]].time, 3, 100.0)
        );
        assert!((today.ret - 0.00615).abs() < 1e-9);
        // 0.3 of 0.0005, 0.0015 .. 0.0205 lie at or below 0.00615.
        assert_eq!(today.percentile, Some(21.0 / 40.0));
        let text = card.text();
        assert!(text.contains("Path, 5 bars before entry to 10 after, over 40 periods: 10 bars out, median 2.0%, 10th to 90th percentile 0.4% to 3.6%."), "{text}");
        assert!(
            text.contains(
                "10 days: returns at 10 days in 1% bins from 0%: 10 10 10 10; the base's on the same 40: "
            ),
            "{text}"
        );
        assert!(text.contains("Today: equity:AAPL is 3 bars past its entry, 0.6% from it, at or above 52% of the 40 periods there."), "{text}");
    }

    #[test]
    fn a_path_on_two_symbols_bins_its_end_returns_at_one_percent() {
        let (bars, entries) = planted(40);
        let list: Vec<serde_json::Value> = (entries.iter().enumerate())
            .map(|(i, &e)| {
                let symbol = if i % 2 == 0 {
                    "equity:AAPL"
                } else {
                    "equity:MSFT"
                };
                json!({"symbol": symbol, "at_utc": bars[e].time})
            })
            .collect();
        let card = card(
            spec(json!({"events": {"list": list}, "measure": {"path": {"span": [5, 10]}}})),
            &bars,
        );
        let d = card.rows[0].distribution.as_ref().expect("over the floor");
        assert_eq!(
            (d.unit, d.counts.iter().sum::<usize>()),
            (stat::Unit::Percent, 40)
        );
    }

    #[test]
    fn under_the_floor_a_path_lists_its_cases_without_quantiles_or_distribution() {
        let (bars, entries) = planted(29);
        let card = card(
            spec(
                json!({"events": {"list": listed(&bars, &entries)}, "measure": {"path": {"span": [5, 10]}}}),
            ),
            &bars,
        );
        let row = &card.rows[0];
        assert!(matches!(row.scored.finding, Finding::Insufficient { .. }));
        let paths = row.paths.as_ref().expect("a path study");
        assert_eq!(
            (paths.n, paths.quantiles.as_ref(), &row.distribution),
            (29, None, &None)
        );
        assert_eq!(paths.cases.len(), 29);
        assert_eq!((paths.lines.len(), paths.inside), (29, None));
        assert_eq!(paths.cases[3].returns.len(), 16);
        assert_eq!(paths.today.as_ref().and_then(|t| t.percentile), None);
        assert!(
            card.text()
                .contains("29 periods, under 30, each case listed singly")
        );
    }

    /// Under the floor, the text lists each case by its day and figure, as
    /// the card's cases do.
    #[test]
    fn under_the_floor_the_text_lists_each_case_by_its_day() {
        let (bars, entries) = planted(12);
        let card = card(
            spec(
                json!({"events": {"list": listed(&bars, &entries)}, "measure": {"path": {"span": [5, 10]}}}),
            ),
            &bars,
        );
        let text = card.text();
        for &e in &entries[..12] {
            let day = crate::study::card::date(bars[e].time);
            assert!(
                text.lines()
                    .any(|line| line.contains(&day) && line.contains('%')),
                "{day}: {text}"
            );
        }
    }

    #[test]
    fn a_path_reads_its_runs_extremes_drawdown_and_regain() {
        let closes = [100.0, 104.0, 100.0, 103.0, 97.0, 95.0, 99.0, 101.0, 98.0];
        let bars = daily(&closes);
        let key = crate::data::SubscriptionKey::new(
            crate::it("equity:AAPL"),
            taji_types::Timeframe::from_word("D").unwrap(),
        );
        let (bars, _) = crate::indicators::classified_on(&key, &bars);
        let p = path("equity:AAPL", &bars, 2, [2, 6], false).expect("fits");
        let want: Vec<f64> = closes.iter().map(|c| c / 100.0 - 1.0).collect();
        assert_eq!(p.returns, want);
        assert_eq!((p.high, p.low), (-1, 3));
        assert!(
            (p.favour - (1.03 * 1.001 - 1.0)).abs() < 1e-9
                && (p.against - (1.0 - 0.95 * 0.999)).abs() < 1e-9
        );
        // From 103 at +1 down to 95 at +3.
        assert!((p.drawdown - (1.0 - 95.0 / 103.0)).abs() < 1e-12);
        assert_eq!((p.to_trough, p.to_regain), (3, Some(5)));
        assert_eq!(
            path("equity:AAPL", &bars, 2, [2, 4], false)
                .unwrap()
                .to_regain,
            None
        );
        assert_eq!(path("equity:AAPL", &bars, 1, [2, 4], false), None);
        assert_eq!(path("equity:AAPL", &bars, 5, [2, 4], false), None);
    }

    #[test]
    fn touches_counts_crossings_of_a_fixed_level_against_every_session_open() {
        // Flat at 100; 25 of 40 events see a spike to 106 two bars after entry.
        let len = 10 + 30 * 40;
        let entries: Vec<usize> = (0..40).map(|i| 10 + 30 * i).collect();
        let bars: Vec<OHLCV> = (0..len)
            .map(|i| {
                let spike = entries[..25].iter().any(|&e| i == e + 2);
                bar(day(i), 100.0, (99.5, if spike { 106.0 } else { 100.5 }))
            })
            .collect();
        let card = card(
            spec(json!({
                "events": {"list": listed(&bars, &entries)},
                "hit": {"touches": {"level": 104}},
                "horizons": [5],
            })),
            &bars,
        );
        let scored = &card.rows[0].scored;
        assert_eq!((scored.all.n, scored.all.hits), (40, 25));
        // Each spike lies within five bars of the five bars before it.
        let Finding::Rate { base, .. } = scored.finding else {
            panic!("over the floor")
        };
        assert_eq!(base, 125.0 / (len - 5) as f64);
        assert!(
            scored.lead.starts_with("traded through 104 25 of 40 times"),
            "{}",
            scored.lead
        );
    }

    /// Seven hourly bars a session from each US-equities open of 2024 on:
    /// `sessions` whole ones, session `i` rising evenly from 100 to
    /// `100 * (1 + 0.001 * i + 0.0005)` at its last bar, then `forming` bars
    /// of one more rising to 102.05 by its last; each session listed at its
    /// open.
    fn hourly(sessions: usize, forming: usize) -> (Vec<OHLCV>, serde_json::Value) {
        use taji_brokerage::calendar::{SessionCalendar, sessions as days};
        let opens: Vec<i64> = days(
            SessionCalendar::UsEquities,
            jiff::civil::date(2024, 1, 2),
            jiff::civil::date(2024, 12, 31),
        )
        .into_iter()
        .take(sessions + 1)
        .map(|s| s.open.as_second())
        .collect();
        let mut bars = Vec::new();
        for (i, &open) in opens.iter().enumerate() {
            let end = if i == sessions {
                0.0205
            } else {
                0.001 * i as f64 + 0.0005
            };
            let held = if i == sessions { forming } else { 7 };
            for k in 0..held {
                let close = 100.0 * (1.0 + end * k as f64 / 6.0);
                bars.push(bar(open + k as i64 * 3_600, close, (close, close)));
            }
        }
        let list = (opens.iter())
            .map(|&at| json!({"symbol": "equity:AAPL", "at_utc": at}))
            .collect();
        (bars, list)
    }

    fn session_path(list: serde_json::Value) -> Spec {
        spec(json!({
            "events": {"list": list, "timeframe": "1h"},
            "measure": {"path": {"span": [0, 6]}},
            "horizons": "session",
        }))
    }

    #[test]
    fn a_path_over_the_session_horizon_counts_closed_sessions_and_forms_today() {
        let (bars, list) = hourly(40, 3);
        let card = card(session_path(list), &bars);
        let row = &card.rows[0];
        assert_eq!(row.scored.horizon, Horizon::Session);
        // The forming session has not closed: no outcome, no period.
        assert_eq!((row.scored.events, row.scored.all.n), (40, 40));
        let paths = row.paths.as_ref().expect("a path study");
        assert_eq!(paths.n, 40);
        let end = paths.quantiles.as_ref().expect("over the floor")[6];
        assert!((end[2] - 0.02).abs() < 1e-9, "{end:?}");
        let today = paths.today.as_ref().expect("the forming session");
        assert_eq!(
            (today.at, today.offset, today.through_utc),
            (bars[280].time, 2, bars[282].time)
        );
        assert!((today.ret - 0.0205 / 3.0).abs() < 1e-9);
        assert_eq!(paths.lines.len(), 40);
        let text = card.text();
        assert!(
            text.contains("Session: returns at the session's end in 1% bins from "),
            "{text}"
        );
    }

    /// A stored study places `today` among its periods' mean paths at the offset it has reached.
    #[test]
    fn a_stored_study_places_today_among_its_periods_at_its_offset() {
        let (bars, list) = hourly(40, 3);
        let card = card(session_path(list), &bars);
        let paths = card.rows[0].paths.as_ref().expect("a path study");
        let today = paths.today.clone().expect("the forming session");
        let moved = Today {
            offset: 1,
            ret: 0.0,
            percentile: None,
            ..today
        };
        let placed = placed(&moved, &paths.lines, paths.span[0]);
        let column: Vec<f64> = paths
            .lines
            .iter()
            .map(|l| l.returns[paths.span[0] + 1])
            .collect();
        assert_eq!(placed.percentile, Some(stat::percentile(0.0, &column)));
        assert_eq!((placed.offset, placed.ret), (1, 0.0));
        assert_eq!(paths.lines.len(), 40);
    }

    /// An entry whose span runs past its session's close scores to the close
    /// but draws no line.
    #[test]
    fn under_the_session_horizon_a_span_past_the_close_draws_no_line() {
        let (bars, list) = hourly(40, 3);
        let mut list = list.as_array().unwrap().clone();
        for event in &mut list[..10] {
            event["at_utc"] = json!(event["at_utc"].as_i64().unwrap() + 3_600);
        }
        let card = card(session_path(list.into()), &bars);
        let row = &card.rows[0];
        assert_eq!(row.scored.all.n, 40);
        let paths = row.paths.as_ref().expect("a path study");
        assert_eq!((paths.n, paths.lines.len()), (30, 30));
        let opens: Vec<i64> = (10..40).map(|i| bars[7 * i].time).collect();
        let ats: Vec<i64> = paths.lines.iter().map(|line| line.at).collect();
        assert_eq!(ats, opens);
    }

    /// A session whose last bar held ends before its close is still forming:
    /// no outcome to its close, and no base bar.
    #[test]
    fn a_session_still_forming_scores_nothing_to_its_close() {
        let (bars, list) = hourly(40, 3);
        let card = card(
            spec(json!({"events": {"list": list, "timeframe": "1h"}, "horizons": "session"})),
            &bars,
        );
        assert_eq!(card.rows[0].scored.events, 40, "{}", card.text());
    }

    /// A read moves `today` through its session, never past the span.
    #[test]
    fn a_read_moves_today_to_the_latest_bar() {
        let (bars, list) = hourly(40, 3);
        let study = {
            let dir = tempfile::tempdir().unwrap();
            let host = IndicatorHost::of(defs::DEFS);
            let read = |_: &crate::data::SubscriptionKey, _: i64, _: i64| Ok(bars.clone().into());
            let now = bars.last().unwrap().time + 3_600;
            run::run(session_path(list), &context(dir.path(), &host, &read, now)).expect("runs")
        };
        let mut read_at = crate::study::runs::StudyRun {
            id: study.id,
            spec: Some(study.spec),
            state: study.state,
            done: 1,
            of: 1,
            card: Some(study.card),
            reason: None,
            kept_utc: None,
            due: crate::study::runs::Due::Close,
            elapsed_ms: None,
            refused: None,
        };
        let today = |run: &crate::study::runs::StudyRun| {
            run.card.as_ref().unwrap().rows[0]
                .paths
                .as_ref()
                .unwrap()
                .today
                .clone()
                .unwrap()
        };
        let was = today(&read_at);
        let (mut later, _) = hourly(40, 7);
        let next = later[279].time + 86_400;
        later.push(bar(next, 90.0, (90.0, 90.0)));
        let later = &later;
        let grown = |held: usize| {
            move |_: &crate::data::SubscriptionKey, from: i64, _: i64| {
                Ok((later[..280 + held].iter())
                    .filter(|b| b.time >= from)
                    .cloned()
                    .collect::<Vec<_>>()
                    .into())
            }
        };
        let now = |held: usize| later[280 + held - 1].time + 3_600;
        crate::study::runs::today(
            &mut read_at,
            &crate::study::feature::Reads {
                bars: &grown(5),
                rows: &no_rows,
                host: &IndicatorHost::default(),
                desk: DeskId::new(),
                lane: Lane::shared(),
                now: now(5),
            },
        );
        let moved = today(&read_at);
        assert_eq!((moved.at, moved.offset), (was.at, 4));
        assert_eq!(moved.through_utc, later[284].time);
        assert!((moved.ret - 0.0205 * 4.0 / 6.0).abs() < 1e-9);
        // Every path is linear: 0.0205 at its end lies at or above 21 of 40.
        assert_eq!(moved.percentile, Some(21.0 / 40.0));
        // The next session's bar is past the span.
        crate::study::runs::today(
            &mut read_at,
            &crate::study::feature::Reads {
                bars: &grown(8),
                rows: &no_rows,
                host: &IndicatorHost::default(),
                desk: DeskId::new(),
                lane: Lane::shared(),
                now: now(8),
            },
        );
        let ended = today(&read_at);
        assert_eq!((ended.offset, ended.through_utc), (6, later[286].time));
    }

    /// A stored two-symbol path study, read later, moves each symbol's
    /// `today` as it moves the pooled one, placed among that symbol's own
    /// stored periods.
    #[test]
    fn a_stored_two_symbol_path_read_later_moves_each_symbols_today() {
        let (bars, list) = hourly(40, 3);
        let msft: Vec<serde_json::Value> = (list.as_array().unwrap().iter())
            .map(|event| json!({"symbol": "equity:MSFT", "at_utc": event["at_utc"]}))
            .collect();
        let both = json!([list.as_array().unwrap().clone(), msft].concat());
        let dir = tempfile::tempdir().unwrap();
        let id = {
            let host = IndicatorHost::of(defs::DEFS);
            let read = |_: &crate::data::SubscriptionKey, _: i64, _: i64| Ok(bars.clone().into());
            let now = bars.last().unwrap().time + 3_600;
            run::run(session_path(both), &context(dir.path(), &host, &read, now))
                .expect("runs")
                .id
        };
        let runs = crate::study::runs::Runs::default();
        let mut read_at = runs
            .one(DeskId::new(), Some(dir.path()), &id)
            .expect("stored");
        let (mut later, _) = hourly(40, 7);
        later.push(bar(later[279].time + 86_400, 90.0, (90.0, 90.0)));
        let grown = |_: &crate::data::SubscriptionKey, from: i64, _: i64| {
            Ok((later[..285].iter())
                .filter(|b| b.time >= from)
                .cloned()
                .collect::<Vec<_>>()
                .into())
        };
        crate::study::runs::today(
            &mut read_at,
            &crate::study::feature::Reads {
                bars: &grown,
                rows: &no_rows,
                host: &IndicatorHost::default(),
                desk: DeskId::new(),
                lane: Lane::shared(),
                now: later[284].time + 3_600,
            },
        );
        let card = read_at.card.as_ref().unwrap();
        let symbols: Vec<&str> = card
            .by_symbol
            .iter()
            .map(|one| one.symbol.as_str())
            .collect();
        assert_eq!(symbols, ["equity:AAPL", "equity:MSFT"]);
        for one in &card.by_symbol {
            let today = (one.rows[0].paths.as_ref().unwrap().today.clone()).expect("forming");
            assert_eq!(
                (today.symbol.as_str(), today.offset, today.through_utc),
                (one.symbol.as_str(), 4, later[284].time),
                "{}",
                one.symbol
            );
            assert_eq!(today.percentile, Some(21.0 / 40.0), "{}", one.symbol);
        }
    }

    #[test]
    fn the_session_horizon_ends_at_the_session_close() {
        // Seven hourly bars a session from 14:30 UTC, closing 100, 101 .. 106,
        // from Tuesday: the Monday is New Year's Day.
        let bars: Vec<OHLCV> = (0..3 * 7)
            .map(|i| {
                let close = 100.0 + (i % 7) as f64;
                bar(
                    day(i / 7 + 1) + 52_200 + (i % 7) as i64 * 3_600,
                    close,
                    (close, close),
                )
            })
            .collect();
        let spec = spec(json!({
            "events": {"list": listed(&bars, &[2, 4, 13, 16]), "timeframe": "1h"},
            "horizons": "session",
            "hit": {"touches": {"level": 105.5}},
        }));
        let plan = run::plan(&spec, bars[20].time).expect("plans");
        assert_eq!(plan.horizons, [Horizon::Session]);
        assert_eq!(
            plan.hit,
            Hit::Touches {
                level: crate::study::Level::Figure(105.5),
                closes: None,
            }
        );
        let key = plan.key(crate::it("equity:AAPL"));
        let (classified, ends) = crate::indicators::classified_on(&key, &bars);
        let dir = tempfile::tempdir().unwrap();
        let host = IndicatorHost::of(defs::DEFS);
        let read = |_: &crate::data::SubscriptionKey, _: i64, _: i64| Ok(Vec::new().into());
        let cx = context(dir.path(), &host, &read, 0);
        let measured =
            run::measure(&spec, &plan, &key, &classified, &ends, None, &[], &cx).expect("measures");
        assert_eq!(
            measured.sessions,
            [bars[0].time, bars[7].time, bars[14].time]
        );
        let ret = |i: usize| measured.events[i].outcomes[0].map(|o| (o.ret, o.touched));
        // From 102 at entry to 106 at that session's close, not the next's.
        assert_eq!(ret(0), Some((106.0 / 102.0 - 1.0, true)));
        // Inside the first event's session: one position.
        assert_eq!(ret(1), None);
        // Entering on the session's last bar leaves no bar to measure.
        assert_eq!(ret(2), None);
        assert_eq!(ret(3), Some((106.0 / 102.0 - 1.0, true)));
        // A touches base reads every session open, and nothing else.
        assert_eq!(measured.base[0].of, measured.sessions.len());
    }
}
