//! The statistic of technical.md §4 as M1's red-team amendments pin it, pure:
//! entry and the return formulas, separate periods, the floor, the base rate
//! on the same denominator, the exact binomial verdict at 0.05 over the
//! variant count, the recent fifth, the distribution summaries, `today`'s
//! percentile, `like_latest`, and the sentences the kernel writes for the
//! card. The agent quotes these; it never words them (Guide8).

use std::collections::{BTreeMap, BTreeSet};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Closes, Event, Hit, Horizon, Level, Outcome, QuotedSpread, Timing};

/// Under this many separate periods a count reads `insufficient` (Evidence3).
pub const FLOOR: usize = 30;

/// The verdict's bar before it is divided by the variant count.
pub const ALPHA: f64 = 0.05;

/// The standard normal's 0.975 quantile, for a 95% interval.
const Z95: f64 = 1.959_963_984_540_054;

/// The quantiles every distribution reports.
pub const QUANTILES: [f64; 5] = [0.10, 0.25, 0.50, 0.75, 0.90];

/// The most bins a distribution draws: past it, `bins` is too narrow.
pub const MAX_BINS: usize = 1_000;

/// The line on every card (Guide8), with correction 1's intrabar caveat.
pub const FIXED: &str = "This reports what happened in the past and is not advice. \
Each event is judged at its bar's close, so a live alert can fire inside a bar where this study counts nothing.";

/// Survivorship: the universe holds no delisted symbols today (Evidence6).
pub const SURVIVORSHIP: &str = "Symbols delisted since are not in the sample.";

/// The label on a study whose events came as a `list`.
pub const LISTED: &str = "Events chosen by your agent.";

/// The lead of a study with an event from a `stated` row: a networked
/// source's history row, at the instant the source gave it.
pub const STATED: &str = "On the source's own times, which Taji cannot check.";

/// The entry bar: the first of `starts` (ascending bar starts) at or after
/// `knowable`; `None` when no bar held starts that late (C4).
#[must_use]
pub fn entry(starts: &[i64], knowable: i64) -> Option<usize> {
    let e = starts.partition_point(|&start| start < knowable);
    (e < starts.len()).then_some(e)
}

/// `forward`: `close[e+h] / close[e] - 1`.
#[must_use]
pub fn forward(close: &[f64], e: usize, h: usize) -> Option<f64> {
    Some(close.get(e + h)? / close[e] - 1.0)
}

/// `window`: `close[base+h] / close[base] - 1`, across the event itself.
/// `base` is `e - 1` for a row, [`earnings_base`] for an earnings row.
#[must_use]
pub fn window(close: &[f64], base: usize, h: usize) -> Option<f64> {
    Some(close.get(base + h)? / close[base] - 1.0)
}

/// The last close before an earnings report on `day` (its UTC midnight):
/// `bmo`, the prior session's; `amc`, the report day's.
#[must_use]
pub fn earnings_base(starts: &[i64], day: i64, timing: Timing) -> Option<usize> {
    let before = match timing {
        Timing::Bmo => day,
        Timing::Amc => day + 86_400,
    };
    starts
        .partition_point(|&start| start < before)
        .checked_sub(1)
}

/// `like_latest`: `x` within `within` of `latest`'s size, of the same sign.
#[must_use]
pub fn like_latest(x: f64, latest: f64, within: f64) -> bool {
    let sign = |v: f64| (v > 0.0) as i8 - (v < 0.0) as i8;
    (x - latest).abs() <= within * latest.abs() && sign(x) == sign(latest)
}

/// What a study scores against, beside its events.
#[derive(Debug, Clone)]
pub struct Frame<'a> {
    pub hit: Hit,
    /// The benchmark's symbol, when returns are relative to it.
    pub benchmark: Option<&'a str>,
    /// One bar of the timeframe, singular: "day", "hour".
    pub bar: &'a str,
    pub horizons: &'a [Horizon],
    /// Every bar start of every symbol, ascending, deduplicated: the union
    /// calendar `Horizon::Bars` thins on.
    pub calendar: &'a [i64],
    /// Each session's start, ascending: what `Horizon::Session` thins on.
    pub sessions: &'a [i64],
    /// Studies sharing this one's lineage root, this one included: at least 1.
    pub variants: u32,
    /// Dollars per point per contract, or per share for a stock: the one
    /// symbol's; `None` across symbols or where Taji knows none.
    pub multiplier: Option<f64>,
}

/// One separate period: the events entering on one bar, as their mean.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Period {
    /// The entry bar's start.
    pub at: i64,
    /// The events entering on it.
    pub events: usize,
    /// The mean of its events' returns.
    pub ret: f64,
    /// The mean of its events' moves, first close to last, in price units.
    pub points: f64,
    /// The hit rule held on the mean outcome.
    pub hit: bool,
    /// The mean of its events' quoted spreads; absent unless every event entering on it carries one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost: Option<QuotedSpread>,
    /// Its one event's earnings move implied by the options at the base session's close, a
    /// fraction, where Taji recorded that chain; absent otherwise or where several events entered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub implied: Option<f64>,
}

/// One horizon, scored.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Scored {
    pub horizon: Horizon,
    /// Events with an outcome at this horizon, before pooling and thinning.
    pub events: usize,
    /// The distinct sessions (UTC days without them) those events entered on.
    #[serde(default)]
    pub days: usize,
    /// Every separate period; `n` is this count.
    pub all: Tally,
    /// The last `ceil(n / 5)` periods.
    pub recent: Tally,
    /// The periods before them.
    pub rest: Tally,
    /// A rate, or under the floor the cases alone.
    pub finding: Finding,
    /// Hits in counts, beside the base rate on the same denominator.
    pub lead: String,
    /// The verdict's sentence.
    pub verdict: String,
    /// The trade the hit implies over `all`'s periods; `null` with no side or none.
    pub edge: Option<Edge>,
}

/// The trade the hit implies (`up`, or closes above: long; `down`, or closes below: short): before costs, and after them in `net` where quotes were read.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Edge {
    pub side: Side,
    /// Periods whose `points` went the side's way (> 0 long, < 0 short), of `all.n`.
    pub wins: usize,
    /// The periods' mean `points`, signed so the side's way is positive.
    pub points: f64,
    /// `points` × the symbol's multiplier: dollars a contract (a share for a stock); `null` without one.
    pub usd: Option<f64>,
    /// The periods' mean return, a fraction, signed as `points` is: a percent distribution's EV.
    pub ret: f64,
    /// The same edge over the periods a quote was read for, each less its own cost; absent where none was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub net: Option<Net>,
}

/// The edge over the periods a quote was read for, each less its own cost.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Net {
    /// Periods with a cost, of `all.n`.
    pub n: usize,
    /// Those whose signed points less `cost.points` are above zero; their
    /// signed return less `cost.ret`, where `points` is absent.
    pub wins: usize,
    /// Their mean signed points less cost; absent where any period's cost
    /// has no points.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub points: Option<f64>,
    /// `points` × the multiplier; null without one or without `points`.
    pub usd: Option<f64>,
    /// Their mean signed return less `cost.ret`.
    pub ret: f64,
    /// Their mean quoted spread, `cost.ret`: a round trip's cost as a fraction.
    pub spread: f64,
}

/// The way an edge trades.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "EdgeSide")]
pub enum Side {
    Long,
    Short,
}

/// The side a hit trades, `None` with a benchmark (points are raw price, not
/// relative to it) or a hit with no side.
#[must_use]
pub fn sided(hit: &Hit, benchmark: Option<&str>) -> Option<Side> {
    match hit {
        _ if benchmark.is_some() => None,
        Hit::Up
        | Hit::Touches {
            closes: Some(Closes::Above),
            ..
        } => Some(Side::Long),
        Hit::Down
        | Hit::Touches {
            closes: Some(Closes::Below),
            ..
        } => Some(Side::Short),
        _ => None,
    }
}

/// `periods`' edge under `frame`: none for a hit with no side, a benchmark,
/// or no periods.
fn edge(periods: &[Period], frame: &Frame) -> Option<Edge> {
    if periods.is_empty() {
        return None;
    }
    let side = sided(&frame.hit, frame.benchmark)?;
    let sign = if side == Side::Long { 1.0 } else { -1.0 };
    let net = {
        let costed: Vec<(&Period, QuotedSpread)> = (periods.iter())
            .filter_map(|p| Some((p, p.cost?)))
            .collect();
        let mean = |of: &dyn Fn(&Period, QuotedSpread) -> f64| {
            costed.iter().map(|&(p, c)| of(p, c)).sum::<f64>() / costed.len() as f64
        };
        (!costed.is_empty()).then(|| {
            let pointed = costed.iter().all(|(_, c)| c.points.is_some());
            let net = |p: &Period, c: QuotedSpread| match c.points {
                Some(points) if pointed => sign * p.points - points,
                _ => sign * p.ret - c.ret,
            };
            let points = pointed.then(|| mean(&net));
            Net {
                n: costed.len(),
                wins: costed.iter().filter(|&&(p, c)| net(p, c) > 0.0).count(),
                points,
                usd: points.zip(frame.multiplier).map(|(points, m)| points * m),
                ret: mean(&|p, c| sign * p.ret - c.ret),
                spread: mean(&|_, c| c.ret),
            }
        })
    };
    let points = periods.iter().map(|p| sign * p.points).sum::<f64>() / periods.len() as f64;
    Some(Edge {
        side,
        wins: periods.iter().filter(|p| sign * p.points > 0.0).count(),
        points,
        usd: frame.multiplier.map(|m| points * m),
        ret: periods.iter().map(|p| sign * p.ret).sum::<f64>() / periods.len() as f64,
        net,
    })
}

/// Counts over a run of periods, tested where they reach the floor.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Tally {
    /// Separate periods.
    pub n: usize,
    /// Those whose mean outcome hit.
    pub hits: usize,
    /// The Wilson 95% interval on `hits / n`, `[lo, hi]`; absent where `n` is 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interval: Option<[f64; 2]>,
    /// `null` under the floor of 30 cases.
    pub test: Option<Test>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Test {
    /// The base rate on this tally's `n`, rounded.
    pub base_hits: usize,
    /// The exact two-sided binomial test of `hits` of `n` at the base rate.
    pub p: f64,
    /// 0.05 divided by the variant count: `p` under it is a difference.
    pub bar: f64,
    /// `usual`, `more_often` or `less_often`.
    pub verdict: Verdict,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Usual,
    MoreOften,
    LessOften,
}

impl Verdict {
    /// The verdict's sentence.
    #[must_use]
    pub fn words(self) -> &'static str {
        match self {
            Self::Usual => "no different from usual",
            Self::MoreOften => "more often than usual",
            Self::LessOften => "less often than usual",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
#[schemars(rename = "StudyFinding")]
pub enum Finding {
    /// Under the floor of 30 cases: no rate and no quantiles, only the cases.
    Insufficient { cases: Vec<Period> },
    /// At or over the floor, in a study run with `each_event`: every case,
    /// and no mean or quantiles.
    EachEvent { cases: Vec<Period> },
    /// At or over the floor: the base rate and the periods' distribution.
    Rate {
        /// The share of eligible bars that hit; under `touches` or a threshold
        /// from each event's row, the mean over the periods of the share that
        /// hit at each event's own distance or threshold.
        base: f64,
        /// Of the periods' returns.
        mean: f64,
        /// At the 10th, 25th, 50th, 75th and 90th percentiles.
        quantiles: [f64; 5],
        /// The median of the returns' sizes: how far it typically moved,
        /// either way.
        median_abs: f64,
    },
}

/// A parameter Taji defaulted (Guide11).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Assumed {
    /// The spec member defaulted.
    pub param: String,
    /// What it was taken as.
    pub value: AssumedValue,
}

/// What a defaulted parameter was taken as.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum AssumedValue {
    /// A word: `forward`, `up`, `D`, `the first bar held`.
    Word(String),
    /// A UTC second.
    Utc(i64),
    /// Bar counts: `horizons`.
    Bars(Vec<usize>),
}

impl std::fmt::Display for AssumedValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Word(word) => f.write_str(word),
            Self::Utc(utc) => write!(f, "{utc}"),
            Self::Bars(bars) => {
                let bars: Vec<String> = bars.iter().map(ToString::to_string).collect();
                write!(f, "[{}]", bars.join(","))
            }
        }
    }
}

/// The base rate's bars at one horizon, every symbol's, each judged alone as
/// it was measured: counts, never the bars.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Base {
    /// Eligible bars with an outcome at this horizon.
    pub of: usize,
    /// Those that hit; unread where `own` is kept.
    pub hits: usize,
    /// Under a threshold from each event's row or `touches`, how far each bar
    /// went, for each event's own to judge ([`Self::judge`]): its return's
    /// size, or its lowest and its highest [`Outcome::reach`], each as a
    /// distance its way; `None` otherwise.
    pub own: Option<[Vec<f64>; 2]>,
    /// Under a distribution, bars per [`bin`] of their move in its
    /// [`Unit`]; `None` otherwise.
    pub bins: Option<BTreeMap<i64, usize>>,
}

impl Base {
    /// Counts `o`, judged by `hit` at its own threshold, or keeps how far it
    /// went; with `bins` and kept bins, bins its move too.
    pub fn count(&mut self, o: &Outcome, hit: &Hit, bins: Option<(Unit, f64)>) {
        self.of += 1;
        match &mut self.own {
            Some([sizes, _]) if *hit == Hit::Exceeds => sizes.push(o.ret.abs()),
            Some([down, up]) => {
                down.push(-o.reach[0]);
                up.push(o.reach[1]);
            }
            None => self.hits += usize::from(hits(hit, o, o.threshold)),
        }
        if let (Some((unit, width)), Some(kept)) = (bins, &mut self.bins) {
            *kept.entry(bin(unit.of(o), width) as i64).or_default() += 1;
        }
    }

    /// `other`'s bars counted in with these, what it kept for its own
    /// symbol's events aside.
    pub fn add(&mut self, other: &Self) {
        self.of += other.of;
        self.hits += other.hits;
        if let Some(bins) = &other.bins {
            let into = self.bins.get_or_insert_default();
            for (&bin, &bars) in bins {
                *into.entry(bin).or_default() += bars;
            }
        }
    }

    /// Gives each of `events`, all of these bars' symbol, the share of them
    /// that hit at its own threshold or distance at horizon `at`
    /// ([`Outcome::usual`]); nothing where one threshold judged every bar.
    pub fn judge(&self, hit: &Hit, events: &mut [Event], at: usize) {
        for (way, went) in self.own.iter().flatten().enumerate() {
            let mut marked: Vec<(f64, &mut Outcome)> = (events.iter_mut())
                .filter_map(|event| event.outcomes[at].as_mut())
                .map(|o| (mark(hit, o), o))
                .filter(|((on, _), _)| *on == way)
                .map(|((_, mark), o)| (mark, o))
                .collect();
            marked.sort_unstable_by(|(a, _), (b, _)| a.total_cmp(b));
            // Bars far outnumber events: each finds its place among their marks, never the reverse.
            let mut stopped = vec![0_usize; marked.len() + 1];
            for &far in went {
                stopped[marked.partition_point(|(mark, _)| *mark < far)] += 1;
            }
            let mut short = 0;
            for ((_, o), stopped) in marked.into_iter().zip(stopped) {
                short += stopped;
                o.usual = Some((self.of - short) as f64 / self.of as f64);
            }
        }
    }
}

/// How far a bar must go past to hit as event `o` does, and which way of
/// [`Base::own`]. A bar reaches its own first close, so a level on the
/// event's (0) is traded through by every bar, and closed past by one that moved.
fn mark(hit: &Hit, o: &Outcome) -> (usize, f64) {
    match hit {
        Hit::Touches { closes, .. } => match closes {
            Some(Closes::Below) => (0, -o.level),
            Some(Closes::Above) => (1, o.level),
            // Traded through at the level itself.
            None if o.level <= 0.0 => (0, (-o.level).next_down()),
            None => (1, o.level.next_down()),
        },
        _ => (0, o.threshold),
    }
}

/// Whether a `touches` hit holds on `reach` at `level`: price traded through
/// it, or under `closes` a close past it on that side.
#[must_use]
pub fn touched(hit: &Hit, reach: [f64; 2], level: f64) -> bool {
    match hit {
        Hit::Touches {
            closes: Some(Closes::Below),
            ..
        } => reach[0] < level,
        Hit::Touches {
            closes: Some(Closes::Above),
            ..
        } => reach[1] > level,
        _ => super::path::through(reach, level),
    }
}

/// The usual rate of each of `periods` at horizon `at`: the mean of its
/// events' own ([`Outcome::usual`]), or `base`'s where the spec judged every
/// bar alike.
fn usual(periods: &[Period], events: &[Event], at: usize, base: &Base) -> Vec<f64> {
    let mut own: BTreeMap<i64, Vec<f64>> = BTreeMap::new();
    for event in events {
        if let Some(usual) = event.outcomes[at].and_then(|o| o.usual) {
            own.entry(event.at).or_default().push(usual);
        }
    }
    (periods.iter())
        .map(|period| match own.get(&period.at) {
            Some(rates) => mean_rate(rates),
            None => base.hits as f64 / base.of as f64,
        })
        .collect()
}

/// The mean of `rates`, at least one, taken about the first: equal rates keep
/// their exact figure.
fn mean_rate(rates: &[f64]) -> f64 {
    rates[0] + rates.iter().map(|rate| rate - rates[0]).sum::<f64>() / rates.len() as f64
}

/// Each of `frame.horizons` scored: `events` against `base`, one per
/// horizon, unthinned.
#[must_use]
pub fn score(events: &[Event], base: &[Base], frame: &Frame) -> Vec<Scored> {
    frame
        .horizons
        .iter()
        .enumerate()
        .map(|(at, &horizon)| {
            let counted = (events.iter()).filter(|e| e.outcomes[at].is_some()).count();
            let days = (events.iter().filter(|e| e.outcomes[at].is_some()))
                .map(|e| match frame.sessions.partition_point(|&s| s <= e.at) {
                    0 => (false, e.at.div_euclid(86_400)),
                    i => (true, frame.sessions[i - 1]),
                })
                .collect::<BTreeSet<_>>()
                .len();
            let periods = thin(periods(events, at, &frame.hit), horizon, frame);
            let rates = usual(&periods, events, at, &base[at]);
            let n = periods.len();
            let tally = |of: std::ops::Range<usize>| {
                self::tally(&periods[of.clone()], &rates[of], frame.variants)
            };
            let split = n - n.div_ceil(5);
            let (all, recent, rest) = (tally(0..n), tally(split..n), tally(0..split));
            let word = hit_word(&frame.hit, frame.benchmark);
            let (lead, verdict) = match all.test {
                None => (
                    format!("{word} {} of {n} times", all.hits),
                    format!("insufficient: {n} separate periods, under {FLOOR}"),
                ),
                Some(test) => (
                    format!(
                        "{word} {} of {n} times; any {}, {} of {n}",
                        all.hits,
                        span(horizon, frame.bar),
                        test.base_hits
                    ),
                    test.verdict.words().to_owned(),
                ),
            };
            let edge = edge(&periods, frame);
            Scored {
                horizon,
                events: counted,
                days,
                all,
                recent,
                rest,
                finding: if all.test.is_none() {
                    Finding::Insufficient { cases: periods }
                } else {
                    let rets: Vec<f64> = periods.iter().map(|p| p.ret).collect();
                    Finding::Rate {
                        base: mean_rate(&rates),
                        mean: rets.iter().sum::<f64>() / n as f64,
                        quantiles: quantiles(&rets),
                        median_abs: median_abs(&rets),
                    }
                },
                edge,
                lead,
                verdict,
            }
        })
        .collect()
}

/// A kept card's count since Keep (Evidence7).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SinceKept {
    /// Separate periods at the first horizon entering after Keep.
    pub n: usize,
    /// Those that hit.
    pub hits: usize,
    /// The count in words: a count at any n, never a rate.
    pub lead: String,
}

/// The periods at `frame`'s first horizon, thinned as the card's are, that
/// enter after `kept`: computed afresh each run, never incremented. Each
/// event's [`Event::observed`] outcome, so a stated event is not counted
/// (its source, not Taji, says it entered after Keep) and holds no position.
#[must_use]
pub fn since_kept(events: &[Event], kept: i64, frame: &Frame) -> SinceKept {
    let observed =
        (events.iter()).filter_map(|event| Some((event.at, event.observed?, None, None)));
    let after: Vec<Period> = thin(pooled(observed, &frame.hit), frame.horizons[0], frame)
        .into_iter()
        .filter(|p| p.at > kept)
        .collect();
    let (n, hits) = (after.len(), after.iter().filter(|p| p.hit).count());
    let word = hit_word(&frame.hit, frame.benchmark);
    SinceKept {
        n,
        hits,
        lead: format!(
            "since kept on {}: {word} {hits} of {n} times",
            super::card::date(kept)
        ),
    }
}

/// `periods` counted, and tested at the mean of `rates`, each one's usual
/// rate: where they differ, the binomial's spread is wider than the truth's,
/// so a verdict errs towards usual.
fn tally(periods: &[Period], rates: &[f64], variants: u32) -> Tally {
    let n = periods.len();
    let hits = periods.iter().filter(|p| p.hit).count();
    let test = (n >= FLOOR).then(|| {
        let rate = mean_rate(rates);
        let p = binomial(hits, n, rate);
        let bar = ALPHA / f64::from(variants);
        Test {
            base_hits: (rate * n as f64).round() as usize,
            p,
            bar,
            verdict: if p >= bar {
                Verdict::Usual
            } else if hits as f64 > rate * n as f64 {
                Verdict::MoreOften
            } else {
                Verdict::LessOften
            },
        }
    });
    Tally {
        n,
        hits,
        interval: wilson(hits, n),
        test,
    }
}

fn wilson(hits: usize, n: usize) -> Option<[f64; 2]> {
    (n > 0).then(|| {
        let (p, n) = (hits as f64 / n as f64, n as f64);
        let z2 = Z95 * Z95;
        let scale = 1.0 + z2 / n;
        let centre = (p + z2 / (2.0 * n)) / scale;
        let half = Z95 * (p * (1.0 - p) / n + z2 / (4.0 * n * n)).sqrt() / scale;
        [(centre - half).max(0.0), (centre + half).min(1.0)]
    })
}

/// The events with an outcome at horizon `at`, pooled by entry bar, ascending:
/// each period's outcome is the mean of its events', judged by `hit` against
/// their mean threshold, a `touches` by most of its events; a period of one
/// event carries its implied move.
pub(super) fn periods(events: &[Event], at: usize, hit: &Hit) -> Vec<Period> {
    pooled(
        (events.iter())
            .filter_map(|event| Some((event.at, event.outcomes[at]?, event.cost, event.implied))),
        hit,
    )
}

/// `outcomes`, each an entry bar's start, an outcome, its cost and its
/// implied move, pooled as [`periods`] pools them.
fn pooled(
    outcomes: impl IntoIterator<Item = (i64, Outcome, Option<QuotedSpread>, Option<f64>)>,
    hit: &Hit,
) -> Vec<Period> {
    // Per bar: events, touches, summed outcome, the costed events' count and summed cost, and
    // the last event's implied move.
    type Pool = (
        usize,
        usize,
        Outcome,
        (usize, Option<f64>, f64),
        Option<f64>,
    );
    let mut by: BTreeMap<i64, Pool> = BTreeMap::new();
    for (at, o, cost, implied) in outcomes {
        let (count, touched, sum, costed, last) = by.entry(at).or_insert((
            0,
            0,
            Outcome {
                ret: 0.0,
                favour: 0.0,
                against: 0.0,
                threshold: 0.0,
                touched: false,
                reach: [0.0; 2],
                level: 0.0,
                usual: None,
                points: 0.0,
            },
            (0, Some(0.0), 0.0),
            None,
        ));
        *count += 1;
        *last = implied;
        if let Some(cost) = cost {
            costed.0 += 1;
            costed.1 = costed.1.zip(cost.points).map(|(sum, points)| sum + points);
            costed.2 += cost.ret;
        }
        *touched += usize::from(o.touched);
        sum.ret += o.ret;
        sum.favour += o.favour;
        sum.against += o.against;
        sum.threshold += o.threshold;
        sum.points += o.points;
    }
    by.into_iter()
        .map(|(at, (events, touched, sum, costed, last))| {
            let mean = |v: f64| v / events as f64;
            let outcome = Outcome {
                ret: mean(sum.ret),
                favour: mean(sum.favour),
                against: mean(sum.against),
                threshold: mean(sum.threshold),
                touched: 2 * touched > events,
                reach: [0.0; 2],
                level: 0.0,
                usual: None,
                points: mean(sum.points),
            };
            Period {
                at,
                events,
                ret: outcome.ret,
                points: outcome.points,
                hit: hits(hit, &outcome, outcome.threshold),
                cost: (costed.0 == events).then(|| QuotedSpread {
                    points: costed.1.map(mean),
                    ret: mean(costed.2),
                }),
                implied: last.filter(|_| events == 1),
            }
        })
        .collect()
}

/// Whether `o` hits: its return's sign or size against `threshold`, its
/// runs, or its touch.
fn hits(hit: &Hit, o: &Outcome, threshold: f64) -> bool {
    match hit {
        Hit::Up => o.ret > 0.0,
        Hit::Down => o.ret < 0.0,
        Hit::Exceeds => o.ret.abs() > threshold,
        Hit::Excursion => o.favour > o.against,
        Hit::Touches { .. } => o.touched,
    }
}

/// `periods` (ascending) kept greedily, earliest first, only where at least
/// one horizon past the last kept: `h` bars on the union calendar, or the
/// next session.
pub(super) fn thin(periods: Vec<Period>, horizon: Horizon, frame: &Frame) -> Vec<Period> {
    let (step, ticks) = match horizon {
        Horizon::Bars(h) => (h, frame.calendar),
        Horizon::Session => (1, frame.sessions),
    };
    let mut last: Option<usize> = None;
    periods
        .into_iter()
        .filter(|period| {
            let here = ticks.partition_point(|&s| s <= period.at).saturating_sub(1);
            let keep = last.is_none_or(|last| here >= last + step);
            if keep {
                last = Some(here);
            }
            keep
        })
        .collect()
}

/// The exact two-sided binomial test of `k` of `n` at rate `p`, as R's
/// `binom.test`: the sum of P(X = i) over every i with P(X = i) ≤ P(X = k).
#[must_use]
pub fn binomial(k: usize, n: usize, p: f64) -> f64 {
    let ln_fact: Vec<f64> = std::iter::once(0.0)
        .chain((1..=n).scan(0.0, |sum, i| {
            *sum += (i as f64).ln();
            Some(*sum)
        }))
        .collect();
    // 0 · ln 0 is 0: a base rate of 0 or 1 puts all mass on one count.
    let pmf: Vec<f64> = (0..=n)
        .map(|i| {
            let mut ln = ln_fact[n] - ln_fact[i] - ln_fact[n - i];
            if i > 0 {
                ln += i as f64 * p.ln();
            }
            if i < n {
                ln += (n - i) as f64 * (1.0 - p).ln();
            }
            ln.exp()
        })
        .collect();
    // R's relative tolerance: a count as likely as `k` but for rounding is
    // included, so a symmetric case keeps its mirror.
    let at = pmf[k] * (1.0 + 1e-7);
    pmf.iter().filter(|&&q| q <= at).sum::<f64>().min(1.0)
}

/// Linear (R type 7) quantiles of `values` at [`QUANTILES`].
#[must_use]
pub fn quantiles(values: &[f64]) -> [f64; 5] {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    QUANTILES.map(|q| {
        let h = (sorted.len() - 1) as f64 * q;
        let lo = h.floor() as usize;
        let hi = (lo + 1).min(sorted.len() - 1);
        sorted[lo] + (h - lo as f64) * (sorted[hi] - sorted[lo])
    })
}

/// The median of `values`' sizes, linear as [`quantiles`].
#[must_use]
pub fn median_abs(values: &[f64]) -> f64 {
    let sizes: Vec<f64> = values.iter().map(|v| v.abs()).collect();
    quantiles(&sizes)[2]
}

/// What a distribution bins: moves in price units at the spec's `bins`, or,
/// a `path` without `bins`, its returns at the row's horizon in percent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "DistributionUnit")]
pub enum Unit {
    Price,
    Percent,
}

impl Unit {
    /// `o`'s move in this unit.
    #[must_use]
    pub fn of(self, o: &Outcome) -> f64 {
        match self {
            Self::Price => o.points,
            Self::Percent => o.ret * 100.0,
        }
    }
}

/// The periods' moves binned beside the base's, on the same n.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Distribution {
    /// What `width`, `from` and `quantiles` are in.
    pub unit: Unit,
    /// The spec's `bins`; 1 in percent.
    pub width: f64,
    /// The first bin's lower edge, a multiple of `width`.
    pub from: f64,
    /// Periods per bin from `from` up: bin i is [from + i·width, from + (i+1)·width).
    pub counts: Vec<usize>,
    /// The base's bars (each eligible bar; under `touches`, each session open) in each same bin, as a share of all of them times n, rounded.
    pub base: Vec<usize>,
    /// The base's bars below the first bin, scaled to n as `base` is.
    #[serde(default)]
    pub below: usize,
    /// The base's bars above the last bin, scaled to n as `base` is.
    #[serde(default)]
    pub above: usize,
    /// The periods' moves at QUANTILES, in `unit`.
    pub quantiles: [f64; 5],
}

/// The bin of a move `points` at `width`, in f64: the epsilon keeps a float
/// just under an edge (0.3 / 0.1) in the bin it names.
#[must_use]
pub fn bin(points: f64, width: f64) -> f64 {
    (points / width + 1e-9).floor()
}

/// The periods at horizon `at`, thinned as the card's are, their moves
/// (each the mean move in `unit` of its events) binned at `width` beside
/// `base`'s bars scaled to their n: `None` under [`FLOOR`] or past [`MAX_BINS`].
#[must_use]
pub fn distribution(
    events: &[Event],
    at: usize,
    base: &Base,
    frame: &Frame,
    (unit, width): (Unit, f64),
) -> Option<Distribution> {
    let kept = thin(periods(events, at, &frame.hit), frame.horizons[at], frame);
    if kept.len() < FLOOR {
        return None;
    }
    let mut sums: BTreeMap<i64, (f64, usize)> = BTreeMap::new();
    for event in events {
        if let Some(o) = event.outcomes[at] {
            let (sum, count) = sums.entry(event.at).or_default();
            *sum += unit.of(&o);
            *count += 1;
        }
    }
    let moves: Vec<f64> = (kept.iter())
        .map(|period| {
            let (sum, count) = sums[&period.at];
            sum / count as f64
        })
        .collect();
    let bins: Vec<f64> = moves.iter().map(|&p| bin(p, width)).collect();
    let low = bins.iter().copied().fold(f64::INFINITY, f64::min);
    let high = bins.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    if high - low + 1.0 > MAX_BINS as f64 {
        return None;
    }
    let mut counts = vec![0; (high - low) as usize + 1];
    for b in bins {
        counts[(b - low) as usize] += 1;
    }
    let n = kept.len() as f64;
    let held = |i: usize| {
        (base.bins.as_ref())
            .and_then(|bins| bins.get(&(low as i64 + i as i64)))
            .map_or(0, |&bars| bars)
    };
    let first = low as i64;
    let past = first + counts.len() as i64;
    let beyond = |outside: &dyn Fn(i64) -> bool| {
        let bars: usize = (base.bins.iter().flatten())
            .filter(|&(&key, _)| outside(key))
            .map(|(_, &bars)| bars)
            .sum();
        (n * bars as f64 / base.of as f64).round() as usize
    };
    Some(Distribution {
        unit,
        width,
        from: low * width,
        base: (0..counts.len())
            .map(|i| (n * held(i) as f64 / base.of as f64).round() as usize)
            .collect(),
        counts,
        below: beyond(&|key| key < first),
        above: beyond(&|key| key >= past),
        quantiles: quantiles(&moves),
    })
}

/// How many of `offsets` (each in `0..len`, a position in the span) fall in
/// each tenth of the span: where the highs, or the lows, came.
#[must_use]
pub fn deciles(offsets: &[usize], len: usize) -> [usize; 10] {
    let mut counts = [0; 10];
    for &offset in offsets {
        counts[offset * 10 / len] += 1;
    }
    counts
}

/// `today`'s percentile: the share of `values` at or below `value`.
#[must_use]
pub fn percentile(value: f64, values: &[f64]) -> f64 {
    values.iter().filter(|&&v| v <= value).count() as f64 / values.len() as f64
}

fn hit_word(hit: &Hit, benchmark: Option<&str>) -> String {
    match (hit, benchmark) {
        (Hit::Up, None) => "up".to_owned(),
        (Hit::Down, None) => "down".to_owned(),
        (Hit::Up, Some(benchmark)) => format!("ahead of {benchmark}"),
        (Hit::Down, Some(benchmark)) => format!("behind {benchmark}"),
        (Hit::Exceeds, None) => "beyond the threshold".to_owned(),
        (Hit::Exceeds, Some(benchmark)) => format!("beyond the threshold relative to {benchmark}"),
        // A benchmark is refused beside an excursion and a touch: neither moves with it.
        (Hit::Excursion, _) => "ran further for than against".to_owned(),
        (Hit::Touches { level, closes }, _) => {
            let verb = match closes {
                None => "traded through",
                Some(Closes::Below) => "closed below",
                Some(Closes::Above) => "closed above",
            };
            match level {
                Level::Figure(level) => format!("{verb} {level}"),
                Level::Column { column } => format!("{verb} its row's {column}"),
            }
        }
    }
}

/// "day", "five days", "session".
fn span(horizon: Horizon, bar: &str) -> String {
    const WORDS: [&str; 11] = [
        "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
    ];
    match horizon {
        Horizon::Session => "session".to_owned(),
        Horizon::Bars(1) => bar.to_owned(),
        Horizon::Bars(h @ 2..=10) => format!("{} {bar}s", WORDS[h]),
        Horizon::Bars(h) => format!("{h} {bar}s"),
    }
}

/// The costs line (Evidence6): `net` where an edge was netted of the quoted spread.
#[must_use]
pub fn costs(net: bool) -> &'static str {
    if net {
        "The edge is also net of half the quoted spread each way where a quote was read at entry; counts and rates are before costs."
    } else {
        "Before costs."
    }
}

/// A row's net edge as a line: "1 day: long, net of the spread quoted at entry: 3 of 5 periods ahead, +0.4% a period after 0.02% a round trip."
#[must_use]
pub fn net_line(horizon: &str, side: Side, net: &Net) -> String {
    let side = match side {
        Side::Long => "long",
        Side::Short => "short",
    };
    format!(
        "{horizon}: {side}, net of the spread quoted at entry: {} of {} periods ahead, {:+.1}% a period after {:.2}% a round trip.",
        net.wins,
        net.n,
        net.ret * 100.0,
        net.spread * 100.0
    )
}

/// Every input that was not point-in-time, named; `None` when there is none.
#[must_use]
pub fn not_point_in_time(inputs: &[&str]) -> Option<String> {
    (!inputs.is_empty()).then(|| format!("Not point-in-time: {}.", inputs.join(", ")))
}

/// What Taji assumed, in one line; `None` when nothing was.
#[must_use]
pub fn assumed(assumed: &[Assumed]) -> Option<String> {
    (!assumed.is_empty()).then(|| {
        let each: Vec<String> = assumed
            .iter()
            .map(|Assumed { param, value }| format!("{param} {value}"))
            .collect();
        format!("Assumed: {}.", each.join(", "))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const UP: Frame = Frame {
        hit: Hit::Up,
        benchmark: None,
        bar: "day",
        horizons: &[Horizon::Bars(5)],
        calendar: &[],
        sessions: &[],
        variants: 1,
        multiplier: None,
    };

    fn calendar(len: i64) -> Vec<i64> {
        (0..len).collect()
    }

    fn outcome(ret: f64) -> Outcome {
        Outcome {
            ret,
            favour: 0.0,
            against: 0.0,
            threshold: 0.0,
            touched: false,
            reach: [0.0; 2],
            level: 0.0,
            usual: None,
            points: 0.0,
        }
    }

    fn event(at: i64, ret: f64) -> Event {
        Event {
            stated: false,
            at,
            outcomes: vec![Some(outcome(ret))],
            observed: Some(outcome(ret)),
            cost: None,
            implied: None,
        }
    }

    /// `n` events `horizon` bars apart, the last `hits` up.
    fn spaced(n: usize, hits: usize, horizon: usize) -> Vec<Event> {
        (0..n)
            .map(|i| event((i * horizon) as i64, if i >= n - hits { 1.0 } else { -1.0 }))
            .collect()
    }

    /// `of` eligible bars, `hits` of them up.
    fn base(hits: usize, of: usize) -> [Base; 1] {
        [Base {
            of,
            hits,
            own: None,
            bins: None,
        }]
    }

    /// An event per move, 5 bars apart: each its own period at horizon 5.
    fn moves(points: &[f64]) -> Vec<Event> {
        (points.iter().enumerate())
            .map(|(i, &points)| Event {
                stated: false,
                observed: None,
                cost: None,
                at: (i * 5) as i64,
                outcomes: vec![Some(Outcome {
                    points,
                    ..outcome(0.0)
                })],
                implied: None,
            })
            .collect()
    }

    /// A base counting `points` at `width`, in two halves merged.
    fn binned(points: &[f64], width: f64) -> Base {
        let half = |points: &[f64]| {
            let mut base = Base {
                bins: Some(BTreeMap::new()),
                ..Base::default()
            };
            for &p in points {
                base.count(
                    &Outcome {
                        points: p,
                        ..outcome(0.0)
                    },
                    &Hit::Up,
                    Some((Unit::Price, width)),
                );
            }
            base
        };
        let (first, second) = points.split_at(points.len() / 2);
        let mut base = half(first);
        base.add(&half(second));
        base
    }

    #[test]
    fn an_edge_takes_its_side_from_the_hit_and_counts_wins_its_way() {
        let calendar = calendar(40);
        let frame = |hit| Frame {
            hit,
            calendar: &calendar,
            ..UP
        };
        let edge = |hit, points: &[f64]| one(&moves(points), &base(0, 1), &frame(hit)).edge;
        // +3, -1, 0, +2: two up, one down, one flat (no win either way).
        let points = [3.0, -1.0, 0.0, 2.0];
        let long = edge(Hit::Up, &points).expect("up is long");
        assert_eq!(
            (long.side, long.wins, long.points, long.usd),
            (Side::Long, 2, 1.0, None)
        );
        let short = edge(Hit::Down, &points).expect("down is short");
        assert_eq!(
            (short.side, short.wins, short.points),
            (Side::Short, 1, -1.0)
        );
        let touches = |closes| Hit::Touches {
            level: Level::Figure(0.0),
            closes,
        };
        let below =
            edge(touches(Some(Closes::Below)), &[-2.0, -4.0]).expect("closes below is short");
        assert_eq!(
            (below.side, below.wins, below.points),
            (Side::Short, 2, 3.0)
        );
        assert_eq!(
            edge(touches(Some(Closes::Above)), &[1.0]).map(|e| e.side),
            Some(Side::Long)
        );
        assert_eq!(edge(Hit::Exceeds, &points), None);
        assert_eq!(edge(touches(None), &points), None);
        assert_eq!(edge(Hit::Up, &[]), None);
        let benched = Frame {
            benchmark: Some("SPY"),
            ..frame(Hit::Up)
        };
        assert_eq!(one(&moves(&points), &base(0, 1), &benched).edge, None);
        let priced = Frame {
            multiplier: Some(20.0),
            ..frame(Hit::Down)
        };
        let usd = one(&moves(&points), &base(0, 1), &priced)
            .edge
            .and_then(|e| e.usd);
        assert_eq!(usd, Some(-20.0));
        // Returns +2%, -1%: short's mean return its way is -0.5%.
        let returned = [event(0, 0.02), event(5, -0.01)];
        let ret = one(&returned, &base(0, 1), &frame(Hit::Down))
            .edge
            .map(|e| e.ret);
        assert!((ret.expect("down is short") + 0.005).abs() < 1e-12);
        // No side, no net either, though a quote was read.
        let events = quoted(&[(3.0, Some(1.0))]);
        assert_eq!(net(Hit::Exceeds, None, &events), None);
        assert_eq!(net(Hit::Up, Some("SPY"), &events), None);
        for (hit, benchmark, side) in [
            (Hit::Up, None, Some(Side::Long)),
            (Hit::Down, None, Some(Side::Short)),
            (Hit::Up, Some("SPY"), None),
            (Hit::Excursion, None, None),
        ] {
            assert_eq!(sided(&hit, benchmark), side, "{hit:?}, {benchmark:?}");
        }
    }

    /// A move just under an edge lands in the bin it names. The base's bars
    /// past either edge are counted, on the periods' n too.
    #[test]
    fn a_distribution_bins_the_periods_beside_the_base_on_one_n_from_the_floor_to_the_bin_cap() {
        assert_eq!(bin(0.3, 0.1), 3.0);
        assert_eq!(bin(-0.25, 0.1), -3.0);
        assert_eq!(bin(-0.1, 0.1), -1.0);
        assert_eq!(bin(0.0, 0.1), 0.0);

        let calendar = calendar(200);
        let frame = Frame {
            calendar: &calendar,
            ..UP
        };
        let each = |bars: &[(f64, usize)]| -> Vec<f64> {
            bars.iter().flat_map(|&(p, n)| vec![p; n]).collect()
        };
        for (case, points, base_points, of, counts, scaled, beyond, median) in [
            (
                "negative moves",
                &[(-0.25, 10), (0.0, 10), (0.3, 10)][..],
                // 20 base bars in bin -3, 30 in bin 0, 6 in bin 3, 4 past the periods' bins.
                &[(-0.25, 20), (0.05, 30), (0.3, 6), (0.75, 4)][..],
                60,
                [10, 0, 0, 10, 0, 0, 10],
                // round(30 × 20/60), round(30 × 30/60), round(30 × 6/60).
                [10, 0, 0, 15, 0, 0, 3],
                (0, 2),
                0.0,
            ),
            (
                "base bars beyond both edges",
                &[(-0.25, 15), (0.3, 15)][..],
                // 30 bars inside the bins, 6 below them (bin -9), 12 above (bin 8).
                &[(-0.25, 15), (0.3, 15), (-0.85, 6), (0.85, 12)][..],
                48,
                [15, 0, 0, 0, 0, 0, 15],
                // round(30 × 15/48).
                [9, 0, 0, 0, 0, 0, 9],
                // round(30 × 6/48), round(30 × 12/48).
                (4, 8),
                0.025_000_000_000_000_022,
            ),
        ] {
            let base = binned(&each(base_points), 0.1);
            assert_eq!(base.of, of, "{case}");
            let events = moves(&each(points));
            let d =
                distribution(&events, 0, &base, &frame, (Unit::Price, 0.1)).expect("at the floor");
            assert_eq!(d.width, 0.1, "{case}");
            assert!((d.from + 0.3).abs() < 1e-12, "{case}: {}", d.from);
            assert_eq!(d.counts, counts, "{case}");
            assert_eq!(d.base, scaled, "{case}");
            assert_eq!((d.below, d.above), beyond, "{case}");
            let inside: usize = d.base.iter().sum();
            assert_eq!(inside + d.below + d.above, 30, "{case}");
            assert_eq!(d.quantiles[2], median, "{case}");
        }

        let base = binned(&[0.0], 1.0);
        let drawn = |points: &[f64], width: f64| {
            distribution(&moves(points), 0, &base, &frame, (Unit::Price, width))
        };
        assert!(drawn(&[0.5; 29], 1.0).is_none(), "under the floor");
        assert!(drawn(&[0.5; 30], 1.0).is_some(), "at the floor");
        // 1e300 bins: refused before a vector is sized.
        let wide: Vec<f64> = (0..30).map(|i| f64::from(i % 2)).collect();
        assert!(drawn(&wide, 1e-300).is_none(), "past the bin cap");
    }

    fn one(events: &[Event], base: &[Base], frame: &Frame) -> Scored {
        let [scored] = &score(events, base, frame)[..] else {
            panic!("one horizon")
        };
        scored.clone()
    }

    #[test]
    fn since_kept_counts_the_periods_entering_after_keep_and_names_the_count() {
        let calendar = calendar(40);
        let frame = Frame {
            calendar: &calendar,
            ..UP
        };
        // Entering at 0, 5, … 25, the last two up.
        let since = since_kept(&spaced(6, 2, 5), 12, &frame);
        assert_eq!((since.n, since.hits), (3, 2));
        assert_eq!(since.lead, "since kept on 1970-01-01: up 2 of 3 times");
        assert_eq!(since_kept(&spaced(6, 2, 5), 25, &frame).n, 0);
        // A stated event, the up one entering at 20, has no observed outcome: not counted.
        let mut events = spaced(6, 2, 5);
        events[4].observed = None;
        let since = since_kept(&events, 12, &frame);
        assert_eq!((since.n, since.hits), (2, 1));
        assert_eq!(since.lead, "since kept on 1970-01-01: up 1 of 2 times");
    }

    /// Entry is the first bar starting at or after the instant a row is
    /// knowable (C4). A forward return runs from the entry bar's close; a
    /// window's from the close before it, a report's from the last close
    /// before the report.
    #[test]
    fn entry_is_the_first_bar_from_the_knowable_instant_and_a_window_opens_at_the_close_before() {
        let starts = [100, 200, 300];
        assert_eq!(entry(&starts, 200), Some(1));
        assert_eq!(entry(&starts, 201), Some(2));
        assert_eq!(entry(&starts, 50), Some(0));
        assert_eq!(entry(&starts, 301), None);

        let close = [100.0, 110.0, 121.0, 99.0];
        assert_eq!(forward(&close, 1, 2), Some(99.0 / 110.0 - 1.0));
        assert_eq!(forward(&close, 2, 2), None);
        // A row entering at e = 2 measures from e - 1: close[e+h-1] / close[e-1].
        assert_eq!(window(&close, 1, 1), Some(121.0 / 110.0 - 1.0));
        assert_eq!(window(&close, 1, 3), None);

        let day = 86_400;
        let starts = [0, day, 2 * day, 3 * day];
        // Reported on day 2: before its open, entering bar 2; after its close,
        // knowable at day 3's midnight, entering bar 3.
        assert_eq!(entry(&starts, 2 * day), Some(2));
        assert_eq!(entry(&starts, 3 * day), Some(3));
        assert_eq!(earnings_base(&starts, 2 * day, Timing::Bmo), Some(1));
        assert_eq!(earnings_base(&starts, 2 * day, Timing::Amc), Some(2));
        assert_eq!(earnings_base(&starts, 0, Timing::Bmo), None);
    }

    #[test]
    fn like_latest_holds_within_the_fraction_and_the_sign() {
        assert!(like_latest(1.25, 1.0, 0.25));
        assert!(!like_latest(1.5, 1.0, 0.25));
        assert!(like_latest(-0.75, -1.0, 0.25));
        assert!(!like_latest(0.05, -0.05, 2.0));
        assert!(like_latest(0.0, 0.0, 0.5));
    }

    /// Events entering on one bar (two symbols) are one period, their mean; it
    /// carries the implied move of a lone event, never a mean of several.
    #[test]
    fn events_entering_on_one_bar_pool_as_their_mean_where_the_horizon_fits() {
        let with = |at, outcomes: &[Option<Outcome>]| Event {
            observed: None,
            outcomes: outcomes.to_vec(),
            ..event(at, 0.0)
        };
        let sized = |ret, threshold| {
            let sized = Outcome {
                threshold,
                ..outcome(ret)
            };
            with(0, &[Some(sized)])
        };
        let run = |favour, against| {
            let run = Outcome {
                favour,
                against,
                ..outcome(0.0)
            };
            with(0, &[Some(run)])
        };
        let implied = |at, implied| Event {
            implied,
            ..event(at, 1.0)
        };
        let up = Some(outcome(1.0));
        let fitting = [with(0, &[up, None]), with(1, &[up, up])];
        let period = |at, events, ret, hit| Period {
            at,
            events,
            ret,
            points: 0.0,
            hit,
            cost: None,
            implied: None,
        };
        for (case, events, at, hit, want) in [
            (
                "two bars of two",
                &[event(3, 3.0), event(3, -1.0), event(4, 1.0), event(4, -2.0)][..],
                0,
                Hit::Up,
                vec![period(3, 2, 1.0, true), period(4, 2, -0.5, false)],
            ),
            (
                "a mean return of 2.5 against a mean threshold of 3",
                &[sized(5.0, 2.0), sized(0.0, 4.0)][..],
                0,
                Hit::Exceeds,
                vec![period(0, 2, 2.5, false)],
            ),
            (
                "a mean run of 1.5 for, 1.25 against",
                &[run(3.0, 1.0), run(0.0, 1.5)][..],
                0,
                Hit::Excursion,
                vec![period(0, 2, 0.0, true)],
            ),
            (
                "implied moves",
                &[
                    implied(0, Some(0.04)),
                    implied(1, Some(0.03)),
                    implied(1, Some(0.05)),
                    implied(2, None),
                ][..],
                0,
                Hit::Up,
                vec![
                    Period {
                        implied: Some(0.04),
                        ..period(0, 1, 1.0, true)
                    },
                    period(1, 2, 1.0, true),
                    period(2, 1, 1.0, true),
                ],
            ),
            (
                "a horizon both events fit",
                &fitting[..],
                0,
                Hit::Up,
                vec![period(0, 1, 1.0, true), period(1, 1, 1.0, true)],
            ),
            (
                "a horizon the first does not fit",
                &fitting[..],
                1,
                Hit::Up,
                vec![period(1, 1, 1.0, true)],
            ),
        ] {
            assert_eq!(periods(events, at, &hit), want, "{case}");
        }
    }

    /// Beside the periods, `days` counts the distinct sessions of the counted
    /// events, or their UTC days where no session holds them.
    #[test]
    fn overlapping_windows_count_once_on_the_union_calendar_or_per_session_and_days_once_each() {
        let kept = |scored: &Scored| match &scored.finding {
            Finding::Insufficient { cases } => cases.iter().map(|p| p.at).collect::<Vec<_>>(),
            _ => panic!("under the floor"),
        };
        // The calendar has a gap: 10 is the 6th bar, 5 bars past 2.
        let calendar = [0, 1, 2, 3, 4, 10, 11, 12, 13, 14, 20];
        let horizons = [Horizon::Bars(1), Horizon::Bars(5)];
        let frame = Frame {
            horizons: &horizons,
            calendar: &calendar,
            ..UP
        };
        let events: Vec<Event> = [0, 1, 2, 10, 11, 20]
            .map(|at| Event {
                stated: false,
                observed: None,
                cost: None,
                at,
                outcomes: vec![Some(outcome(1.0)); 2],
                implied: None,
            })
            .to_vec();
        let scored = score(&events, &[Base::default(), Base::default()], &frame);
        assert_eq!(kept(&scored[0]), [0, 1, 2, 10, 11, 20], "one bar");
        assert_eq!(kept(&scored[1]), [0, 10, 20], "five bars");
        assert_eq!((scored[1].events, scored[1].all.n), (6, 3));

        let frame = Frame {
            horizons: &[Horizon::Session],
            sessions: &[0, 10, 20],
            ..UP
        };
        let events: Vec<Event> = [0, 3, 12, 25, 27].map(|at| event(at, 1.0)).to_vec();
        let scored = one(&events, &base(1, 2), &frame);
        assert_eq!(kept(&scored), [0, 12, 25], "a session");

        let frame = Frame {
            sessions: &[0, 10, 20],
            ..UP
        };
        let mut events: Vec<Event> = [0, 3, 12, 25, 27].map(|at| event(at, 1.0)).to_vec();
        assert_eq!(one(&events, &base(1, 2), &frame).days, 3);
        events[2].outcomes[0] = None;
        assert_eq!(one(&events, &base(1, 2), &frame).days, 2);
        // No session starts at or before these events (daily bars each have one, so this is the events before the first): each event's UTC day.
        let day = 86_400;
        let daily: Vec<Event> = [0, 3_600, day, 2 * day + 60, 2 * day + 120]
            .map(|at| event(at, 1.0))
            .to_vec();
        assert_eq!(one(&daily, &base(1, 2), &UP).days, 3);
    }

    /// Under the floor a horizon lists its cases and no rate; from it, the
    /// rate reads beside the base's, unthinned and on the same denominator.
    #[test]
    fn a_horizon_lists_its_cases_under_the_floor_and_reads_a_rate_beside_the_base_from_it() {
        let calendar = calendar(300);
        let frame = Frame {
            calendar: &calendar,
            ..UP
        };
        let scored = one(&spaced(29, 20, 5), &base(1, 2), &frame);
        let Finding::Insufficient { cases } = &scored.finding else {
            panic!("29 periods is under the floor")
        };
        assert_eq!(cases.len(), 29);
        assert_eq!(scored.all.test, None);
        assert_eq!(scored.lead, "up 20 of 29 times");
        assert_eq!(
            scored.verdict,
            "insufficient: 29 separate periods, under 30"
        );
        let at_floor = one(&spaced(30, 20, 5), &base(1, 2), &frame);
        assert!(matches!(at_floor.finding, Finding::Rate { .. }));

        let scored = one(&spaced(41, 23, 5), &base(22, 41), &frame);
        let test = scored.all.test.expect("over the floor");
        assert_eq!(test.base_hits, 22);
        assert!((test.p - 0.875_821_336_338_361_1).abs() < 1e-12);
        assert_eq!(
            format!("{}: {}.", scored.lead, scored.verdict),
            "up 23 of 41 times; any five days, 22 of 41: no different from usual."
        );
        let Finding::Rate { base, .. } = scored.finding else {
            panic!("over the floor")
        };
        assert_eq!(base, 22.0 / 41.0);
    }

    /// Events alternate between two thresholds or two levels, so the base's
    /// rate is the mean of its rates at each, never its rate at their mean.
    #[test]
    fn a_threshold_or_a_level_off_each_events_row_judges_the_base_at_each_events_own() {
        let past = Hit::Exceeds;
        let touches = |closes| Hit::Touches {
            level: Level::Column {
                column: "prior_close".into(),
            },
            closes,
        };
        let sized = |ret| Outcome {
            ret,
            ..outcome(0.0)
        };
        let reached = |reach| Outcome {
            reach,
            ..outcome(0.0)
        };
        let sizes = [3.5, -1.5, 1.0, 0.5].map(sized);
        let reaches = [[-0.005, 0.015], [-0.01, 0.01], [0.0, 0.03], [-0.02, 0.005]].map(reached);
        let calendar = calendar(30);
        for (case, hit, benchmark, bars, own, rate, lead) in [
            (
                "2 of 4 sizes pass 1 and 1 of 4 passes 3; 1 of 4 passes their mean",
                past.clone(),
                None,
                sizes,
                [1.0, 3.0],
                0.375,
                "beyond the threshold 10 of 30 times; any day, 11 of 30",
            ),
            (
                "the same against a benchmark",
                past,
                Some("SPY"),
                sizes,
                [1.0, 3.0],
                0.375,
                "beyond the threshold relative to SPY 10 of 30 times; any day, 11 of 30",
            ),
            (
                "3 of 4 reach 1% up and 2 of 4 reach 1% down; all 4 reach their mean, 0",
                touches(None),
                None,
                reaches,
                [0.01, -0.01],
                0.625,
                "traded through its row's prior_close 10 of 30 times; any day, 19 of 30",
            ),
            (
                "all 4 reach their own close and 2 of 4 reach 1% down",
                touches(None),
                None,
                reaches,
                [0.0, -0.01],
                0.75,
                "traded through its row's prior_close 10 of 30 times; any day, 23 of 30",
            ),
            (
                "1 of 4 closes under 1% down and 2 of 4 under 0.5% down",
                touches(Some(Closes::Below)),
                None,
                reaches,
                [-0.01, -0.005],
                0.375,
                "closed below its row's prior_close 10 of 30 times; any day, 11 of 30",
            ),
            (
                "2 of 4 close over 1% up and 3 of 4 over 0.5% up",
                touches(Some(Closes::Above)),
                None,
                reaches,
                [0.01, 0.005],
                0.625,
                "closed above its row's prior_close 10 of 30 times; any day, 19 of 30",
            ),
        ] {
            let mut base = Base {
                own: Some(Default::default()),
                ..Base::default()
            };
            for bar in &bars {
                base.count(bar, &hit, None);
            }
            let mut events: Vec<Event> = (0..30_i64)
                .map(|i| {
                    let own = own[(i % 2) as usize];
                    let hits = i % 3 == 0;
                    let o = Outcome {
                        ret: if hits { 4.0 } else { 0.0 },
                        touched: hits,
                        threshold: own,
                        level: own,
                        ..outcome(0.0)
                    };
                    Event {
                        observed: None,
                        outcomes: vec![Some(o)],
                        ..event(i, 0.0)
                    }
                })
                .collect();
            base.judge(&hit, &mut events, 0);
            let frame = Frame {
                hit,
                benchmark,
                horizons: &[Horizon::Bars(1)],
                calendar: &calendar,
                ..UP
            };
            let scored = one(&events, &[base], &frame);
            let Finding::Rate { base, .. } = scored.finding else {
                panic!("over the floor")
            };
            assert_eq!((base, scored.lead.as_str()), (rate, lead), "{case}");
        }
    }

    #[test]
    fn a_counts_binomial_test_is_exact_and_its_interval_is_wilsons_95() {
        // Each `want` is R's `binom.test(k, n, p)$p.value`, computed in exact rationals.
        for (k, n, p, want) in [
            (7, 10, 0.5, 0.343_75),
            (9, 10, 0.5, 0.021_484_375),
            (2, 10, 0.1, 0.263_901_070_9),
            (30, 40, 0.5, 0.002_221_433_773_229_364_3),
            (5, 100, 0.2, 2.836_385_919_275_212_8e-5),
            (0, 30, 0.0, 1.0),
            (1, 30, 0.0, 0.0),
        ] {
            let got = binomial(k, n, p);
            assert!(
                (got - want).abs() <= 1e-9 * want.max(1e-6),
                "{k} of {n} at {p}: {got}"
            );
        }
        for (hits, n, want) in [
            (12, 30, [0.245_906, 0.576_796]),
            (0, 10, [0.0, 0.277_533]),
            (10, 10, [0.722_467, 1.0]),
        ] {
            let got = wilson(hits, n).expect("periods");
            for (got, want) in got.iter().zip(want) {
                assert!((got - want).abs() < 1e-6, "{hits} of {n}: {got} for {want}");
            }
        }
        assert_eq!(wilson(0, 0), None);
    }

    #[test]
    fn the_verdicts_bar_divides_by_the_variant_count() {
        let calendar = calendar(300);
        let events = spaced(40, 30, 5);
        // p = 0.00222: under 0.05 / 22, over 0.05 / 23.
        let at = |variants| {
            let frame = Frame {
                calendar: &calendar,
                variants,
                ..UP
            };
            let scored = one(&events, &base(1, 2), &frame);
            (
                scored.all.test.expect("over the floor").verdict,
                scored.verdict,
            )
        };
        assert_eq!(
            at(1),
            (Verdict::MoreOften, "more often than usual".to_owned())
        );
        assert_eq!(
            at(22),
            (Verdict::MoreOften, "more often than usual".to_owned())
        );
        assert_eq!(
            at(23),
            (Verdict::Usual, "no different from usual".to_owned())
        );
        let frame = Frame {
            calendar: &calendar,
            ..UP
        };
        let fewer = one(&spaced(40, 10, 5), &base(1, 2), &frame);
        assert_eq!(
            fewer.all.test.expect("over the floor").verdict,
            Verdict::LessOften
        );
        assert_eq!(fewer.verdict, "less often than usual");
    }

    #[test]
    fn the_recent_fifth_is_scored_apart_with_its_own_floor() {
        let calendar = calendar(1000);
        let frame = Frame {
            calendar: &calendar,
            ..UP
        };
        // 41 periods: the last ceil(41 / 5) = 9, under the floor.
        let scored = one(&spaced(41, 9, 5), &base(1, 4), &frame);
        assert_eq!(
            (scored.recent.n, scored.recent.hits, scored.recent.test),
            (9, 9, None)
        );
        assert_eq!((scored.rest.n, scored.rest.hits), (32, 0));
        assert_eq!(scored.rest.test.expect("32 periods").base_hits, 8);
        // 150 periods: the last 30 all up, tested on their own.
        let scored = one(&spaced(150, 30, 5), &base(1, 2), &frame);
        let recent = scored.recent.test.expect("30 periods");
        assert_eq!(
            (scored.recent.n, recent.base_hits, recent.verdict),
            (30, 15, Verdict::MoreOften)
        );
        assert_eq!(
            scored.rest.test.expect("120 periods").verdict,
            Verdict::LessOften
        );
    }

    /// A sample's quantiles are linear (type 7) and its median size is the
    /// middle one either way, on a card too; highs and lows count by tenth of
    /// the span, and today's percentile is the share at or below it.
    #[test]
    fn a_samples_quantiles_median_size_tenths_and_percentile_are_exact() {
        let got = quantiles(&[5.0, 1.0, 4.0, 2.0, 3.0]);
        for (got, want) in got.iter().zip([1.4, 2.0, 3.0, 4.0, 4.6]) {
            assert!((got - want).abs() < 1e-12, "{got} for {want}");
        }
        assert_eq!(quantiles(&[7.0]), [7.0; 5]);
        assert_eq!(super::median_abs(&[-4.0, 1.0, -2.0, 3.0]), 2.5);
        assert_eq!(super::median_abs(&[-5.0]), 5.0);
        let calendar = calendar(30);
        let frame = Frame {
            horizons: &[Horizon::Bars(1)],
            calendar: &calendar,
            ..UP
        };
        let events: Vec<Event> = (0..30).map(|i| event(i, i as f64)).collect();
        let Finding::Rate {
            mean,
            quantiles,
            median_abs,
            ..
        } = one(&events, &base(1, 2), &frame).finding
        else {
            panic!("over the floor")
        };
        assert_eq!((mean, quantiles[2], median_abs), (14.5, 14.5, 14.5));

        let mut want = [0; 10];
        want[0] = 2;
        want[4] = 1;
        want[9] = 2;
        assert_eq!(deciles(&[0, 1, 10, 20, 21], 22), want);

        assert_eq!(percentile(0.02, &[0.01, 0.02, 0.03, -0.01]), 0.75);
    }

    /// A lead names the hit, the benchmark and the span; a card's other lines
    /// are fixed, or read off its row and its inputs.
    #[test]
    fn a_cards_lead_and_lines_are_worded_off_its_row_and_inputs() {
        let calendar = calendar(400);
        let horizons = [Horizon::Bars(1)];
        let frame = Frame {
            benchmark: Some("SPY"),
            horizons: &horizons,
            calendar: &calendar,
            ..UP
        };
        let scored = one(&spaced(30, 10, 1), &base(1, 2), &frame);
        assert_eq!(
            scored.lead,
            "ahead of SPY 10 of 30 times; any day, 15 of 30"
        );
        let horizons = [Horizon::Bars(12)];
        let frame = Frame {
            hit: Hit::Down,
            bar: "hour",
            horizons: &horizons,
            calendar: &calendar,
            ..UP
        };
        let scored = one(&spaced(30, 10, 12), &base(1, 2), &frame);
        assert_eq!(scored.lead, "down 20 of 30 times; any 12 hours, 15 of 30");
        assert_eq!(
            hit_word(&Hit::Exceeds, Some("SPY")),
            "beyond the threshold relative to SPY"
        );
        assert_eq!(span(Horizon::Session, "day"), "session");

        assert!(FIXED.contains("not advice"));
        assert!(
            FIXED.contains("a live alert can fire inside a bar where this study counts nothing")
        );
        assert_eq!(costs(false), "Before costs.");
        assert!(costs(true).starts_with("The edge is also net of half the quoted spread"));
        assert!(SURVIVORSHIP.contains("delisted"));
        assert_eq!(LISTED, "Events chosen by your agent.");
        let net = Net {
            n: 5,
            wins: 3,
            points: Some(1.0),
            usd: None,
            ret: 0.004,
            spread: 0.0002,
        };
        assert_eq!(
            net_line("1 day", Side::Short, &net),
            "1 day: short, net of the spread quoted at entry: 3 of 5 periods ahead, +0.4% a period after 0.02% a round trip."
        );
        assert_eq!(not_point_in_time(&[]), None);
        assert_eq!(
            not_point_in_time(&["fundamentals rows from yahoo"]).as_deref(),
            Some("Not point-in-time: fundamentals rows from yahoo.")
        );
        assert_eq!(assumed(&[]), None);
        assert_eq!(
            assumed(&[
                Assumed {
                    param: "horizons".into(),
                    value: AssumedValue::Bars(vec![1, 5, 20])
                },
                Assumed {
                    param: "measure".into(),
                    value: AssumedValue::Word("forward".into())
                },
            ])
            .as_deref(),
            Some("Assumed: horizons [1,5,20], measure forward.")
        );
    }

    /// An event per move, 5 bars apart, costing `spread` points on a mid of 100.
    fn quoted(points: &[(f64, Option<f64>)]) -> Vec<Event> {
        (points.iter())
            .map(|&(points, spread)| Event {
                cost: spread.map(|points| QuotedSpread {
                    points: Some(points),
                    ret: points / 100.0,
                }),
                ..moves(&[points]).remove(0)
            })
            .enumerate()
            .map(|(i, e)| Event {
                at: (i * 5) as i64,
                ..e
            })
            .collect()
    }

    fn net(hit: Hit, benchmark: Option<&'static str>, events: &[Event]) -> Option<Net> {
        let calendar = calendar(40);
        let frame = Frame {
            hit,
            benchmark,
            calendar: &calendar,
            multiplier: Some(10.0),
            ..UP
        };
        one(events, &base(0, 1), &frame).edge.and_then(|e| e.net)
    }

    /// A period with an event no quote was read for has no cost: it is outside
    /// the net, and an edge of none but those has no net.
    #[test]
    fn a_net_edge_takes_each_quoted_periods_own_spread_off_its_move_its_way() {
        let calendar = calendar(40);
        let near = |got: f64, want: f64| (got - want).abs() < 1e-12;
        for (case, hit, multiplier, points, wins, net_wins, mean, usd, spread) in [
            // +3 at 1, -1 at 0.5, +2 at 2: net +2, -1.5, 0.
            (
                "long",
                Hit::Up,
                Some(10.0),
                &[(3.0, Some(1.0)), (-1.0, Some(0.5)), (2.0, Some(2.0))][..],
                2,
                1,
                0.5 / 3.0,
                Some(5.0 / 3.0),
                3.5 / 300.0,
            ),
            // +3 - 1 = +2, -1 - 1 = -2.
            (
                "short",
                Hit::Down,
                Some(10.0),
                &[(-3.0, Some(1.0)), (1.0, Some(1.0))][..],
                1,
                1,
                0.0,
                Some(0.0),
                0.01,
            ),
            (
                "a gross win its cost turns into a net loss",
                Hit::Up,
                None,
                &[(1.0, Some(2.0))][..],
                1,
                0,
                -1.0,
                None,
                0.02,
            ),
        ] {
            let frame = Frame {
                hit,
                calendar: &calendar,
                multiplier,
                ..UP
            };
            let edge = (one(&quoted(points), &base(0, 1), &frame).edge).expect("a side");
            let net = edge.net.expect("quoted");
            assert_eq!(
                (edge.wins, net.n, net.wins, net.points),
                (wins, points.len(), net_wins, Some(mean)),
                "{case}"
            );
            assert!(
                (net.usd.zip(usd)).map_or(net.usd == usd, |(got, want)| near(got, want)),
                "{case}: {:?}",
                net.usd
            );
            assert!(near(net.spread, spread), "{case}: {}", net.spread);
            // Each outcome's ret is 0, so the net return is the cost's way down.
            assert!(near(net.ret, -net.spread), "{case}: {}", net.ret);
        }

        let mut events = quoted(&[(3.0, Some(1.0)), (3.0, None), (3.0, Some(1.0))]);
        let net_of = |events: &[Event]| net(Hit::Up, None, events).expect("two quoted");
        assert_eq!(net_of(&events).n, 2);
        // Two events on one bar, one unquoted: that period has no cost.
        let both = Event {
            at: 0,
            ..events[0].clone()
        };
        events[1].at = 0;
        events.push(Event { cost: None, ..both });
        assert_eq!(net_of(&events).n, 1);
        assert_eq!(net(Hit::Up, None, &quoted(&[(3.0, None)])), None);
    }
}
