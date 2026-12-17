//! Heikin Ashi, Renko, Range, Line break, Kagi and Point & figure off time bars, exact in `Decimal`: one fold
//! for the window, the agent and every plugin. A row a forming bar touched is never served closed.

use std::collections::BTreeMap;

use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;
use taji_types::OHLCV;

/// The most rows a brick style builds (Point & figure counts figures): box 1 on 20k BTC 1m bars made 380k
/// Renko bricks and 1.17M range bars. Heikin Ashi is a row a bar, as uncapped as the bars.
pub const MAX_ROWS: u64 = 50_000;

/// The read words a style takes, `style` first.
pub const WORDS: [&str; 5] = ["style", "box", "reversal", "lines", "one_step_back"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChartType {
    Heikin,
    Renko(Decimal),
    Range(Decimal),
    /// The reversal amount.
    Kagi(Decimal),
    PointFigure {
        size: Decimal,
        reversal: u8,
        one_step_back: bool,
    },
    LineBreak(u8),
}

/// A style past [`MAX_ROWS`].
#[derive(Debug, PartialEq, Eq)]
pub struct TooMany;

impl TooMany {
    pub const REASON: &str = "box too small for this span: over 50000 rows";

    #[must_use]
    pub fn refusal() -> taji_brokerage::ReadError {
        taji_brokerage::ReadError::TooManyRows {
            reason: Self::REASON.into(),
        }
    }
}

impl ChartType {
    /// The style `field` words, `None` with no `style`; else the refusal naming the word.
    ///
    /// # Errors
    /// An unknown style, a word the style does not take, a missing or non-positive box, a bad count.
    pub fn of_words(field: impl Fn(&str) -> Option<String>) -> Result<Option<Self>, String> {
        let Some(style) = field("style") else {
            return match WORDS[1..].iter().find(|word| field(word).is_some()) {
                Some(word) => Err(format!("{word}: a word of style")),
                None => Ok(None),
            };
        };
        let takes: &[&str] = match style.as_str() {
            "heikin" => &[],
            "renko" | "range" | "kagi" => &["box"],
            "point_figure" => &["box", "reversal", "one_step_back"],
            "line_break" => &["lines"],
            _ => {
                return Err(format!(
                    "style {style}: one of heikin renko range line_break kagi point_figure"
                ));
            }
        };
        if let Some(word) = WORDS[1..]
            .iter()
            .find(|word| !takes.contains(word) && field(word).is_some())
        {
            return Err(format!("{word}: style {style} does not take it"));
        }
        let size = || match field("box") {
            None => Err(format!("box: style {style} needs one")),
            Some(raw) => raw
                .parse::<Decimal>()
                .ok()
                .filter(|size| *size > Decimal::ZERO)
                .ok_or_else(|| format!("box {raw}: a decimal above 0")),
        };
        let count = |word: &str| match field(word) {
            None => Ok(3),
            Some(raw) => raw
                .parse::<u8>()
                .ok()
                .filter(|n| *n >= 1)
                .ok_or_else(|| format!("{word} {raw}: a whole number from 1 to 255")),
        };
        Ok(Some(match style.as_str() {
            "heikin" => Self::Heikin,
            "renko" => Self::Renko(size()?),
            "range" => Self::Range(size()?),
            "kagi" => Self::Kagi(size()?),
            "line_break" => Self::LineBreak(count("lines")?),
            _ => Self::PointFigure {
                size: size()?,
                reversal: count("reversal")?,
                one_step_back: match field("one_step_back").as_deref() {
                    None | Some("false") => false,
                    Some("true") => true,
                    Some(raw) => return Err(format!("one_step_back {raw}: true or false")),
                },
            },
        }))
    }

    /// What a row counts toward [`MAX_ROWS`]: Point & figure's figures, else 1.
    fn weight(self, row: &Brick) -> u64 {
        match self {
            // A quotient past Decimal's range weighs u64::MAX, which no room holds.
            Self::PointFigure { size, .. } => (row.close - row.open)
                .abs()
                .checked_div(size)
                .and_then(|figures| figures.round().to_u64())
                .map_or(u64::MAX, |figures| figures.saturating_add(1)),
            _ => 1,
        }
    }
}

/// One row of a style: `n` its index from the series' first row, `time` the start of the input bar that last
/// changed it, `back` Point & figure's one-step-back level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Brick {
    pub n: u64,
    pub time: i64,
    pub open: Decimal,
    pub high: Decimal,
    pub low: Decimal,
    pub close: Decimal,
    pub volume: Decimal,
    pub closed: bool,
    pub up: bool,
    pub back: Option<Decimal>,
}

impl Brick {
    /// `open` to `close` at `time`, its range theirs.
    fn line(time: i64, open: Decimal, close: Decimal, volume: Decimal, up: bool) -> Self {
        Self {
            n: 0,
            time,
            open,
            high: open.max(close),
            low: open.min(close),
            close,
            volume,
            closed: true,
            up,
            back: None,
        }
    }
}

/// What a closed bar changed: rows from `n` on, or the whole series.
#[derive(Debug, PartialEq, Eq)]
pub enum Change {
    From(u64, Vec<Brick>),
    All(Vec<Brick>),
}

/// A style's state after its closed bars, but the closed rows.
#[derive(Clone, Debug, Default)]
struct Machine {
    seed: Option<Seed>,
    /// Volume since the last row took it.
    volume: Decimal,
    /// Rows a later bar may still change: Range's open bar, Kagi's and Point & figure's last column.
    live: Vec<Brick>,
}

/// What the first bar fixes.
#[derive(Clone, Copy, Debug)]
enum Seed {
    Renko {
        base: Decimal,
        bottom: i64,
        top: i64,
    },
    Start(Decimal),
    Grid {
        floor: Decimal,
        ceil: Decimal,
    },
}

/// The grid line at or below `p`.
fn below(p: Decimal, size: Decimal) -> Decimal {
    let r = p % size;
    if r < Decimal::ZERO {
        p - r - size
    } else {
        p - r
    }
}

/// The grid line at or above `p`.
fn above(p: Decimal, size: Decimal) -> Decimal {
    let r = p % size;
    if r > Decimal::ZERO {
        p - r + size
    } else {
        p - r
    }
}

impl Machine {
    /// `bar` folded on after `done`; the rows it closed. `room` bounds Renko's and Range's loops.
    fn step(
        &mut self,
        kind: ChartType,
        done: &[Brick],
        bar: &OHLCV,
        room: u64,
    ) -> Result<Vec<Brick>, TooMany> {
        let mut out = Vec::new();
        let (t, c) = (bar.time, bar.close);
        self.volume += bar.volume;
        match kind {
            ChartType::Heikin => {
                let two = Decimal::TWO;
                let open = done
                    .last()
                    .map_or((bar.open + c) / two, |prev| (prev.open + prev.close) / two);
                let close = (bar.open + bar.high + bar.low + c) / Decimal::from(4);
                out.push(Brick {
                    high: bar.high.max(open).max(close),
                    low: bar.low.min(open).min(close),
                    ..Brick::line(t, open, close, Decimal::ZERO, close > open)
                });
            }
            ChartType::Renko(size) => {
                let Seed::Renko { base, bottom, top } = self.seed.get_or_insert(Seed::Renko {
                    base: below(c, size),
                    bottom: 0,
                    top: 0,
                }) else {
                    unreachable!("a Renko seed")
                };
                let at = |k: i64| *base + Decimal::from(k) * size;
                while c >= at(*top + 1) {
                    out.push(Brick::line(t, at(*top), at(*top + 1), Decimal::ZERO, true));
                    (*bottom, *top) = (*top, *top + 1);
                    if out.len() as u64 > room {
                        return Err(TooMany);
                    }
                }
                while c <= at(*bottom - 1) {
                    out.push(Brick::line(
                        t,
                        at(*bottom),
                        at(*bottom - 1),
                        Decimal::ZERO,
                        false,
                    ));
                    (*bottom, *top) = (*bottom - 1, *bottom);
                    if out.len() as u64 > room {
                        return Err(TooMany);
                    }
                }
            }
            ChartType::Range(size) => {
                let flat = |p: Decimal| Brick::line(t, p, p, Decimal::ZERO, false);
                let mut open = self.live.pop().unwrap_or_else(|| flat(bar.open));
                let path = if c >= bar.open {
                    [bar.open, bar.low, bar.high, c]
                } else {
                    [bar.open, bar.high, bar.low, c]
                };
                for q in path {
                    while q >= open.low + size {
                        let to = open.low + size;
                        out.push(Brick {
                            time: t,
                            high: to,
                            close: to,
                            up: to > open.open,
                            ..open
                        });
                        open = flat(to);
                        if out.len() as u64 > room {
                            return Err(TooMany);
                        }
                    }
                    while q <= open.high - size {
                        let to = open.high - size;
                        out.push(Brick {
                            time: t,
                            low: to,
                            close: to,
                            up: to > open.open,
                            ..open
                        });
                        open = flat(to);
                        if out.len() as u64 > room {
                            return Err(TooMany);
                        }
                    }
                    open.high = open.high.max(q);
                    open.low = open.low.min(q);
                    open.close = q;
                }
                if let Some(last) = out.last_mut() {
                    last.volume = std::mem::take(&mut self.volume);
                }
                open.time = t;
                open.volume = self.volume;
                open.up = open.close > open.open;
                self.live.push(open);
                return Ok(out);
            }
            ChartType::LineBreak(lines) => {
                let Seed::Start(start) = *self.seed.get_or_insert(Seed::Start(bar.open)) else {
                    unreachable!("a Line break seed")
                };
                match done.last() {
                    None if c != start => {
                        out.push(Brick::line(t, start, c, Decimal::ZERO, c > start))
                    }
                    None => {}
                    Some(last) => {
                        let recent = &done[done.len().saturating_sub(usize::from(lines))..];
                        let top = recent.iter().map(|b| b.high).max().unwrap_or(last.high);
                        let bottom = recent.iter().map(|b| b.low).min().unwrap_or(last.low);
                        if if last.up {
                            c > last.close
                        } else {
                            c < last.close
                        } {
                            out.push(Brick::line(t, last.close, c, Decimal::ZERO, c > last.close));
                        } else if if last.up { c < bottom } else { c > top } {
                            out.push(Brick::line(t, last.open, c, Decimal::ZERO, c > last.open));
                        }
                    }
                }
            }
            ChartType::Kagi(reversal) => {
                let Seed::Start(start) = *self.seed.get_or_insert(Seed::Start(c)) else {
                    unreachable!("a Kagi seed")
                };
                let from = self.live.last().map_or(start, |last| last.close);
                match self.live.last_mut() {
                    Some(last)
                        if if last.up {
                            c > last.close
                        } else {
                            c < last.close
                        } =>
                    {
                        last.time = t;
                        last.close = c;
                        last.high = last.open.max(c);
                        last.low = last.open.min(c);
                        last.volume += std::mem::take(&mut self.volume);
                    }
                    _ if (c - from).abs() >= reversal => {
                        out.extend(self.live.pop());
                        let volume = std::mem::take(&mut self.volume);
                        self.live.push(Brick::line(t, from, c, volume, c > from));
                    }
                    _ => {}
                }
                return Ok(out);
            }
            ChartType::PointFigure {
                size,
                reversal,
                one_step_back,
            } => {
                let Seed::Grid { floor, ceil } = *self.seed.get_or_insert(Seed::Grid {
                    floor: below(c, size),
                    ceil: above(c, size),
                }) else {
                    unreachable!("a Point & figure seed")
                };
                let Some(last) = self.live.last_mut() else {
                    let column = if below(c, size) >= floor + size {
                        Some((floor + size, below(c, size), true))
                    } else if above(c, size) <= ceil - size {
                        Some((ceil - size, above(c, size), false))
                    } else {
                        None
                    };
                    if let Some((open, close, up)) = column {
                        let volume = std::mem::take(&mut self.volume);
                        self.live.push(Brick::line(t, open, close, volume, up));
                    }
                    return Ok(out);
                };
                let on = if last.up {
                    below(c, size)
                } else {
                    above(c, size)
                };
                let turn = Decimal::from(reversal) * size;
                if if last.up {
                    on > last.close
                } else {
                    on < last.close
                } {
                    last.time = t;
                    last.close = on;
                    last.high = last.high.max(on);
                    last.low = last.low.min(on);
                    last.volume += std::mem::take(&mut self.volume);
                } else if if last.up {
                    c <= last.close - turn
                } else {
                    c >= last.close + turn
                } {
                    let (open, close) = if last.up {
                        (last.close - size, above(c, size))
                    } else {
                        (last.close + size, below(c, size))
                    };
                    let volume = std::mem::take(&mut self.volume);
                    if one_step_back
                        && reversal == 1
                        && last.open == last.close
                        && last.back.is_none()
                    {
                        *last = Brick {
                            high: last.close.max(open).max(close),
                            low: last.close.min(open).min(close),
                            back: Some(last.close),
                            ..Brick::line(t, open, close, last.volume + volume, !last.up)
                        };
                    } else {
                        let up = !last.up;
                        out.extend(self.live.pop());
                        self.live.push(Brick::line(t, open, close, volume, up));
                    }
                }
                return Ok(out);
            }
        }
        if let Some(last) = out.last_mut() {
            last.volume = std::mem::take(&mut self.volume);
        }
        Ok(out)
    }
}

/// `bar` folded on after `rows` (weighing `weight`): the rows it closed, numbered on and closed.
fn advance(
    kind: ChartType,
    rows: &[Brick],
    weight: u64,
    open: &mut Machine,
    bar: &OHLCV,
) -> Result<Vec<Brick>, TooMany> {
    let room = if kind == ChartType::Heikin {
        u64::MAX
    } else {
        MAX_ROWS.saturating_sub(weight)
    };
    let mut new = open.step(kind, rows, bar, room)?;
    let more: u64 = new
        .iter()
        .chain(&open.live)
        .fold(0, |sum: u64, row| sum.saturating_add(kind.weight(row)));
    if more > room {
        return Err(TooMany);
    }
    for (i, row) in new.iter_mut().enumerate() {
        row.n = (rows.len() + i) as u64;
        row.closed = true;
    }
    Ok(new)
}

/// One style over one series' bars: closed bars by start, the rows they closed, and the rest of the state.
#[derive(Clone, Debug)]
pub struct Fold {
    kind: ChartType,
    bars: BTreeMap<i64, OHLCV>,
    rows: Vec<Brick>,
    open: Machine,
    /// The closed rows' weight toward [`MAX_ROWS`].
    weight: u64,
    /// The newest forming bar projected ([`Self::tail`]): a close for an
    /// earlier bar may land after it, and keeps it.
    forming: Option<OHLCV>,
}

impl Fold {
    #[must_use]
    pub fn new(kind: ChartType) -> Self {
        Self {
            kind,
            bars: BTreeMap::new(),
            rows: Vec::new(),
            open: Machine::default(),
            weight: 0,
            forming: None,
        }
    }

    #[must_use]
    pub fn kind(&self) -> ChartType {
        self.kind
    }

    /// `bars` held by start, the series rebuilt from the first; the whole series.
    ///
    /// # Errors
    /// [`TooMany`].
    pub fn absorb(&mut self, bars: &[OHLCV]) -> Result<Vec<Brick>, TooMany> {
        self.bars.extend(bars.iter().map(|bar| (bar.time, *bar)));
        let Self {
            kind,
            bars,
            rows,
            open,
            weight,
            ..
        } = self;
        rows.clear();
        *open = Machine::default();
        *weight = 0;
        for bar in bars.values() {
            let new = advance(*kind, rows, *weight, open, bar)?;
            *weight += new.iter().map(|row| kind.weight(row)).sum::<u64>();
            rows.extend(new);
        }
        Ok(self.series())
    }

    /// A closed bar: after the last held, folded on (`From` the first row it could change); else
    /// [`Self::absorb`]ed (`All`).
    ///
    /// # Errors
    /// [`TooMany`].
    pub fn close(&mut self, bar: &OHLCV) -> Result<Change, TooMany> {
        let change = self.closed(bar)?;
        let Some(forming) = self.forming.filter(|forming| forming.time > bar.time) else {
            self.forming = None;
            return Ok(change);
        };
        // A late close: the later bar forming is projected on it again.
        let (n, tail) = self.tail(&forming)?;
        let keep = |from: u64, mut rows: Vec<Brick>| {
            rows.truncate(usize::try_from(n.saturating_sub(from)).unwrap_or(usize::MAX));
            rows.extend(tail);
            rows
        };
        Ok(match change {
            Change::From(from, rows) => Change::From(from, keep(from, rows)),
            Change::All(rows) => Change::All(keep(0, rows)),
        })
    }

    fn closed(&mut self, bar: &OHLCV) -> Result<Change, TooMany> {
        if self
            .bars
            .last_key_value()
            .is_some_and(|(at, _)| *at >= bar.time)
        {
            return self.absorb(&[*bar]).map(Change::All);
        }
        self.bars.insert(bar.time, *bar);
        let n = self.rows.len();
        let new = advance(self.kind, &self.rows, self.weight, &mut self.open, bar)?;
        self.weight += new.iter().map(|row| self.kind.weight(row)).sum::<u64>();
        self.rows.extend(new);
        Ok(Change::From(n as u64, self.series().split_off(n)))
    }

    /// The forming bar's projection, held as the newest: the first row it may change, and the rows
    /// from it, none closed.
    ///
    /// # Errors
    /// [`TooMany`].
    pub fn form(&mut self, forming: &OHLCV) -> Result<(u64, Vec<Brick>), TooMany> {
        self.forming = Some(*forming);
        self.tail(forming)
    }

    /// The forming bar's projection: the first row it may change, and the rows from it, none closed.
    ///
    /// # Errors
    /// [`TooMany`].
    pub fn tail(&self, forming: &OHLCV) -> Result<(u64, Vec<Brick>), TooMany> {
        let mut open = self.open.clone();
        let mut rows = advance(self.kind, &self.rows, self.weight, &mut open, forming)?;
        rows.extend(open.live);
        let n = self.rows.len();
        for (i, row) in rows.iter_mut().enumerate() {
            row.n = (n + i) as u64;
            row.closed = false;
        }
        Ok((n as u64, rows))
    }

    /// The closed rows, then the live ones unclosed.
    fn series(&self) -> Vec<Brick> {
        let n = self.rows.len();
        let mut all = self.rows.clone();
        all.extend(self.open.live.iter().enumerate().map(|(i, row)| Brick {
            n: (n + i) as u64,
            closed: false,
            ..*row
        }));
        all
    }
}

/// `bars` (each with whether it closed) as `kind`'s series: one fold, a forming bar through [`Fold::tail`].
///
/// # Errors
/// [`TooMany`].
pub fn transform(kind: ChartType, bars: &[(OHLCV, bool)]) -> Result<Vec<Brick>, TooMany> {
    let mut fold = Fold::new(kind);
    let closed: Vec<OHLCV> = bars
        .iter()
        .filter(|(_, c)| *c)
        .map(|(bar, _)| *bar)
        .collect();
    let mut rows = fold.absorb(&closed)?;
    if let Some((forming, _)) = bars.iter().rev().find(|(_, closed)| !closed) {
        let (n, tail) = fold.tail(forming)?;
        rows.truncate(n as usize);
        rows.extend(tail);
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> Decimal {
        s.parse().unwrap()
    }

    fn bar(time: i64, o: Decimal, h: Decimal, l: Decimal, c: Decimal) -> OHLCV {
        OHLCV {
            time,
            open: o,
            high: h,
            low: l,
            close: c,
            volume: Decimal::ONE,
            vwap: None,
            ..OHLCV::default()
        }
    }

    /// One bar a close, o=h=l=c, starts 1, 2, …
    fn closes(closes: &[Decimal]) -> Vec<OHLCV> {
        closes
            .iter()
            .zip(1..)
            .map(|(c, t)| bar(t, *c, *c, *c, *c))
            .collect()
    }

    fn all_closed(bars: &[OHLCV]) -> Vec<(OHLCV, bool)> {
        bars.iter().map(|bar| (*bar, true)).collect()
    }

    /// `(open, close, up, start, closed)` per row.
    fn shape(rows: &[Brick]) -> Vec<(Decimal, Decimal, bool, i64, bool)> {
        rows.iter()
            .map(|r| (r.open, r.close, r.up, r.time, r.closed))
            .collect()
    }

    fn renko_bars() -> Vec<OHLCV> {
        closes(&[
            d("10.2"),
            d("11.1"),
            d("12.3"),
            d("11.9"),
            d("10.4"),
            d("9.8"),
        ])
    }

    fn kagi_bars() -> Vec<OHLCV> {
        closes(&[
            d("10"),
            d("10.5"),
            d("11.2"),
            d("11.8"),
            d("10.7"),
            d("10.9"),
            d("9.5"),
        ])
    }

    fn line_break_bars() -> Vec<OHLCV> {
        let mut bars = closes(&[d("11"), d("12"), d("13"), d("12.5"), d("9.9")]);
        bars[0].open = d("10");
        bars
    }

    fn point_figure_bars() -> Vec<OHLCV> {
        closes(&[
            d("10.5"),
            d("11.2"),
            d("12.7"),
            d("13.1"),
            d("11.4"),
            d("9.9"),
        ])
    }

    fn range_bars() -> Vec<OHLCV> {
        vec![
            bar(1, d("10"), d("10.6"), d("9.8"), d("10.5")),
            bar(2, d("10.5"), d("11.2"), d("10.4"), d("11.0")),
        ]
    }

    fn heikin_bars() -> Vec<OHLCV> {
        vec![
            bar(1, d("10"), d("12"), d("9"), d("11")),
            bar(2, d("11"), d("13"), d("10"), d("12")),
        ]
    }

    const PF: ChartType = ChartType::PointFigure {
        size: Decimal::ONE,
        reversal: 3,
        one_step_back: false,
    };

    /// Every fixture with its style.
    fn fixtures() -> Vec<(ChartType, Vec<OHLCV>)> {
        vec![
            (ChartType::Renko(Decimal::ONE), renko_bars()),
            (ChartType::Kagi(Decimal::ONE), kagi_bars()),
            (ChartType::LineBreak(3), line_break_bars()),
            (PF, point_figure_bars()),
            (ChartType::Range(Decimal::ONE), range_bars()),
            (ChartType::Heikin, heikin_bars()),
        ]
    }

    #[test]
    fn renko_lays_a_brick_a_box_and_turns_on_two() {
        let rows = transform(ChartType::Renko(Decimal::ONE), &all_closed(&renko_bars())).unwrap();
        assert_eq!(
            shape(&rows),
            vec![
                (d("10"), d("11"), true, 2, true),
                (d("11"), d("12"), true, 3, true),
                (d("11"), d("10"), false, 6, true),
            ]
        );
        assert_eq!(rows.iter().map(|r| r.n).collect::<Vec<_>>(), vec![0, 1, 2]);
    }

    #[test]
    fn kagi_runs_on_and_turns_on_the_reversal_its_last_column_open() {
        let rows = transform(ChartType::Kagi(Decimal::ONE), &all_closed(&kagi_bars())).unwrap();
        assert_eq!(
            shape(&rows),
            vec![
                (d("10"), d("11.8"), true, 4, true),
                (d("11.8"), d("9.5"), false, 7, false),
            ]
        );
    }

    #[test]
    fn line_break_reverses_past_the_last_three_lines() {
        let rows = transform(ChartType::LineBreak(3), &all_closed(&line_break_bars())).unwrap();
        assert_eq!(
            shape(&rows),
            vec![
                (d("10"), d("11"), true, 1, true),
                (d("11"), d("12"), true, 2, true),
                (d("12"), d("13"), true, 3, true),
                (d("12"), d("9.9"), false, 5, true),
            ]
        );
    }

    #[test]
    fn point_figure_turns_on_three_boxes_its_last_column_open() {
        let rows = transform(PF, &all_closed(&point_figure_bars())).unwrap();
        assert_eq!(
            shape(&rows),
            vec![
                (d("11"), d("13"), true, 4, true),
                (d("12"), d("10"), false, 6, false),
            ]
        );
    }

    #[test]
    fn point_figure_one_step_back_takes_a_one_box_turn_at_a_reversal_of_one() {
        let path = closes(&[d("100"), d("101"), d("103"), d("102"), d("103"), d("104")]);
        let at = |one_step_back| {
            let kind = ChartType::PointFigure {
                size: Decimal::ONE,
                reversal: 1,
                one_step_back,
            };
            transform(kind, &all_closed(&path))
                .unwrap()
                .iter()
                .map(|r| (r.open, r.close, r.up, r.back))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            at(false),
            vec![
                (d("101"), d("103"), true, None),
                (d("102"), d("102"), false, None),
                (d("103"), d("104"), true, None),
            ]
        );
        assert_eq!(
            at(true),
            vec![
                (d("101"), d("103"), true, None),
                (d("103"), d("104"), true, Some(d("102"))),
            ]
        );
    }

    #[test]
    fn range_closes_a_bar_at_the_box_and_leaves_the_next_open() {
        let rows = transform(ChartType::Range(Decimal::ONE), &all_closed(&range_bars())).unwrap();
        let ohlc: Vec<_> = rows
            .iter()
            .map(|r| (r.open, r.high, r.low, r.close, r.closed))
            .collect();
        assert_eq!(
            ohlc,
            vec![
                (d("10"), d("10.8"), d("9.8"), d("10.8"), true),
                (d("10.8"), d("11.2"), d("10.8"), d("11.0"), false),
            ]
        );
    }

    #[test]
    fn heikin_averages_each_bar_on_the_last() {
        let rows = transform(ChartType::Heikin, &all_closed(&heikin_bars())).unwrap();
        let ohlc: Vec<_> = rows
            .iter()
            .map(|r| (r.open, r.high, r.low, r.close, r.time))
            .collect();
        assert_eq!(
            ohlc,
            vec![
                (d("10.5"), d("12"), d("9"), d("10.5"), 1),
                (d("10.5"), d("13"), d("10"), d("11.5"), 2),
            ]
        );
    }

    #[test]
    fn a_forming_bar_never_closes_a_row_it_touched_and_tail_holds_nothing() {
        for (kind, bars) in fixtures() {
            let last = *bars.last().unwrap();
            let mut asked = all_closed(&bars);
            asked.last_mut().unwrap().1 = false;
            let projected = transform(kind, &asked).unwrap();
            let settled = transform(kind, &all_closed(&bars)).unwrap();
            let unflagged = |rows: &[Brick]| {
                rows.iter()
                    .map(|r| Brick { closed: true, ..*r })
                    .collect::<Vec<_>>()
            };
            assert_eq!(unflagged(&projected), unflagged(&settled), "{kind:?}");
            assert!(projected.iter().any(|r| r.time == last.time), "{kind:?}");
            for row in projected.iter().filter(|r| r.time == last.time) {
                assert!(
                    !row.closed,
                    "{kind:?}: row {} the forming bar touched",
                    row.n
                );
            }
            let mut fold = Fold::new(kind);
            fold.absorb(&bars[..bars.len() - 1]).unwrap();
            assert_eq!(
                fold.tail(&last).unwrap(),
                fold.tail(&last).unwrap(),
                "{kind:?}"
            );
        }
    }

    /// A bar's close landing after the next bar's forming frame answers its rows and the forming bar's projection again:
    /// what a client holds is the series as if the close had come first.
    #[test]
    fn a_late_close_keeps_the_later_forming_bar_projected() {
        for (kind, bars) in fixtures() {
            let k = bars.len();
            let mut fold = Fold::new(kind);
            let mut shown = fold.absorb(&bars[..k - 2]).unwrap();
            let apply = |shown: &mut Vec<Brick>, from: u64, rows: Vec<Brick>| {
                shown.truncate(usize::try_from(from).unwrap());
                shown.extend(rows);
            };
            let (n, rows) = fold.form(&bars[k - 1]).unwrap();
            apply(&mut shown, n, rows);
            match fold.close(&bars[k - 2]).unwrap() {
                Change::From(n, rows) => apply(&mut shown, n, rows),
                Change::All(rows) => shown = rows,
            }
            let mut asked = all_closed(&bars);
            asked.last_mut().unwrap().1 = false;
            assert_eq!(shown, transform(kind, &asked).unwrap(), "{kind:?}");
        }
    }

    #[test]
    fn an_older_chunk_rebuilds_from_its_seed() {
        let bars = renko_bars();
        let whole = transform(ChartType::Renko(Decimal::ONE), &all_closed(&bars)).unwrap();
        let mut fold = Fold::new(ChartType::Renko(Decimal::ONE));
        let late = fold.absorb(&bars[3..]).unwrap();
        assert_ne!(late, whole);
        assert_eq!(fold.absorb(&bars[..3]).unwrap(), whole);
        let mut fold = Fold::new(ChartType::Renko(Decimal::ONE));
        fold.absorb(&bars[1..]).unwrap();
        assert_eq!(fold.close(&bars[0]).unwrap(), Change::All(whole));
    }

    #[test]
    fn a_closed_bar_in_order_answers_the_rows_from_the_first_open() {
        let bars = kagi_bars();
        let mut fold = Fold::new(ChartType::Kagi(Decimal::ONE));
        fold.absorb(&bars[..6]).unwrap();
        let Change::From(n, rows) = fold.close(&bars[6]).unwrap() else {
            panic!("in order")
        };
        let whole = transform(ChartType::Kagi(Decimal::ONE), &all_closed(&bars)).unwrap();
        assert_eq!((n, rows.as_slice()), (1, &whole[1..]));
    }

    #[test]
    fn a_box_too_small_is_too_many_and_one_that_fits_builds_all() {
        let one = Decimal::ONE;
        let move_up = [
            (bar(1, d("100"), d("100"), d("100"), d("100")), true),
            (bar(2, d("100"), d("1100"), d("100"), d("1100")), true),
        ];
        let small = d("0.01");
        let pf = |size| ChartType::PointFigure {
            size,
            reversal: 3,
            one_step_back: false,
        };
        for kind in [ChartType::Renko(small), ChartType::Range(small), pf(small)] {
            assert_eq!(transform(kind, &move_up), Err(TooMany), "{kind:?}");
        }
        assert_eq!(
            transform(ChartType::Renko(one), &move_up).unwrap().len(),
            1000
        );
        assert_eq!(
            transform(ChartType::Range(one), &move_up).unwrap().len(),
            1001
        );
        assert_eq!(transform(pf(one), &move_up).unwrap().len(), 1);
    }

    /// A Point & figure box so small a move over it overflows a decimal is too many, not a panic.
    #[test]
    fn a_box_a_move_overflows_is_too_many() {
        let tiny = ChartType::PointFigure {
            size: d("0.0000000000000000000000000001"),
            reversal: 3,
            one_step_back: false,
        };
        let move_up = [
            (bar(1, d("100"), d("100"), d("100"), d("100")), true),
            (bar(2, d("100"), d("110"), d("100"), d("110")), true),
        ];
        assert_eq!(transform(tiny, &move_up), Err(TooMany));
    }

    #[test]
    fn the_words_refuse_what_the_style_does_not_take() {
        let of = |query: &[(&str, &str)]| {
            ChartType::of_words(|key| {
                query
                    .iter()
                    .find(|(k, _)| *k == key)
                    .map(|(_, v)| (*v).to_string())
            })
        };
        assert_eq!(of(&[]), Ok(None));
        assert_eq!(
            of(&[("style", "renko"), ("box", "0.25")]),
            Ok(Some(ChartType::Renko(d("0.25"))))
        );
        assert_eq!(
            of(&[
                ("style", "point_figure"),
                ("box", "1"),
                ("one_step_back", "true")
            ]),
            Ok(Some(ChartType::PointFigure {
                size: Decimal::ONE,
                reversal: 3,
                one_step_back: true
            }))
        );
        for (query, word) in [
            (vec![("box", "1")], "box"),
            (vec![("style", "candles")], "style"),
            (vec![("style", "renko")], "box"),
            (vec![("style", "renko"), ("box", "0")], "box"),
            (
                vec![("style", "renko"), ("box", "1"), ("lines", "2")],
                "lines",
            ),
            (vec![("style", "heikin"), ("box", "1")], "box"),
            (vec![("style", "line_break"), ("lines", "0")], "lines"),
            (
                vec![("style", "point_figure"), ("box", "1"), ("reversal", "x")],
                "reversal",
            ),
        ] {
            let refused = of(&query).unwrap_err();
            assert!(refused.starts_with(word), "{query:?}: {refused}");
        }
    }
}
