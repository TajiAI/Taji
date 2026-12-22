//! Pivot Points Standard: each period's levels from the immediately prior period's open, high, low and close, by type. Daily-based (the default) reads the prior period's daily bars when the kernel hands them ([`Stream::daily`]), else its regular-hours bars, and switches levels at the period's first regular-hours bar; off, it folds every chart bar of the period, extended hours included, and switches at the period's first bar. The first period serves as a prior only when whole: the origin bar at or before its first regular-hours bar on the period's first weekday, or, with daily bars, a daily period after the first one fed; the daily history before the chart serves the chart's first period from its first bar. A bar longer than a day can straddle a period's edge, so it is never folded: its levels are the daily bars' alone, NaN for a period shorter than it. Its drawings, per period a line per level from its first bar to the next period's, labelled at either end with its price at the symbol's tick, the newest `back` periods, then the next period's levels from the current period so far, into the future.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::Bars;
use crate::primitives::civil;
use crate::stream::{self, Bar, Stream, clone_fields};
use crate::ta::Session;

/// One day, in seconds.
const DAILY_PERIOD_SECS: i64 = 86_400;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Params {
    pub kind: String,
    pub anchor: String,
    pub back: u32,
    pub daily_based: bool,
    pub labels: bool,
    pub prices: bool,
    pub labels_at: String,
    pub width: u32,
    pub p_color: String,
    pub p: bool,
    pub s1_color: String,
    pub s1: bool,
    pub r1_color: String,
    pub r1: bool,
    pub s2_color: String,
    pub s2: bool,
    pub r2_color: String,
    pub r2: bool,
    pub s3_color: String,
    pub s3: bool,
    pub r3_color: String,
    pub r3: bool,
    pub s4_color: String,
    pub s4: bool,
    pub r4_color: String,
    pub r4: bool,
    pub s5_color: String,
    pub s5: bool,
    pub r5_color: String,
    pub r5: bool,
}

/// The level colour, every level's default.
pub const LEVEL_COLOR: &str = "#FB8C00";

impl Default for Params {
    fn default() -> Self {
        let c = || LEVEL_COLOR.to_string();
        Self {
            kind: "traditional".to_string(),
            anchor: "auto".to_string(),
            back: 15,
            daily_based: true,
            labels: true,
            prices: true,
            labels_at: "left".to_string(),
            width: 1,
            p_color: c(),
            p: true,
            s1_color: c(),
            s1: true,
            r1_color: c(),
            r1: true,
            s2_color: c(),
            s2: true,
            r2_color: c(),
            r2: true,
            s3_color: c(),
            s3: true,
            r3_color: c(),
            r3: true,
            s4_color: c(),
            s4: true,
            r4_color: c(),
            r4: true,
            s5_color: c(),
            s5: true,
            r5_color: c(),
            r5: true,
        }
    }
}

pub const OUTPUTS: &[&str] = &["p", "r1", "r2", "r3", "s1", "s2", "s3"];

/// The levels a period holds, in this order; `NaN` where its type has none.
const NAMES: [&str; 11] = [
    "P", "R1", "R2", "R3", "R4", "R5", "S1", "S2", "S3", "S4", "S5",
];

/// A label's bubble colour: none, its text alone.
const NO_BUBBLE: &str = "#00000000";

/// Each output's level.
const OUT: [usize; 7] = [0, 1, 2, 3, 6, 7, 8];

/// A period's open, high, low and close.
type Ohlc = [f64; 4];

fn merge(a: Option<Ohlc>, b: Ohlc) -> Ohlc {
    match a {
        None => b,
        Some([o, h, l, _]) => [o, h.max(b[1]), l.min(b[2]), b[3]],
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Type {
    Traditional,
    Fibonacci,
    Woodie,
    Classic,
    Dm,
    Camarilla,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Anchor {
    /// Daily on bars up to 15 minutes, weekly on longer intraday ones, monthly
    /// from a day.
    Auto,
    Daily,
    Weekly,
    Monthly,
    Quarterly,
    /// Periods of this many years from a year divisible by it.
    Years(i32),
}

impl Anchor {
    fn of(word: &str) -> Self {
        match word {
            "weekly" => Self::Weekly,
            "monthly" => Self::Monthly,
            "quarterly" => Self::Quarterly,
            "yearly" => Self::Years(1),
            "biyearly" => Self::Years(2),
            "triyearly" => Self::Years(3),
            "quinquennially" => Self::Years(5),
            "decennially" => Self::Years(10),
            "daily" => Self::Daily,
            _ => Self::Auto,
        }
    }

    fn resolved(self, span: i64) -> Self {
        match self {
            Self::Auto if span <= 900 => Self::Daily,
            Self::Auto if span < DAILY_PERIOD_SECS => Self::Weekly,
            Self::Auto => Self::Monthly,
            a => a,
        }
    }

    /// The period's id for a session date, `None` where it does not resolve.
    fn key(self, date: f64) -> Option<f64> {
        match self {
            Self::Auto | Self::Daily => date.is_finite().then_some(date),
            Self::Weekly => civil::week_anchor(date),
            Self::Monthly => civil::month_anchor(date),
            Self::Quarterly => {
                let (y, m, _) = civil::ymd(date)?;
                Some(civil::ymd_to_yyyymmdd(y, (m - 1) / 3 * 3 + 1, 1))
            }
            Self::Years(n) => {
                let (y, _, _) = civil::ymd(date)?;
                Some(civil::ymd_to_yyyymmdd(y - y.rem_euclid(n), 1, 1))
            }
        }
    }
}

/// What the drawings take from the params: none of it computes a level.
#[derive(Debug)]
struct Look {
    back: usize,
    labels: bool,
    prices: bool,
    right: bool,
    width: u32,
    colors: [String; 11],
    shown: [bool; 11],
}

/// The daily bars fed so far that fall in one period.
#[derive(Clone, Copy, Debug)]
struct Fed {
    key: f64,
    ohlc: Ohlc,
    /// The newest one's date.
    through: f64,
    /// Every daily bar of the period was fed: not the first period fed (a
    /// daily one always), or its first bar on the period's first weekday.
    whole: bool,
}

/// A drawn period: its first bar's time and its levels once known.
#[derive(Clone, Copy, Debug)]
struct Set {
    start: i64,
    levels: Option<[f64; 11]>,
}

#[derive(Debug)]
pub struct State {
    kind: Type,
    anchor: Anchor,
    daily_based: bool,
    look: Arc<Look>,
    session: Session,
    /// The current session belongs to the current period: a session whose
    /// anchor does not resolve belongs to none and ends the period.
    in_period: bool,
    key: f64,
    periods: usize,
    /// The current period's folded bars are whole: every phase finite, none
    /// longer than a day, and the first period's origin at or before its first
    /// regular-hours bar.
    clean: bool,
    /// The current period's bars folded so far: regular-hours ones when
    /// daily-based, else all.
    acc: Option<Ohlc>,
    /// The current session's, as `acc`.
    today: Option<Ohlc>,
    /// The daily bars handed for the coming `next`.
    handed: Vec<[f64; 7]>,
    /// The newest daily bar folded's date; `-inf` before the first.
    fed_date: f64,
    fed: Option<Fed>,
    /// The period fed before `fed`'s.
    fed_before: Option<Fed>,
    /// The last bar's session date.
    date: f64,
    levels: Option<[f64; 11]>,
    /// The current period's prior, applied at its first bar it switches on.
    pending: Option<Option<Ohlc>>,
    sets: Vec<Set>,
    /// Each closed set's lines and labels as JSON list bodies, `sets` but the
    /// last: formatted once at its close, not per tick (`Arc`: a restore copies
    /// pointers).
    past: Vec<Arc<[String; 2]>>,
    /// Bars of the current period and of the one before it.
    count: usize,
    last_count: usize,
    /// The last two bars' times, `i64::MIN` before them.
    times: [i64; 2],
    /// The symbol's tick, a label price's rounding; NaN unknown.
    tick: f64,
}

clone_fields!(State {
    kind,
    anchor,
    daily_based,
    look,
    session,
    in_period,
    key,
    periods,
    clean,
    acc,
    today,
    handed,
    fed_date,
    fed,
    fed_before,
    date,
    levels,
    pending,
    sets,
    past,
    count,
    last_count,
    times,
    tick
});

impl Stream for State {
    type Params = Params;
    const OUTPUTS: &'static [&'static str] = OUTPUTS;

    fn new(p: &Params) -> Self {
        let kind = match p.kind.as_str() {
            "fibonacci" => Type::Fibonacci,
            "woodie" => Type::Woodie,
            "classic" => Type::Classic,
            "dm" => Type::Dm,
            "camarilla" => Type::Camarilla,
            _ => Type::Traditional,
        };
        let colors = [
            &p.p_color,
            &p.r1_color,
            &p.r2_color,
            &p.r3_color,
            &p.r4_color,
            &p.r5_color,
            &p.s1_color,
            &p.s2_color,
            &p.s3_color,
            &p.s4_color,
            &p.s5_color,
        ]
        .map(|c| c.to_lowercase());
        let shown = [
            p.p, p.r1, p.r2, p.r3, p.r4, p.r5, p.s1, p.s2, p.s3, p.s4, p.s5,
        ];
        Self {
            kind,
            anchor: Anchor::of(&p.anchor),
            daily_based: p.daily_based,
            look: Arc::new(Look {
                back: p.back.max(1) as usize,
                labels: p.labels,
                prices: p.prices,
                right: p.labels_at == "right",
                width: p.width,
                colors,
                shown,
            }),
            session: Session::default(),
            in_period: false,
            key: f64::NAN,
            periods: 0,
            clean: true,
            acc: None,
            today: None,
            handed: Vec::new(),
            fed_date: f64::NEG_INFINITY,
            fed: None,
            fed_before: None,
            date: f64::NAN,
            levels: None,
            pending: None,
            sets: Vec::new(),
            past: Vec::new(),
            count: 0,
            last_count: 0,
            times: [i64::MIN; 2],
            tick: f64::NAN,
        }
    }

    fn tick(&mut self, mintick: f64) {
        self.tick = mintick;
    }

    fn daily(&mut self, rows: &[f64]) {
        self.handed.extend(rows.as_chunks::<7>().0);
    }

    fn next(&mut self, bar: &Bar, _src: f64, out: &mut [f64]) {
        out.fill(f64::NAN);
        self.anchor = self.anchor.resolved(bar.span);
        self.times = [self.times[1], bar.time];
        for i in 0..self.handed.len() {
            let row = self.handed[i];
            self.fold_daily(&row);
        }
        self.handed.clear();
        let Some(opens) = self.session.next(bar.date, bar.phase) else {
            return;
        };
        if opens {
            self.today = None;
            match self.anchor.key(bar.date) {
                None => self.in_period = false,
                Some(key) if self.in_period && key == self.key => {}
                Some(key) => self.open(key, bar),
            }
        }
        self.date = bar.date;
        if !self.in_period {
            return;
        }
        self.count += 1;
        self.clean &= bar.phase.is_finite() && bar.span <= DAILY_PERIOD_SECS;
        if !self.daily_based || bar.phase == 1.0 {
            if let Some(prior) = self.pending.take() {
                let levels = prior.map(|p| levels_for(self.kind, p, bar.open));
                self.levels = levels;
                if let Some(set) = self.sets.last_mut() {
                    set.levels = levels;
                }
            }
            let b = [bar.open, bar.high, bar.low, bar.close];
            self.acc = Some(merge(self.acc, b));
            self.today = Some(merge(self.today, b));
        }
        if let Some(levels) = self.levels {
            for (o, &i) in out.iter_mut().zip(&OUT) {
                *o = levels[i];
            }
        }
    }

    fn drawings(&self) -> Option<String> {
        let last = self.times[1];
        if self.sets.is_empty() || last == i64::MIN {
            return None;
        }
        let spacing = if self.times[0] == i64::MIN {
            0
        } else {
            last - self.times[0]
        };
        let ahead = |off: usize| X::Ahead(last + off as i64 * spacing, off);
        // The current period's lines end where the next period's begin.
        let end = self.last_count.saturating_sub(self.count) + 1;
        let (mut lines, mut labels) = (Vec::new(), Vec::new());
        if let Some(levels) = self
            .sets
            .last()
            .and_then(|set| set.levels.map(|l| (set.start, l)))
        {
            self.draw(
                &mut lines,
                &mut labels,
                &levels.1,
                X::At(levels.0),
                ahead(end),
            );
        }
        // Developing levels are no Woodie's: its P reads the next period's open.
        if self.kind != Type::Woodie
            && self.last_count > 0
            && let Some(p) = self.developing()
        {
            let levels = levels_for(self.kind, p, f64::NAN);
            self.draw(
                &mut lines,
                &mut labels,
                &levels,
                ahead(end),
                ahead(end + self.last_count),
            );
        }
        let (lines, labels) = (lines.join(","), labels.join(","));
        let body = |k: usize, now: &str| {
            let parts: Vec<&str> = self
                .past
                .iter()
                .map(|p| p[k].as_str())
                .chain([now])
                .filter(|p| !p.is_empty())
                .collect();
            parts.join(",")
        };
        Some(format!(
            r#"{{"lines":[{}],"labels":[{}],"boxes":[],"polylines":[],"tables":[],"last":{last}}}"#,
            body(0, &lines),
            body(1, &labels)
        ))
    }
}

/// A drawing's x: a bar's time, or a time past the last bar and its bars off.
#[derive(Clone, Copy)]
enum X {
    At(i64),
    Ahead(i64, usize),
}

impl X {
    fn time(self) -> i64 {
        match self {
            Self::At(t) | Self::Ahead(t, _) => t,
        }
    }

    fn off(self) -> Option<usize> {
        match self {
            Self::At(_) => None,
            Self::Ahead(_, off) => Some(off),
        }
    }
}

/// `str.tostring(y, format.mintick)`, as the labels print
/// a level: rounded to the tick, at its decimals; 2 decimals with no tick.
fn mintick(y: f64, tick: f64) -> String {
    if !(tick.is_finite() && tick > 0.0) {
        return format!("{y:.2}");
    }
    let decimals = tick.to_string().split_once('.').map_or(0, |(_, d)| d.len());
    format!("{:.decimals$}", (y / tick).round() * tick)
}

fn num(x: f64) -> String {
    serde_json::to_string(&x).expect("a finite number")
}

impl State {
    /// A daily bar `[time, open, high, low, close, volume, date]`, once.
    fn fold_daily(&mut self, row: &[f64; 7]) {
        let date = row[6];
        let b = [row[1], row[2], row[3], row[4]];
        if date <= self.fed_date || b.iter().any(|x| !x.is_finite()) {
            return;
        }
        let Some(key) = self.anchor.key(date) else {
            return;
        };
        self.fed = Some(match self.fed {
            Some(f) if f.key == key => Fed {
                ohlc: merge(Some(f.ohlc), b),
                through: date,
                ..f
            },
            before => {
                if before.is_some() {
                    self.fed_before = before;
                }
                Fed {
                    key,
                    ohlc: b,
                    through: date,
                    whole: self.fed_date.is_finite()
                        || self.anchor == Anchor::Daily
                        || civil::first_weekday(key)
                            .zip(civil::days(date))
                            .is_some_and(|(first, day)| day <= first),
                }
            }
        });
        self.fed_date = date;
    }

    /// The daily bars of the period `key`, whole: the newest fed, or the one
    /// before, as a bar of a day or longer is handed its own days too.
    fn fed_in(&self, key: f64) -> Option<Fed> {
        [self.fed, self.fed_before]
            .into_iter()
            .flatten()
            .find(|f| self.daily_based && f.whole && f.key == key)
    }

    /// The period starting `key` opens on `bar`: its prior is the period
    /// just ended, the daily bars' when daily-based and they are whole
    /// through its last session, else its folded bars when clean. The first
    /// reads the daily bars before it: opening inside the period, its levels
    /// stand from the first bar (they switched before the chart); before
    /// its switch, the period before's levels stand.
    fn open(&mut self, key: f64, bar: &Bar) {
        let fed = self.fed.filter(|f| self.daily_based && f.whole);
        let before = self.fed_before.filter(|f| self.daily_based && f.whole);
        let mut standing = None;
        let prior = if self.periods == 0 {
            match fed {
                Some(f) if f.key < key => {
                    standing = before
                        .filter(|b| b.key < f.key)
                        .map(|b| levels_for(self.kind, b.ohlc, f.ohlc[0]));
                    Some(f.ohlc)
                }
                Some(f) if f.key == key => {
                    standing = before
                        .filter(|b| b.key < key)
                        .map(|b| levels_for(self.kind, b.ohlc, f.ohlc[0]));
                    None
                }
                _ => None,
            }
        } else {
            self.fed_in(self.key)
                .filter(|f| f.through >= self.date)
                .map(|f| f.ohlc)
                .or(if self.clean { self.acc } else { None })
        };
        let switched = self.periods == 0 && fed.is_some_and(|f| f.key == key);
        self.pending = (!switched).then_some(prior);
        if self.periods == 0 {
            self.levels = standing;
        }
        self.clean = self.periods > 0 || whole(key, bar, self.daily_based);
        (self.key, self.in_period, self.acc) = (key, true, None);
        self.periods += 1;
        (self.last_count, self.count) = (self.count, 0);
        if let Some(set) = self.sets.last() {
            let (mut lines, mut labels) = (Vec::new(), Vec::new());
            if let Some(levels) = set.levels {
                self.draw(
                    &mut lines,
                    &mut labels,
                    &levels,
                    X::At(set.start),
                    X::At(bar.time),
                );
            }
            self.past
                .push(Arc::new([lines.join(","), labels.join(",")]));
        }
        self.sets.push(Set {
            start: bar.time,
            levels: if switched { standing } else { None },
        });
        if self.sets.len() > self.look.back {
            self.sets.remove(0);
            self.past.remove(0);
        }
    }

    /// The current period so far, the next period's prior: daily-based, its
    /// daily bars and today's regular-hours bars after them.
    fn developing(&self) -> Option<Ohlc> {
        let acc = if self.clean { self.acc } else { None };
        if !self.daily_based || !self.fed_date.is_finite() {
            return acc;
        }
        match self.fed_in(self.key) {
            Some(f) if f.through >= self.date => Some(f.ohlc),
            Some(f) => Some(self.today.map_or(f.ohlc, |t| merge(Some(f.ohlc), t))),
            None => acc,
        }
    }

    /// A line per shown level from `from` to `to`, each labelled at `from`
    /// (left) or `to` (right).
    fn draw(
        &self,
        lines: &mut Vec<String>,
        labels: &mut Vec<String>,
        levels: &[f64; 11],
        from: X,
        to: X,
    ) {
        let look = &self.look;
        let off = |keys: &[(&str, X)]| {
            let offs: Vec<String> = keys
                .iter()
                .filter_map(|(k, x)| x.off().map(|n| format!(r#""{k}":{n}"#)))
                .collect();
            if offs.is_empty() {
                String::new()
            } else {
                format!(r#","off":{{{}}}"#, offs.join(","))
            }
        };
        for (i, &y) in levels.iter().enumerate() {
            if !y.is_finite() || !look.shown[i] {
                continue;
            }
            let color = &look.colors[i];
            lines.push(format!(
                r#"{{"x1":{},"y1":{y},"x2":{},"y2":{y},"color":"{color}","width":{},"style":"solid","extend":"none"{}}}"#,
                from.time(),
                to.time(),
                look.width,
                off(&[("x1", from), ("x2", to)]),
                y = num(y),
            ));
            let text = match (look.labels, look.prices) {
                (false, false) => continue,
                (true, false) => NAMES[i].to_string(),
                (false, true) => mintick(y, self.tick),
                (true, true) => format!("{} ({})", NAMES[i], mintick(y, self.tick)),
            };
            // Left: the text before the period's first bar; right: after its end.
            let (x, style) = if look.right {
                (to, "label_left")
            } else {
                (from, "label_right")
            };
            labels.push(format!(
                r#"{{"x":{},"y":{},"text":"{text}","yloc":"price","color":"{NO_BUBBLE}","style":"{style}","textcolor":"{color}","size":"normal","textalign":"center","tooltip":null{}}}"#,
                x.time(),
                num(y),
                off(&[("x", x)]),
            ));
        }
    }
}

#[must_use]
pub fn compute(bars: &Bars, src: &[f64], p: &Params) -> Vec<Vec<f64>> {
    stream::run::<State>(bars, src, p)
}

/// The origin `bar` is at or before the first bar its period starting `key`
/// folds: on the period's first weekday, not after its regular open, and,
/// folding extended hours too, its first regular-hours bar (no premarket bar
/// proves the premarket's start).
fn whole(key: f64, bar: &Bar, daily_based: bool) -> bool {
    civil::first_weekday(key)
        .zip(civil::days(bar.date))
        .is_some_and(|(first, day)| day <= first)
        && bar.time as f64 <= bar.regular_open
        && (daily_based || bar.phase == 1.0)
}

/// The levels, in [`NAMES`] order, from a prior period's OHLC; Woodie's P
/// reads the current period's `open`. A type's levels past those it lists are `NaN`.
fn levels_for(kind: Type, [o, h, l, c]: Ohlc, open: f64) -> [f64; 11] {
    let na = f64::NAN;
    let range = h - l;
    let p = (h + l + c) / 3.0;
    match kind {
        Type::Traditional => [
            p,
            2.0 * p - l,
            p + range,
            h + 2.0 * (p - l),
            p * 3.0 + (h - 3.0 * l),
            p * 4.0 + (h - 4.0 * l),
            2.0 * p - h,
            p - range,
            l - 2.0 * (h - p),
            p * 3.0 - (3.0 * h - l),
            p * 4.0 - (4.0 * h - l),
        ],
        Type::Fibonacci => [
            p,
            p + 0.382 * range,
            p + 0.618 * range,
            p + range,
            na,
            na,
            p - 0.382 * range,
            p - 0.618 * range,
            p - range,
            na,
            na,
        ],
        Type::Woodie => {
            let p = (h + l + 2.0 * open) / 4.0;
            let (r3, s3) = (h + 2.0 * (p - l), l - 2.0 * (h - p));
            [
                p,
                2.0 * p - l,
                p + range,
                r3,
                r3 + range,
                na,
                2.0 * p - h,
                p - range,
                s3,
                s3 - range,
                na,
            ]
        }
        Type::Classic => [
            p,
            2.0 * p - l,
            p + range,
            p + 2.0 * range,
            p + 3.0 * range,
            na,
            2.0 * p - h,
            p - range,
            p - 2.0 * range,
            p - 3.0 * range,
            na,
        ],
        Type::Dm => {
            let x = if o == c {
                h + l + 2.0 * c
            } else if c > o {
                2.0 * h + l + c
            } else {
                2.0 * l + h + c
            };
            [
                x / 4.0,
                x / 2.0 - l,
                na,
                na,
                na,
                na,
                x / 2.0 - h,
                na,
                na,
                na,
                na,
            ]
        }
        Type::Camarilla => {
            let r5 = h / l * c;
            let k = 1.1 * range;
            [
                p,
                c + k / 12.0,
                c + k / 6.0,
                c + k / 4.0,
                c + k / 2.0,
                r5,
                c - k / 12.0,
                c - k / 6.0,
                c - k / 4.0,
                c - k / 2.0,
                c - (r5 - c),
            ]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 30m bars of `days` (`yyyymmdd`), each day a premarket bar, two
    /// regular-hours bars from the 14:30 UTC open and a postmarket bar; day
    /// `k`'s regular-hours high, low and close are `20 + k`, `10 + k`, `15 + k`,
    /// its extended bars far outside them.
    fn eth(days: &[f64]) -> Vec<Bar> {
        let mut out = Vec::new();
        for (k, &date) in days.iter().enumerate() {
            let open = civil::days(date).unwrap() * 86_400 + 52_200;
            let k = k as f64;
            let bar = |at: i64, phase, high, low, close| Bar {
                time: open + at,
                open: close,
                high,
                low,
                close,
                span: 1_800,
                date,
                phase,
                regular_open: open as f64,
                ..Bar::default()
            };
            out.extend([
                bar(-5_400, 0.0, 99.0, 1.0, 50.0),
                bar(0, 1.0, 20.0 + k, 12.0 + k, 13.0 + k),
                bar(1_800, 1.0, 18.0 + k, 10.0 + k, 15.0 + k),
                bar(21_600, 2.0, 99.0, 1.0, 50.0),
            ]);
        }
        out
    }

    fn state(params: serde_json::Value) -> State {
        State::new(&serde_json::from_value(params).unwrap())
    }

    /// `p` per bar, bar `i` handed the daily rows `daily[i]` when it has any.
    fn run(s: &mut State, bars: &[Bar], daily: &[Vec<[f64; 7]>]) -> Vec<f64> {
        let mut out = [0.0; 7];
        bars.iter()
            .enumerate()
            .map(|(i, b)| {
                if let Some(rows) = daily.get(i).filter(|r| !r.is_empty()) {
                    s.daily(rows.as_flattened());
                }
                s.next(b, b.close, &mut out);
                out[0]
            })
            .collect()
    }

    fn pivots(anchor: &str, bars: &[Bar]) -> Vec<f64> {
        run(&mut state(serde_json::json!({"anchor": anchor})), bars, &[])
    }

    fn pivot([h, l, c]: [f64; 3]) -> f64 {
        levels_for(Type::Traditional, [0.0, h, l, c], 0.0)[0]
    }

    /// Day `k`'s pivot.
    fn p(k: f64) -> f64 {
        pivot([20.0 + k, 10.0 + k, 15.0 + k])
    }

    fn same(got: &[f64], want: &[f64]) -> bool {
        got.len() == want.len()
            && got
                .iter()
                .zip(want)
                .all(|(g, w)| g.to_bits() == w.to_bits() || (g.is_nan() && w.is_nan()))
    }

    const NA: f64 = f64::NAN;

    /// Daily-based levels switch at the daily bar's open: a
    /// period's premarket keeps the previous period's levels.
    #[test]
    fn a_periods_levels_switch_at_its_first_regular_hours_bar() {
        let days = [20_240_122.0, 20_240_123.0, 20_240_124.0, 20_240_125.0];
        let got = pivots("daily", &eth(&days));
        assert!(
            same(&got[12..], &[p(1.0), p(2.0), p(2.0), p(2.0)]),
            "{got:?}"
        );
        // Monday's premarket keeps the prior week's levels.
        let days = [20_240_122.0, 20_240_129.0, 20_240_205.0, 20_240_212.0];
        let got = pivots("weekly", &eth(&days));
        assert!(
            same(&got[12..], &[p(1.0), p(2.0), p(2.0), p(2.0)]),
            "{got:?}"
        );
    }

    /// The first period serves as a prior when the origin bar is at or before
    /// its first regular-hours bar, its regular HLC whole.
    #[test]
    fn a_whole_first_period_serves_as_the_prior() {
        let days = [20_240_122.0, 20_240_123.0];
        let all = eth(&days);
        let rth: Vec<Bar> = all.iter().copied().filter(|b| b.phase == 1.0).collect();
        let next = [p(0.0), p(0.0)];
        // From the premarket, from the regular open, and from the open's next bar.
        assert!(same(&pivots("daily", &all)[5..7], &next));
        assert!(same(&pivots("daily", &rth)[2..], &next));
        assert!(same(&pivots("daily", &rth[1..])[1..], &[NA, NA]));
        // A week from its Tuesday is not whole.
        let days = [20_240_123.0, 20_240_129.0];
        assert!(same(&pivots("weekly", &eth(&days))[5..7], &[NA, NA]));
        let days = [20_240_122.0, 20_240_129.0];
        assert!(same(&pivots("weekly", &eth(&days))[5..7], &next));
    }

    /// Daily-based off folds every bar of the period, extended hours
    /// included, and switches at the period's first bar; a first period from
    /// the premarket is not whole.
    #[test]
    fn daily_based_off_folds_every_bar_and_switches_at_the_first() {
        let days = [20_240_122.0, 20_240_123.0, 20_240_124.0];
        let mut s = state(serde_json::json!({"anchor": "daily", "daily_based": false}));
        let got = run(&mut s, &eth(&days), &[]);
        assert!(same(&got[4..8], &[NA; 4]), "{got:?}");
        assert!(same(&got[8..], &[pivot([99.0, 1.0, 50.0]); 4]), "{got:?}");
    }

    /// Fed daily bars are the prior, not the folded regular-hours bars, and
    /// the first period serves from the daily bar before it.
    #[test]
    fn fed_daily_bars_are_the_prior_and_serve_the_first_period() {
        let bars = eth(&[20_240_122.0, 20_240_123.0]);
        let row = |date: f64, h: f64, l: f64, c: f64| vec![[0.0, c, h, l, c, 0.0, date]];
        // Friday's daily bar before the chart, then Monday's, closed by Tuesday's premarket.
        let mut daily = vec![row(20_240_119.0, 30.0, 6.0, 9.0)];
        daily.resize(4, Vec::new());
        daily.push(row(20_240_122.0, 21.0, 9.0, 16.0));
        let mut s = state(serde_json::json!({"anchor": "daily"}));
        let got = run(&mut s, &bars, &daily);
        let friday = pivot([30.0, 6.0, 9.0]);
        assert!(same(&got[..4], &[NA, friday, friday, friday]), "{got:?}");
        assert!(same(&got[5..], &[pivot([21.0, 9.0, 16.0]); 3]), "{got:?}");
    }

    /// A week opening on a Monday holiday: the chart from its Tuesday, the
    /// daily bars from the Friday before, so the week is whole and serves.
    #[test]
    fn a_week_opening_on_a_holiday_serves_the_next() {
        // 2024-01-15 was Martin Luther King Jr. Day.
        let bars = eth(&[20_240_116.0, 20_240_117.0, 20_240_122.0]);
        let row = |date: f64, k: f64| vec![daily_row(date, 20.0 + k, 10.0 + k, 15.0 + k)];
        let mut daily = vec![row(20_240_112.0, 9.0)];
        daily.resize(4, Vec::new());
        daily.push(row(20_240_116.0, 0.0));
        daily.resize(8, Vec::new());
        daily.push(row(20_240_117.0, 1.0));
        let mut s = state(serde_json::json!({"anchor": "weekly"}));
        let got = run(&mut s, &bars, &daily);
        assert!(same(&got[9..], &[pivot([21.0, 10.0, 16.0]); 3]), "{got:?}");
        // Without the daily bars the first-weekday rule cannot see the holiday.
        assert!(same(&pivots("weekly", &bars)[9..], &[NA; 3]));
    }

    /// A daily bar `[time, open, high, low, close, volume, date]`, opening at its close.
    fn daily_row(date: f64, h: f64, l: f64, c: f64) -> [f64; 7] {
        [0.0, c, h, l, c, 0.0, date]
    }

    /// The daily bars before the chart, handed with its first bar: a week
    /// the chart opens inside serves the week before's levels from its first
    /// bar, and a chart opening on a period's premarket shows the period
    /// before's levels until its regular open, as the
    /// daily history reads.
    #[test]
    fn the_daily_history_serves_the_first_period_from_the_first_bar() {
        // Weekly from Tuesday 2024-01-23; Monday the 15th was a holiday.
        let history: Vec<[f64; 7]> = [
            (20_240_108.0, 30.0, 6.0, 9.0),
            (20_240_112.0, 31.0, 7.0, 8.0),
            (20_240_116.0, 25.0, 12.0, 14.0),
            (20_240_119.0, 26.0, 11.0, 13.0),
            (20_240_122.0, 99.0, 1.0, 50.0),
        ]
        .map(|(date, h, l, c)| daily_row(date, h, l, c))
        .to_vec();
        let bars = eth(&[20_240_123.0]);
        let mut s = state(serde_json::json!({"anchor": "weekly"}));
        let got = run(&mut s, &bars, std::slice::from_ref(&history));
        assert!(same(&got, &[pivot([26.0, 11.0, 13.0]); 4]), "{got:?}");
        // Daily from Tuesday's premarket: Monday's levels, from Friday, until the open.
        let mut s = state(serde_json::json!({"anchor": "daily"}));
        let got = run(&mut s, &bars, &[history]);
        let (friday, monday) = (pivot([26.0, 11.0, 13.0]), pivot([99.0, 1.0, 50.0]));
        assert!(same(&got, &[friday, monday, monday, monday]), "{got:?}");
    }

    /// Two daily bars handed with one chart bar (a hole in the chart) both fold.
    #[test]
    fn daily_bars_handed_together_all_fold() {
        let bars = eth(&[20_240_122.0, 20_240_125.0, 20_240_129.0]);
        let mut daily = vec![vec![daily_row(20_240_119.0, 20.0, 10.0, 15.0)]];
        daily.resize(4, Vec::new());
        daily.push(vec![daily_row(20_240_122.0, 20.0, 10.0, 15.0)]);
        daily.push(vec![
            daily_row(20_240_123.0, 90.0, 10.0, 15.0),
            daily_row(20_240_124.0, 20.0, 10.0, 15.0),
        ]);
        daily.resize(8, Vec::new());
        daily.push(vec![daily_row(20_240_125.0, 20.0, 10.0, 16.0)]);
        let mut s = state(serde_json::json!({"anchor": "weekly"}));
        let got = run(&mut s, &bars, &daily);
        assert!(same(&got[9..], &[pivot([90.0, 10.0, 16.0]); 3]), "{got:?}");
    }

    /// Weekday daily bars of 2024's `months`, each its own prices.
    fn weekdays(months: std::ops::RangeInclusive<u32>) -> Vec<[f64; 7]> {
        months
            .flat_map(|m| (1..=31).map(move |d| f64::from(20_240_000 + m * 100 + d)))
            .filter(|&date| civil::weekday(date).is_some_and(|w| w < 5))
            .map(|date| {
                let k = (date * 37.0) % 101.0;
                daily_row(date, 300.0 + k, 100.0 - k, 200.0 + k)
            })
            .collect()
    }

    /// The period a date falls in.
    type Key = fn(f64) -> Option<f64>;

    /// `rows` as bars `span` seconds long, one per `key` and dated by it, and
    /// the daily bars each closes, as the kernel hands them.
    fn coarse(rows: &[[f64; 7]], span: i64, key: Key) -> (Vec<Bar>, Vec<Vec<[f64; 7]>>) {
        rows.chunk_by(|a, b| key(a[6]) == key(b[6]))
            .map(|rows| {
                let date = key(rows[0][6]).unwrap();
                let [open, high, low, close] = ohlc(rows).unwrap();
                let bar = Bar {
                    time: civil::days(date).unwrap() * 86_400,
                    open,
                    high,
                    low,
                    close,
                    span,
                    date,
                    phase: 1.0,
                    regular_open: NA,
                    ..Bar::default()
                };
                (bar, rows.to_vec())
            })
            .unzip()
    }

    fn ohlc<'a>(rows: impl IntoIterator<Item = &'a [f64; 7]>) -> Option<Ohlc> {
        rows.into_iter()
            .fold(None, |a, r| Some(merge(a, [r[1], r[2], r[3], r[4]])))
    }

    const COARSE: [(&str, i64, Key); 3] = [
        ("D", 86_400, Some),
        ("W", 604_800, civil::week_anchor),
        ("M", 2_592_000, civil::month_anchor),
    ];

    /// On bars of a day and longer `auto` is monthly, each month's levels the
    /// calendar month's before off the daily bars, though a week straddles the
    /// two: on a closed bar and on one still forming, and from the first bar
    /// where the daily history starts before the chart.
    #[test]
    fn auto_is_monthly_on_daily_and_longer_bars() {
        let rows = weekdays(1..=5);
        // The pivot of the month before `date`'s, NaN where no bar is in it.
        let before = |date: f64| {
            let month = (date / 100.0).floor() - 1.0;
            let ohlc = ohlc(rows.iter().filter(|r| (r[6] / 100.0).floor() == month));
            ohlc.map_or(NA, |[_, h, l, c]| pivot([h, l, c]))
        };
        let auto = || state(serde_json::json!({}));
        for (tf, span, key) in COARSE {
            let (bars, mut daily) = coarse(&rows, span, key);
            let want: Vec<f64> = bars.iter().map(|b| before(b.date)).collect();
            let got = run(&mut auto(), &bars, &daily);
            assert!(same(&got, &want), "{tf}: {got:?}");
            assert!(got.last().unwrap().is_finite(), "{tf}");

            let may = bars.iter().position(|b| b.date >= 20_240_501.0).unwrap();
            let mut forming = daily[..=may].to_vec();
            forming[may].clear();
            let got = run(&mut auto(), &bars[..=may], &forming);
            assert!(same(&got, &want[..=may]), "{tf}: {got:?}");

            let march = bars.iter().position(|b| b.date >= 20_240_301.0).unwrap();
            let history = daily.drain(..=march).flatten().collect();
            daily.insert(0, history);
            let got = run(&mut auto(), &bars[march..], &daily);
            assert!(same(&got, &want[march..]), "{tf}: {got:?}");
        }
    }

    /// With no daily bars a daily chart folds its own, exact by month. A
    /// longer bar can straddle a period's edge, so none is folded; and a
    /// period shorter than the bar has no prior: both draw nothing.
    #[test]
    fn a_longer_bar_is_never_folded_into_a_period() {
        let rows = weekdays(1..=4);
        for (tf, span, key) in COARSE {
            let (bars, daily) = coarse(&rows, span, key);
            let got = pivots("monthly", &bars);
            let april = bars.iter().position(|b| b.date >= 20_240_401.0).unwrap();
            assert!(
                got[april..].iter().all(|p| p.is_nan() == (tf != "D")),
                "{tf}"
            );
            for (anchor, shortest) in [("daily", 86_400), ("weekly", 604_800)] {
                let mut s = state(serde_json::json!({ "anchor": anchor }));
                let last = *run(&mut s, &bars, &daily).last().unwrap();
                assert_eq!(last.is_nan(), span > shortest, "{tf} {anchor}");
            }
        }
    }

    /// The levels from 2026-10-23's daily bar; the types' formulas.
    #[test]
    fn traditional_levels_are_exact_to_the_cent() {
        let got = levels_for(Type::Traditional, [0.0, 763.47, 758.68, 759.97], 0.0);
        let want = [
            760.71, 762.73, 765.50, 767.52, 769.55, 771.58, 757.94, 755.92, 753.15, 750.39, 747.63,
        ];
        for (g, w) in got.iter().zip(want) {
            assert!((g - w).abs() < 0.005, "{got:?}");
        }
        let camarilla = levels_for(Type::Camarilla, [0.0, 110.0, 100.0, 105.0], 0.0);
        assert_eq!(camarilla[5], 110.0 / 100.0 * 105.0);
        assert_eq!(camarilla[10], 105.0 - (camarilla[5] - 105.0));
        let dm = levels_for(Type::Dm, [100.0, 110.0, 95.0, 105.0], 0.0);
        assert_eq!(dm[..2], [(220.0 + 95.0 + 105.0) / 4.0, 210.0 - 95.0]);
        assert!(dm[2].is_nan());
    }

    /// The drawings: per period a line and a label per level, the current
    /// period's to the next period's first bar past the last bar, then the
    /// next period's from the current period so far.
    #[test]
    fn the_drawings_label_each_level_and_reach_the_next_period() {
        let bars = eth(&[20_240_122.0, 20_240_123.0, 20_240_124.0]);
        let mut s = state(serde_json::json!({"anchor": "daily", "back": 1}));
        run(&mut s, &bars, &[]);
        let d: serde_json::Value = serde_json::from_str(&s.drawings().unwrap()).unwrap();
        assert_eq!(d["last"], bars[11].time);
        let (lines, labels) = (
            d["lines"].as_array().unwrap(),
            d["labels"].as_array().unwrap(),
        );
        // The current period's eleven traditional levels, then the next's.
        assert_eq!((lines.len(), labels.len()), (22, 22));
        assert_eq!(lines[0]["x1"], bars[8].time);
        assert_eq!(lines[0]["off"], serde_json::json!({"x2": 1}));
        assert_eq!(lines[11]["off"], serde_json::json!({"x1": 1, "x2": 5}));
        assert_eq!(labels[0]["text"], format!("P ({:.2})", p(1.0)));
        assert_eq!(labels[0]["style"], "label_right");
        assert_eq!(labels[0]["color"], NO_BUBBLE);
        assert_eq!(labels[11]["text"], format!("P ({:.2})", p(2.0)));
        assert_eq!(labels[11]["textcolor"], "#fb8c00");
        // Prices print at the symbol's tick, rounded to it, as `format.mintick`.
        // Fibonacci's R1 here is 16 + 0.382 * 10.
        for (tick, want) in [
            (0.25, "R1 (19.75)"),
            (1.0, "R1 (20)"),
            (0.0001, "R1 (19.8200)"),
        ] {
            let mut s =
                state(serde_json::json!({"anchor": "daily", "back": 1, "kind": "fibonacci"}));
            s.tick(tick);
            run(&mut s, &bars, &[]);
            let d: serde_json::Value = serde_json::from_str(&s.drawings().unwrap()).unwrap();
            assert_eq!(d["labels"][1]["text"], want, "{tick}");
        }
        // With every period kept, the closed ones' cached records come first, each ending at the next's first bar.
        let mut s = state(serde_json::json!({"anchor": "daily"}));
        run(&mut s, &bars, &[]);
        let d: serde_json::Value = serde_json::from_str(&s.drawings().unwrap()).unwrap();
        let lines = d["lines"].as_array().unwrap();
        assert_eq!(lines.len(), 33);
        assert_eq!(
            (&lines[0]["x1"], &lines[0]["x2"]),
            (&bars[4].time.into(), &bars[8].time.into())
        );
        assert!(lines[0].get("off").is_none());
        assert_eq!(lines[11]["x1"], bars[8].time);
    }
}
