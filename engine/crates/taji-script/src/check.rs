//! What `indicators/write` reports before a chart draws a script: one history
//! over a fixed fixture and the model's invariants against it. Its histories run on
//! exactly `BAR_FUEL` a bar (M6 decision 9, kept by M7i decision 13).

use std::sync::OnceLock;
use std::time::Instant;

use serde::Serialize;
use serde_json::Value;
use taji_indicators::anchor::{self, Period};
use taji_indicators::defs::Source;
use taji_indicators::manifest::{Anchoring, Asof, Data, Feed, Manifest, bars_row, fold};
use taji_indicators::stream::{Bar, synthetic_15m};
use taji_types::ohlcv::Timeframe;

use crate::lane::{InstanceId, NO_DRAWINGS, utc};
use crate::wasm::Unused;
use crate::{Batch, DefId, Fault, Lane};

/// Bars at the end of `ticks_then_close` that arrive as ticks and a close.
pub const TICKED: usize = 20;

/// The 15-minute [`synthetic_15m`] bars with the regular open unknown, built once.
pub fn fixture() -> &'static [Bar] {
    static BARS: OnceLock<Vec<Bar>> = OnceLock::new();
    BARS.get_or_init(|| {
        synthetic_15m()
            .into_iter()
            .map(|b| Bar {
                regular_open: f64::NAN,
                ..b
            })
            .collect()
    })
}

/// What a script's check found over the fixture history.
#[derive(Clone, Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "CheckReport")]
pub struct Report {
    /// Bars in the fixture history.
    pub bars: usize,
    /// How long the run took, in milliseconds.
    pub ms: f64,
    /// One row per plot the script draws.
    pub plots: Vec<PlotStats>,
    /// What the script logged.
    pub logs: Vec<String>,
    /// The model's invariants against the run.
    pub invariants: Vec<Invariant>,
    /// Why the run stopped, `null` when it ran to the end.
    pub fault: Option<String>,
    /// What the run holds at its end.
    pub drawings: Drawn,
}

/// The drawings, tables, cards and bars panel a run holds at its end, by kind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct Drawn {
    /// Count of line drawings.
    pub lines: usize,
    /// Count of label drawings.
    pub labels: usize,
    /// Count of box drawings.
    pub boxes: usize,
    /// Count of polyline drawings.
    pub polylines: usize,
    /// Count of tables.
    pub tables: usize,
    /// Count of cards.
    pub cards: usize,
    /// Count of categories in the bars panel, 0 with no panel.
    pub bar_categories: usize,
}

impl Report {
    fn new(bars: usize) -> Self {
        Self {
            bars,
            ms: 0.0,
            plots: Vec::new(),
            logs: Vec::new(),
            invariants: Vec::new(),
            fault: None,
            drawings: Drawn::default(),
        }
    }

    fn faulted(bars: usize, fault: String) -> Self {
        Self {
            fault: Some(fault),
            ..Self::new(bars)
        }
    }
}

impl Drawn {
    fn of(drawings: &str) -> Self {
        let v: Value = serde_json::from_str(drawings).unwrap_or_default();
        let n = |k: &str| v[k].as_array().map_or(0, Vec::len);
        Self {
            lines: n("lines"),
            labels: n("labels"),
            boxes: n("boxes"),
            polylines: n("polylines"),
            tables: n("tables"),
            cards: n("cards"),
            bar_categories: v["bars"]["categories"].as_array().map_or(0, Vec::len),
        }
    }
}

/// `first` is the time of the first bar not na; `last` the last bar's value, None when na.
#[derive(Clone, Debug, Serialize, schemars::JsonSchema)]
pub struct PlotStats {
    /// The plot's name.
    pub name: String,
    /// Bars where the plot is na.
    pub na: usize,
    /// The time of the first bar where the plot is not na; `null` if none.
    pub first: Option<i64>,
    /// The least value over the bars; `null` when every bar is na.
    pub min: Option<f64>,
    /// The greatest value over the bars; `null` when every bar is na.
    pub max: Option<f64>,
    /// The last bar's value; `null` when it is na.
    pub last: Option<f64>,
}

#[derive(Clone, Debug, Serialize, schemars::JsonSchema)]
pub struct Invariant {
    /// Which invariant: `determinism`, `prefix`, `ticks_then_close`, `declared` (every input read and every plot written) or `expected` (one of the write's own expected answers).
    pub name: &'static str,
    /// Whether the run held it.
    pub ok: bool,
    /// Why it failed.
    pub detail: Option<String>,
    /// How to fix it.
    pub fix: &'static str,
}

/// One `data` group of fixture bars: its OHLCV and time, and the indices of the bars that open and close it.
struct Group {
    first: usize,
    last: usize,
    row: [f64; 6],
}

/// The fixture's bars grouped into `interval`'s bars, and whether its 15m bars nest in
/// them. Fixture-only: the fixture is one symbol, so `data.<name>`'s `symbol` reads the
/// fixture itself, and an intraday interval is `floor(time / seconds)` in UTC, not the
/// instrument's sessions, nesting where a whole number of 15m bars spans it.
fn groups(name: &str, interval: Option<&str>, bars: &[Bar]) -> Result<(Vec<Group>, bool), String> {
    let refused = |why: &str| {
        let word = interval.unwrap_or_default();
        format!("data {name}: interval {word}: {why}")
    };
    let tf = match interval {
        None => Timeframe::FifteenMinute,
        Some(w) => Timeframe::from_word(w).ok_or_else(|| refused("not an interval word"))?,
    };
    let by_period =
        |period| move |b: &Bar| anchor::period_of(period, b.date).map_or(0, |d| d as i64);
    let nests = !tf.is_intraday() || tf.seconds() % 900 == 0;
    let key: Box<dyn Fn(&Bar) -> i64> = match tf {
        Timeframe::Daily => Box::new(|b| b.date as i64),
        Timeframe::Weekly => Box::new(by_period(Period::Week)),
        Timeframe::Monthly => Box::new(by_period(Period::Month)),
        Timeframe::Yearly => Box::new(by_period(Period::Year)),
        tf if tf.is_intraday() => {
            let seconds = tf.seconds();
            Box::new(move |b| b.time.div_euclid(seconds))
        }
        _ => return Err(refused("only D, W, M, Y and intraday intervals are fed")),
    };
    let mut out: Vec<Group> = Vec::new();
    let mut open = None;
    for (i, b) in bars.iter().enumerate() {
        let k = key(b);
        match out.last_mut() {
            Some(g) if open == Some(k) => {
                g.last = i;
                g.row = fold(Some(&g.row), g.row[0], b);
            }
            _ => {
                open = Some(k);
                out.push(Group {
                    first: i,
                    last: i,
                    row: fold(None, b.time as f64, b),
                });
            }
        }
    }
    Ok((out, nests))
}

/// The manifest's feed columns over `bars`, bars `closed_through..` forming, by the fixture's rule, which
/// the kernel's feeds (the store's `feeds`) do not follow:
/// - a source input is its field word of the bar, a plot reference is refused;
/// - an anchor input starts by `anchor::starts` on the previous bar's date and reads `period_of` the bar's;
///   a time anchor is `anchor::since` on the previous bar's `period_start`;
/// - a `data` entry's `.at(k)` is the k-th newest [`groups`] group closed by the bar (by its open with
///   `asof: "open"`, else by its close: its own group when that bar closes it), `changed` when `.at(0)` is
///   not the previous bar's, and where its bars nest `.forming` folds its own group's bars through it;
/// - one finer than 15m holds no intrabars, refused where its bars do not tile 15m;
/// - a `data.events` entry holds none: `.last` NaN, never `changed`;
/// - a `data.product` entry holds no rows: `.last` holds each column the run's `columns` name (NaN or null), never
///   `changed`, `.rows` empty.
pub fn fixture_feeds(
    manifest: &Manifest,
    params: &Value,
    bars: &[Bar],
    closed_through: usize,
) -> Result<Vec<Vec<f64>>, String> {
    let params = manifest.params(params)?;
    let mut cols = Vec::new();
    for feed in manifest.feeds() {
        match feed {
            Feed::Source(n) => {
                let Some(source) = params[n].as_str().and_then(Source::from_word) else {
                    return Err(format!(
                        "input {n}: the write check cannot read another indicator's plot"
                    ));
                };
                cols.push(bars.iter().map(|b| source.of(b)).collect());
            }
            Feed::Anchor(n) => {
                let period = match manifest.anchoring(n, &params) {
                    Some(Anchoring::Period(period)) => period,
                    Some(Anchoring::Since(at)) => {
                        let (mut starts, mut start) = (Vec::new(), Vec::new());
                        for b in bars {
                            let (s, p) = anchor::since(at, start.last().copied(), b.time);
                            starts.push(f64::from(u8::from(s)));
                            start.push(p);
                        }
                        cols.extend([starts, start]);
                        continue;
                    }
                    None => unreachable!("the manifest took the word"),
                };
                let starts = |i: usize| {
                    let prev = i.checked_sub(1).map(|p| bars[p].date);
                    f64::from(u8::from(anchor::starts(period, prev, &bars[i])))
                };
                cols.push((0..bars.len()).map(starts).collect());
                cols.push(
                    bars.iter()
                        .map(|b| anchor::period_of(period, b.date).unwrap_or(f64::NAN))
                        .collect(),
                );
            }
            Feed::Bars(n, depth) => {
                let Some((_, Data::Bars { interval, asof, .. })) =
                    manifest.data.iter().find(|(d, _)| d == n)
                else {
                    unreachable!("a feed names a declared data entry");
                };
                let finer = interval
                    .as_deref()
                    .and_then(|w| Some((w, Timeframe::from_word(w)?)))
                    .filter(|(_, tf)| tf.is_intraday() && tf.seconds() < 900);
                if let Some((w, tf)) = finer {
                    if 900 % tf.seconds() != 0 {
                        return Err(format!(
                            "data {n}: interval {w}: does not nest in the fixture's 15m"
                        ));
                    }
                    let mut row = Vec::new();
                    bars_row(&mut row, depth, |_| None, false, None, false, Some(0));
                    cols.extend(row.into_iter().map(|x| vec![x; bars.len()]));
                    continue;
                }
                let (groups, nests) = groups(n, interval.as_deref(), bars)?;
                let open = *asof == Some(Asof::Open);
                let mut block = vec![Vec::with_capacity(bars.len()); feed.width()];
                // Groups that closed before bar i; the fold of bar i's group through it.
                let mut before = 0;
                let mut forming = [f64::NAN; 6];
                for (i, b) in bars.iter().enumerate() {
                    let ends = groups.get(before).is_some_and(|g| g.last == i);
                    let now = before + usize::from(!open && ends && i < closed_through);
                    let was = if open {
                        before
                            - usize::from(before > 0 && i > 0 && groups[before - 1].last == i - 1)
                    } else {
                        before
                    };
                    let g = &groups[before];
                    let prior = (g.first != i).then_some(forming.as_slice());
                    forming = fold(prior, g.row[0], b);
                    let mut row = Vec::with_capacity(block.len());
                    bars_row(
                        &mut row,
                        depth,
                        |k| Some(groups[now.checked_sub(k + 1)?].row),
                        now != was,
                        nests.then_some(forming),
                        nests,
                        None,
                    );
                    for (col, x) in block.iter_mut().zip(row) {
                        col.push(x);
                    }
                    before += usize::from(ends);
                }
                cols.extend(block);
            }
            Feed::Events(..) => {
                cols.extend((1..feed.width()).map(|_| vec![f64::NAN; bars.len()]));
                cols.push(vec![0.0; bars.len()]);
            }
            Feed::Product(_) => cols.extend((0..feed.width()).map(|_| vec![0.0; bars.len()])),
        }
    }
    Ok(cols)
}

/// A history's feed columns from per-bar rows: the first `width` cells of every row
/// transposed, then the rest of every row as one trailing column when any.
fn feeds_of(rows: &[Vec<f64>], width: usize) -> Vec<Vec<f64>> {
    let mut cols: Vec<Vec<f64>> = (0..width)
        .map(|j| rows.iter().map(|row| row[j]).collect())
        .collect();
    let pool: Vec<f64> = rows.iter().flat_map(|row| &row[width..]).copied().collect();
    if !pool.is_empty() {
        cols.push(pool);
    }
    cols
}

/// What one run of the invariants reads: `rows[i]` is bar `i`'s `width` manifest feed
/// cells, then its pool; `columns` is [`Lane::columns`]'s argument.
struct Over<'a> {
    def: DefId,
    params: &'a Value,
    columns: &'a Value,
    bars: &'a [Bar],
    rows: &'a [Vec<f64>],
    width: usize,
}

/// What `declared` fails on: `input <a>, <b> never read; plot <c> never written`.
fn declared(u: &Unused) -> Option<String> {
    let part = |kind: &str, names: &[String], what: &str| {
        (!names.is_empty()).then(|| format!("{kind} {} {what}", names.join(", ")))
    };
    let parts: Vec<String> = [
        part("input", &u.inputs, "never read"),
        part("plot", &u.plots, "never written"),
    ]
    .into_iter()
    .flatten()
    .collect();
    (!parts.is_empty()).then(|| parts.join("; "))
}

pub(crate) fn same(a: f64, b: f64) -> bool {
    a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan())
}

/// At most its first 120 characters.
fn short(s: &str) -> &str {
    s.char_indices().nth(120).map_or(s, |(i, _)| &s[..i])
}

/// `row <bar time>: <plot> <a> vs <b>` at the first row where `got` and `want` differ.
fn differ(names: &[String], bars: &[Bar], got: &[Vec<f64>], want: &[Vec<f64>]) -> Option<String> {
    let rows = got.first().map_or(0, Vec::len);
    (0..rows).find_map(|i| {
        names.iter().enumerate().find_map(|(k, name)| {
            let (a, b) = (got[k][i], want[k][i]);
            (!same(a, b)).then(|| format!("row {}: {name} {a} vs {b}", utc(bars[i].time)))
        })
    })
}

impl Lane {
    /// An instance of `o.def` with `o.columns` set, unless they are null or empty.
    fn open(&self, o: &Over) -> Result<InstanceId, Fault> {
        let id = self.instance(o.def, o.params)?;
        let empty = o.columns.is_null() || o.columns.as_object().is_some_and(|m| m.is_empty());
        if !empty && let Err(f) = self.columns(id, o.columns) {
            self.drop_instance(id);
            return Err(f);
        }
        Ok(id)
    }

    fn fresh_history(&self, o: &Over) -> Result<Batch, Fault> {
        let id = self.open(o)?;
        let cols = self.fixture_history(id, o.bars, &feeds_of(o.rows, o.width));
        self.drop_instance(id);
        cols
    }

    /// History to n−TICKED, then per remaining bar three ticks (open only; open to
    /// the high so far; the full bar) and its close, all on the close's feed row; the closed rows.
    fn ticked(&self, o: &Over) -> Result<Batch, Fault> {
        let id = self.open(o)?;
        let cols = self.ticks_then_close(id, o);
        self.drop_instance(id);
        cols
    }

    fn ticks_then_close(&self, id: InstanceId, o: &Over) -> Result<Batch, Fault> {
        let n = o.bars.len();
        let head = feeds_of(&o.rows[..n - TICKED], o.width);
        let mut cols = self.fixture_history(id, &o.bars[..n - TICKED], &head)?;
        for (i, bar) in o.bars.iter().enumerate().skip(n - TICKED) {
            let feed = &o.rows[i];
            let opened = Bar {
                high: bar.open,
                low: bar.open,
                close: bar.open,
                volume: 0.0,
                ..*bar
            };
            let rising = Bar {
                high: bar.high,
                close: bar.high,
                ..opened
            };
            for tick in [opened, rising, *bar] {
                if let Some(d) = self.step(id, &tick, feed, false)?.drawings {
                    cols.drawings = d;
                }
            }
            let row = self.step(id, bar, feed, true)?;
            for (col, x) in cols.values.iter_mut().zip(row.values) {
                col.push(x);
            }
            for (col, x) in cols.paints.iter_mut().zip(row.paints) {
                col.push(x);
            }
            if let Some(d) = row.drawings {
                cols.drawings = d;
            }
        }
        Ok(cols)
    }

    /// History over the first `half` bars, its rows; then, when it or `full`
    /// draws, the rest as closes, its final drawings.
    fn prefixed(&self, o: &Over, half: usize, full: &str) -> Result<Batch, Fault> {
        let id = self.open(o)?;
        let run = || {
            let head = feeds_of(&o.rows[..half], o.width);
            let mut batch = self.fixture_history(id, &o.bars[..half], &head)?;
            if batch.drawings == NO_DRAWINGS && full == NO_DRAWINGS {
                return Ok(batch);
            }
            for (i, bar) in o.bars.iter().enumerate().skip(half) {
                if let Some(d) = self.step(id, bar, &o.rows[i], true)?.drawings {
                    batch.drawings = d;
                }
            }
            Ok(batch)
        };
        let batch = run();
        self.drop_instance(id);
        batch
    }

    /// The write check over the fixed fixture; `columns` is [`Lane::columns`]'s argument, held by its every run.
    pub fn check(&self, def: DefId, params: &Value, columns: &Value) -> Report {
        let bars = fixture();
        let n = bars.len();
        let manifest = match self.bound(def, params) {
            Ok(m) => m,
            Err(f) => return Report::faulted(n, f.message),
        };
        let feeds = match fixture_feeds(&manifest, params, bars, n) {
            Ok(feeds) => feeds,
            Err(message) => return Report::faulted(n, message),
        };
        let rows: Vec<Vec<f64>> = (0..n)
            .map(|i| feeds.iter().map(|c| c[i]).collect())
            .collect();
        self.over(&manifest, def, params, columns, bars, &rows).0
    }

    /// The write check's report over `bars` whose feed rows are
    /// `rows` (each bar's manifest feed cells, then its pool), `columns` being
    /// [`Lane::columns`]'s argument. The batch is the full history run's, `None` when it faulted.
    pub fn check_over(
        &self,
        def: DefId,
        params: &Value,
        columns: &Value,
        bars: &[Bar],
        rows: &[Vec<f64>],
    ) -> (Report, Option<Batch>) {
        match self.bound(def, params) {
            Ok(manifest) => self.over(&manifest, def, params, columns, bars, rows),
            Err(f) => (Report::faulted(bars.len(), f.message), None),
        }
    }

    fn over(
        &self,
        manifest: &Manifest,
        def: DefId,
        params: &Value,
        columns: &Value,
        bars: &[Bar],
        rows: &[Vec<f64>],
    ) -> (Report, Option<Batch>) {
        let n = bars.len();
        let mut report = Report::new(n);
        let o = Over {
            def,
            params,
            columns,
            bars,
            rows,
            width: crate::lane::width(manifest),
        };
        let id = match self.open(&o) {
            Ok(id) => id,
            Err(f) => {
                report.fault = Some(f.to_string());
                return (report, None);
            }
        };
        let start = Instant::now();
        let full = self.fixture_history(id, bars, &feeds_of(rows, o.width));
        report.ms = taji_types::clock::took(start).as_secs_f64() * 1e3;
        let names: Vec<String> = manifest.outputs().map(|(n, _)| n.into_owned()).collect();
        let full = full.and_then(|b| {
            report.logs = self.logs(id)?;
            Ok(b)
        });
        let unused = self.unused(id);
        self.drop_instance(id);
        let full = match full {
            Ok(full) => full,
            Err(f) => {
                report.fault = Some(f.to_string());
                return (report, None);
            }
        };
        report.plots = names
            .iter()
            .zip(&full.values)
            .map(|(name, col)| {
                let values = || col.iter().copied().filter(|x| !x.is_nan());
                PlotStats {
                    name: name.clone(),
                    na: col.iter().filter(|x| x.is_nan()).count(),
                    first: col.iter().position(|x| !x.is_nan()).map(|i| bars[i].time),
                    min: values().reduce(f64::min),
                    max: values().reduce(f64::max),
                    last: col.last().copied().filter(|x| !x.is_nan()),
                }
            })
            .collect();

        // The slot columns after the values, named as the wire names them.
        let outputs: Vec<_> = manifest.outputs().map(|(n, _)| n.into_owned()).collect();
        let fills = manifest.fills.iter().enumerate();
        let columns: Vec<String> = names
            .iter()
            .cloned()
            .chain(
                manifest
                    .paints()
                    .iter()
                    .map(|&i| format!("{}:color", outputs[i])),
            )
            .chain(
                fills
                    .filter(|(_, (_, f))| f.painted())
                    .map(|(k, _)| format!("fill:{k}")),
            )
            .collect();
        report.drawings = Drawn::of(&full.drawings);
        let half = n / 2;
        let head = Batch {
            values: full.values.iter().map(|c| c[..half].to_vec()).collect(),
            paints: full.paints.iter().map(|c| c[..half].to_vec()).collect(),
            drawings: full.drawings.clone(),
            repaints: full.repaints,
        };
        let runs = [
            (
                "determinism",
                "compute from the bar, its inputs and data alone",
                self.fresh_history(&o),
                &full,
            ),
            (
                "prefix",
                "a bar's value may depend only on the bars up to it",
                self.prefixed(&o, half, &full.drawings),
                &head,
            ),
            (
                "ticks_then_close",
                "keep what carries from bar to bar in your struct's fields, which a tick rolls back",
                self.ticked(&o),
                &full,
            ),
        ];
        let declared = match unused {
            Ok(u) => declared(&u),
            Err(f) => Some(f.to_string()),
        };
        let declared = Invariant {
            name: "declared",
            ok: declared.is_none(),
            detail: declared,
            fix: "read every input and write every plot you declare, or drop them",
        };
        report.invariants = runs
            .into_iter()
            .map(|(name, fix, got, want)| {
                let detail = match got {
                    Ok(got) if got.same(want) => None,
                    Ok(got) => {
                        let v = got.values.len();
                        differ(&columns[..v], bars, &got.values, &want.values)
                            .or_else(|| differ(&columns[v..], bars, &got.paints, &want.paints))
                            .or_else(|| {
                                (got.drawings != want.drawings).then(|| {
                                    format!(
                                        "final drawings {} vs {}",
                                        short(&got.drawings),
                                        short(&want.drawings)
                                    )
                                })
                            })
                    }
                    Err(f) => Some(f.to_string()),
                };
                Invariant {
                    name,
                    ok: detail.is_none(),
                    detail,
                    fix,
                }
            })
            .chain([declared])
            .collect();
        (report, Some(full))
    }
}

#[cfg(test)]
mod heavy_tests {
    use super::*;

    use serde_json::json;
    use taji_indicators::defs::{self, Between};

    use crate::wasm::heavy_tests::script;

    const RSI: &str = include_str!("../examples/rsi.rs");
    const MA_SRC: &str = include_str!("../examples/ma_src.rs");
    const RSI_HTF: &str = include_str!("../examples/rsi_htf.rs");
    const VWAP_ANCHOR: &str = include_str!("../examples/vwap_anchor.rs");
    const ANCHORED_VWAP: &str = include_str!("../examples/anchored_vwap.rs");
    const MACD_COLORS: &str = include_str!("../examples/macd_colors.rs");
    const ZIGZAG: &str = include_str!("../examples/zigzag.rs");
    const DASHBOARD: &str = include_str!("../examples/dashboard.rs");
    const EVERY_KIND: &str = include_str!("../examples/every_kind.rs");
    const DRAWINGS_PROBE: &str = include_str!("../examples/drawings_probe.rs");
    const GRADIENT: &str = include_str!("../examples/gradient.rs");
    const CVD: &str = include_str!("../examples/cvd.rs");

    fn checked(source: &str) -> Report {
        let lane = Lane::shared();
        let def = lane.compile(source).unwrap().def;
        lane.check(def, &Value::Null, &Value::Null)
    }

    fn invariant<'r>(r: &'r Report, name: &str) -> &'r Invariant {
        r.invariants.iter().find(|i| i.name == name).unwrap()
    }

    fn assert_all_ok(r: &Report) {
        assert_eq!(r.fault, None);
        let names: Vec<_> = r.invariants.iter().map(|i| i.name).collect();
        assert_eq!(
            names,
            ["determinism", "prefix", "ticks_then_close", "declared"]
        );
        assert!(r.invariants.iter().all(|i| i.ok), "{:?}", r.invariants);
    }

    #[test]
    fn rsi_passes_every_invariant() {
        let r = checked(RSI);
        assert_eq!(r.fault, None);
        assert_eq!(r.bars, fixture().len());
        assert_eq!(r.invariants.len(), 4);
        assert!(r.invariants.iter().all(|i| i.ok), "{:?}", r.invariants);
        assert_eq!(r.plots.len(), 1);
        let rsi = &r.plots[0];
        assert_eq!((rsi.name.as_str(), rsi.na), ("rsi", 14));
        assert_eq!(rsi.first, Some(fixture()[14].time));
        assert!(
            rsi.min.unwrap() >= 0.0 && rsi.max.unwrap() <= 100.0,
            "{rsi:?}"
        );
        assert!(r.ms > 0.0);
    }

    #[test]
    fn a_fault_is_the_whole_report() {
        let r = checked(&script(
            "v: Plot,",
            "S { v: d.plot(\"v\", Kind::Line) }",
            "if bar.time > 1705680000 { panic!(\"late\"); }\n        out.set(self.v, 1.0);",
        ));
        assert!(
            r.fault.as_deref().unwrap().starts_with("threw at "),
            "{r:?}"
        );
        assert!(r.plots.is_empty() && r.invariants.is_empty());
    }

    #[test]
    fn the_fed_examples_pass_every_invariant() {
        for source in [MA_SRC, RSI_HTF, VWAP_ANCHOR, CVD] {
            assert_all_ok(&checked(source));
        }
    }

    /// The first column of built-in `name` at its defaults over `bars`, one source per bar.
    fn built_in(name: &str, bars: &[Bar], src: impl Fn(&Bar) -> f64) -> Vec<f64> {
        let mut step =
            (defs::by_name(name).unwrap().make)(&(defs::by_name(name).unwrap().defaults)())
                .unwrap();
        bars.iter()
            .map(|b| {
                step.next(b, src(b));
                step.outputs()[0]
            })
            .collect()
    }

    fn assert_close(got: &[f64], want: &[f64], what: &str) {
        assert_eq!(got.len(), want.len());
        for (i, (&g, &w)) in got.iter().zip(want).enumerate() {
            let ok = (g.is_nan() && w.is_nan()) || (g - w).abs() <= 1e-9 * g.abs().max(w.abs());
            assert!(
                ok,
                "{what}: bar {i} ({}): {g} vs {w}",
                utc(fixture()[i].time)
            );
        }
    }

    fn history_of(source: &str) -> (Vec<Vec<f64>>, Manifest) {
        let lane = Lane::shared();
        let compiled = lane.compile(source).unwrap();
        let bars = fixture();
        let feeds = fixture_feeds(&compiled.manifest, &Value::Null, bars, bars.len()).unwrap();
        let id = lane.instance(compiled.def, &Value::Null).unwrap();
        let cols = lane.history(id, bars, &feeds, false).unwrap().values;
        lane.drop_instance(id);
        (cols, compiled.manifest)
    }

    #[test]
    fn every_kind_serves_a_column_per_part_and_a_slot_per_painted_plot_and_fill() {
        let bars = fixture();
        let lane = Lane::shared();
        let compiled = lane.compile(EVERY_KIND).unwrap();
        let m = &compiled.manifest;
        let kinds: Vec<&str> = m.plots.iter().map(|(_, p)| p.word()).collect();
        let every = [
            "line",
            "line_breaks",
            "step",
            "step_breaks",
            "step_diamonds",
            "histogram",
            "cross",
            "area",
            "area_breaks",
            "columns",
            "circles",
            "char",
            "arrow",
            "candle",
            "bar",
            "bgcolor",
            "barcolor",
        ];
        assert_eq!(kinds, every);
        assert_eq!(m.outputs().count(), 23);
        assert_eq!(
            m.slot_keys().iter().map(|(n, _)| *n).collect::<Vec<_>>(),
            ["close", "mark", "move", "candle", "bg", "tint", "spread"]
        );
        let between: Vec<_> = m.fills.iter().map(|(_, f)| m.between(f)).collect();
        assert_eq!(
            between,
            [Some(Between::Plots(0, 2)), Some(Between::PlotAt(7, 0.0))]
        );
        let id = lane.instance(compiled.def, &Value::Null).unwrap();
        let got = lane.history(id, bars, &[], false).unwrap();
        lane.drop_instance(id);
        let col = |name: &str| &got.values[m.outputs().position(|(n, _)| n == name).unwrap()];
        let bits = |c: &[f64]| c.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        let of = |f: fn(&Bar) -> f64| bits(&bars.iter().map(f).collect::<Vec<_>>());
        for part in ["candle", "ohlc"] {
            assert_eq!(bits(col(&format!("{part}.open"))), of(|b| b.open));
            assert_eq!(bits(col(&format!("{part}.high"))), of(|b| b.high));
            assert_eq!(bits(col(&format!("{part}.low"))), of(|b| b.low));
            assert_eq!(bits(col(&format!("{part}.close"))), of(|b| b.close));
        }
        assert_eq!(bits(col("mark")), of(|b| b.low));
        assert_eq!(bits(col("move")), of(|b| b.close - b.open));
        assert_eq!(bits(col("bg")), of(|_| 1.0));
        assert!(col("high_br").iter().skip(4).step_by(5).all(|x| x.is_nan()));
        let slot: Vec<f64> = bars
            .iter()
            .map(|b| f64::from(u8::from(b.close < b.open)))
            .collect();
        assert_eq!(got.paints.len(), 7);
        for paint in &got.paints {
            assert_eq!(bits(paint), bits(&slot));
        }
        let tint: Vec<f64> = bars
            .iter()
            .map(|b| if b.close >= b.open { 1.0 } else { f64::NAN })
            .collect();
        assert_eq!(bits(col("tint")), bits(&tint));
        assert!(slot.contains(&0.0) && slot.contains(&1.0));
    }

    /// `Color::gradient` per bar: below the bottom, at it, midway, at the top and beyond it, as RGBA slots.
    #[test]
    fn gradient_serves_rgba_per_bar_and_passes_every_invariant() {
        // `ticks_then_close` among them: the RGBA columns too.
        assert_all_ok(&checked(GRADIENT));
        let bars = fixture();
        let lane = Lane::shared();
        let compiled = lane.compile(GRADIENT).unwrap();
        let m = &compiled.manifest;
        assert_eq!(
            m.slot_keys(),
            [("pos", true), ("move", true), ("under", true)]
        );
        let id = lane.instance(compiled.def, &Value::Null).unwrap();
        let got = lane.history(id, bars, &[], false).unwrap();
        lane.drop_instance(id);
        // Below the bottom, at it, midway, at the top, beyond it; the fill at alpha 0x33.
        let cycle = [
            0xff00_00ff_u32,
            0xff00_00ff,
            0xa900_55bf,
            0x0000_ff80,
            0x0000_ff80,
        ];
        let want = |alpha: Option<u32>| -> Vec<f64> {
            (0..bars.len())
                .map(|i| f64::from(alpha.map_or(cycle[i % 5], |a| cycle[i % 5] & !0xff | a)))
                .collect()
        };
        assert_eq!(got.paints, [want(None), want(None), want(Some(0x33))]);
    }

    #[test]
    fn macd_colors_is_macd_at_1_and_paints_by_momentum() {
        let bars = fixture();
        let macd = defs::by_name("macd").unwrap();
        let mut step = (macd.make)(&(macd.defaults)()).unwrap();
        let mut want = vec![Vec::new(); 3];
        for b in bars {
            step.next(b, b.close);
            for (col, &x) in want.iter_mut().zip(step.outputs()) {
                col.push(x);
            }
        }
        let lane = Lane::shared();
        let compiled = lane.compile(MACD_COLORS).unwrap();
        assert_eq!(compiled.manifest.paints(), [0]);
        let id = lane.instance(compiled.def, &Value::Null).unwrap();
        let got = lane.history(id, bars, &[], false).unwrap();
        lane.drop_instance(id);
        assert_eq!(got.values.len(), 3);
        for (k, name) in ["hist", "macd", "signal"].iter().enumerate() {
            assert_eq!(
                differ(&[(*name).into()], bars, &got.values[k..=k], &want[k..=k]),
                None
            );
        }
        // Within 1e-10 is equal; NaN is na, and an na prior bar is not rising.
        let hist = &got.values[0];
        let slots: Vec<f64> = (0..hist.len())
            .map(|i| {
                let v = hist[i];
                if v.is_nan() {
                    return f64::NAN;
                }
                let prev = i.checked_sub(1).map_or(f64::NAN, |j| hist[j]);
                let rising = prev < v && (prev - v).abs() > 1e-10;
                let above = v > 0.0 || v.abs() <= 1e-10;
                f64::from(if above { 0 } else { 2 } + u8::from(!rising))
            })
            .collect();
        assert_eq!(got.paints.len(), 1);
        assert_eq!(
            differ(
                &["hist:color".into()],
                bars,
                &got.paints,
                std::slice::from_ref(&slots)
            ),
            None
        );
        for slot in 0..4 {
            assert!(
                slots.contains(&f64::from(slot)),
                "slot {slot} never painted"
            );
        }
        assert_all_ok(&checked(MACD_COLORS));
    }

    #[test]
    fn zigzag_and_dashboard_pass_every_invariant_and_count_their_drawings() {
        let r = checked(ZIGZAG);
        assert_all_ok(&r);
        assert!(r.plots.is_empty());
        assert_eq!(r.drawings.tables, 0);
        assert!(r.drawings.lines >= 2, "{:?}", r.drawings);
        let r = checked(DASHBOARD);
        assert_all_ok(&r);
        assert_eq!(
            r.drawings,
            Drawn {
                tables: 1,
                ..Drawn::default()
            }
        );
        assert_eq!(checked(RSI).drawings, Drawn::default());
    }

    #[test]
    fn a_card_and_a_bars_panel_count_in_the_report() {
        let r = checked(&script(
            "",
            "S {}",
            "if ctx.index == 0 {
            let value = CardValue { label: \"A\".into(), value: 1.0, unit: Unit::Count, signed: false };
            out.card(Position::TopLeft, Some(Card { values: vec![value], ..Card::default() }));
            let category = |label: &str, value| BarsCategory { label: label.into(), value, ..BarsCategory::default() };
            let categories = vec![category(\"a\", 1.0), category(\"b\", 2.0)];
            out.bars_panel(Some(BarsPanel { caption: String::new(), unit: Unit::Count, signed: false, estimate: false, categories }));
        }",
        ));
        assert_eq!(r.fault, None);
        assert_eq!(
            r.drawings,
            Drawn {
                cards: 1,
                bar_categories: 2,
                ..Drawn::default()
            }
        );
    }

    #[test]
    fn the_drawings_probe_passes_every_invariant_and_counts_each_kind() {
        let r = checked(DRAWINGS_PROBE);
        assert_all_ok(&r);
        let d = r.drawings;
        assert_eq!(
            (d.lines, d.labels, d.boxes, d.tables),
            (2, 12, 1, 0),
            "{d:?}"
        );
        assert!(d.polylines >= 1, "{d:?}");
    }

    #[test]
    fn rsi_htf_is_the_builtin_on_the_hourly_groups() {
        let bars = fixture();
        // Hour groups by their own derivation: the bars sharing floor(time / 3600).
        let mut hours: Vec<(usize, Bar)> = Vec::new();
        for (i, b) in bars.iter().enumerate() {
            match hours.last_mut() {
                Some((last, h)) if h.time / 3600 == b.time / 3600 => {
                    *last = i;
                    h.close = b.close;
                }
                _ => hours.push((i, *b)),
            }
        }
        let closes: Vec<Bar> = hours.iter().map(|(_, h)| *h).collect();
        let rsi = built_in("rsi", &closes, |h| h.close);
        let want: Vec<f64> = (0..bars.len())
            .map(
                |i| match hours.iter().filter(|(last, _)| *last <= i).count() {
                    0 => f64::NAN,
                    closed => rsi[closed - 1],
                },
            )
            .collect();
        assert!(want.iter().any(|x| !x.is_nan()));
        let (got, _) = history_of(RSI_HTF);
        assert_close(&got[0], &want, "rsi_htf");
    }

    #[test]
    fn vwap_anchor_is_the_builtin_vwap() {
        let bars = fixture();
        let want = built_in("vwap", bars, |b| Source::Hlc3.of(b));
        assert!(want.iter().any(|x| !x.is_nan()));
        let (got, _) = history_of(VWAP_ANCHOR);
        assert_close(&got[0], &want, "vwap_anchor");
    }

    /// Anchor `time`: NaN before the first bar opening at or after `start`
    /// (UTC ms, `d.time`), then one cumulative VWAP from it; unset,
    /// the write's check runs clean with no period.
    #[test]
    fn anchored_vwap_starts_on_the_first_bar_at_its_time() {
        let bars = fixture();
        let lane = Lane::shared();
        let compiled = lane.compile(ANCHORED_VWAP).unwrap();
        let unset = compiled.manifest.params(&Value::Null).unwrap();
        let report = lane.check(compiled.def, &unset, &Value::Null);
        assert_eq!(report.fault, None);
        assert!(
            report.invariants.iter().all(|i| i.ok),
            "{:?}",
            report.invariants
        );
        let params = json!({"start": bars[40].time * 1000 + 1});
        let feeds = fixture_feeds(&compiled.manifest, &params, bars, bars.len()).unwrap();
        assert_eq!(feeds[0].iter().position(|&s| s == 1.0), Some(41));
        assert_eq!(feeds[0].iter().filter(|&&s| s == 1.0).count(), 1);
        let id = lane.instance(compiled.def, &params).unwrap();
        let got = lane.history(id, bars, &feeds, false).unwrap().values;
        lane.drop_instance(id);
        let (mut pv, mut v) = (0.0, 0.0);
        let want: Vec<f64> = (0..bars.len())
            .map(|i| {
                if i < 41 {
                    return f64::NAN;
                }
                pv += Source::Hlc3.of(&bars[i]) * bars[i].volume;
                v += bars[i].volume;
                pv / v
            })
            .collect();
        assert_close(&got[0], &want, "anchored_vwap");
    }

    #[test]
    fn fixture_feeds_follow_the_rule() {
        let bars = fixture();
        let n = bars.len();
        let lane = Lane::shared();
        let src = script(
            "v: Plot,",
            "let _ = d.anchor(\"a\", \"week\");\n        let _ = d.source(\"s\", \"hl2\");\n        let _ = d.bars(\"d\").interval(\"1h\").done();\n        S { v: d.plot(\"v\", Kind::Line) }",
            "out.set(self.v, 1.0);",
        );
        let m = lane.compile(&src).unwrap().manifest;
        let feeds = fixture_feeds(&m, &Value::Null, bars, n).unwrap();
        assert_eq!(feeds.len(), 2 + 1 + 15);
        // Inputs in order: a (starts, period_start), s, then d.
        let week = |d: f64| anchor::period_of(Period::Week, d).unwrap();
        for i in 0..n {
            let new = i == 0 || week(bars[i - 1].date) != week(bars[i].date);
            assert_eq!(feeds[0][i], f64::from(u8::from(new)), "starts {i}");
            assert_eq!(feeds[1][i], week(bars[i].date));
            assert_eq!(feeds[2][i], (bars[i].high + bars[i].low) / 2.0);
        }
        // The first hour closes at the bar before the hour changes, and not before.
        let end = (0..n)
            .find(|&i| bars[i + 1].time / 3600 != bars[0].time / 3600)
            .unwrap();
        let changed = &feeds[9];
        assert!(feeds[3][..end].iter().all(|x| x.is_nan()));
        assert!(changed[..end].iter().all(|&x| x == 0.0) && changed[end] == 1.0);
        let hour = &bars[..=end];
        let want = [
            bars[0].time as f64,
            bars[0].open,
            hour.iter().map(|b| b.high).fold(f64::MIN, f64::max),
            hour.iter().map(|b| b.low).fold(f64::MAX, f64::min),
            bars[end].close,
            hour.iter().map(|b| b.volume).sum(),
        ];
        for (k, w) in want.iter().enumerate() {
            assert_eq!(feeds[3 + k][end], *w, "column {k}");
            assert_eq!(feeds[3 + k][end + 1], *w, "held column {k}");
        }
        assert_eq!(changed[end + 1], 0.0);
        // A forming tail sees only the groups closed before it.
        let tail = fixture_feeds(&m, &Value::Null, bars, end).unwrap();
        assert!(tail[3][end].is_nan() && tail[9][end] == 0.0);
    }

    /// The fixture holds no events: a `data.events` entry's fields
    /// are NaN, it never `changed`, and every invariant holds.
    #[test]
    fn data_events_read_none_on_the_fixture() {
        let r = checked(&script(
            "e: Events,\n    eps: EventNumber,\n    a: Plot,\n    date: Plot,\n    c: Plot,",
            "let e = d.events(\"e\", Event::Earnings);\n        let eps = d.event_number(e, \"eps_actual\");\n        S { e, eps, a: d.plot(\"a\", Kind::Line), date: d.plot(\"d\", Kind::Line), c: d.plot(\"c\", Kind::Line) }",
            "out.set(self.a, ctx.event(self.eps));\n        out.set(self.date, ctx.event_date(self.e));\n        out.set(self.c, if ctx.event_changed(self.e) { 1.0 } else { 0.0 });",
        ));
        assert_all_ok(&r);
        let n = fixture().len();
        assert_eq!((r.plots[0].na, r.plots[1].na), (n, n));
        assert_eq!((r.plots[2].min, r.plots[2].max), (Some(0.0), Some(0.0)));
    }

    /// The fixture holds no product rows: a placed column reads NaN, the product never changes, it holds
    /// no rows, and every invariant holds.
    #[test]
    fn data_product_reads_none_on_the_fixture() {
        let lane = Lane::shared();
        let src = script(
            "p: Product,\n    value: NumberColumn,\n    a: Plot,\n    c: Plot,\n    n: Plot,",
            "let p = d.product(\"p\", \"toy.levels\").word(\"dte\", 30).done();\n        let value = d.number(p, \"value\");\n        S { p, value, a: d.plot(\"a\", Kind::Line), c: d.plot(\"c\", Kind::Line), n: d.plot(\"n\", Kind::Line) }",
            "out.set(self.a, ctx.number(self.value));\n        out.set(self.c, if ctx.product_changed(self.p) { 1.0 } else { 0.0 });\n        out.set(self.n, ctx.rows(self.p) as f64);",
        );
        let def = lane.compile(&src).unwrap().def;
        let r = lane.check(def, &Value::Null, &json!({ "p": [["value", "number"]] }));
        assert_all_ok(&r);
        assert_eq!(r.plots[0].na, fixture().len());
        for p in &r.plots[1..] {
            assert_eq!((p.min, p.max), (Some(0.0), Some(0.0)));
        }
    }

    /// Given the columns, each holds before a row: NaN for a number, none for any other.
    #[test]
    fn the_write_check_holds_a_products_columns_before_a_row() {
        let src = script(
            "x: NumberColumn,\n    b: BoolColumn,\n    xs: Plot,\n    bs: Plot,",
            "let p = d.product(\"p\", \"toy.levels\").done();\n        let (x, b) = (d.number(p, \"x\"), d.boolean(p, \"b\"));\n        S { x, b, xs: d.plot(\"x\", Kind::Line), bs: d.plot(\"b\", Kind::Line) }",
            "out.set(self.xs, if ctx.number(self.x).is_nan() { 1.0 } else { 0.0 });\n        out.set(self.bs, if ctx.none(self.b) { 1.0 } else { 0.0 });",
        );
        let columns = json!({ "p": [["x", "number"], ["b", "bool"]] });
        let lane = Lane::shared();
        let def = lane.compile(&src).unwrap().def;
        let r = lane.check(def, &Value::Null, &columns);
        assert_all_ok(&r);
        assert_eq!((r.plots[0].min, r.plots[0].max), (Some(1.0), Some(1.0)));
        assert_eq!((r.plots[1].min, r.plots[1].max), (Some(1.0), Some(1.0)));
    }

    /// A hand pool over 100 bars: every third bar holds rows `2i` and `2i + 1` of column `v`.
    fn pooled() -> (&'static [Bar], Vec<Vec<f64>>, Value) {
        let bars = &fixture()[..100];
        let rows = (0..bars.len())
            .map(|i| match i % 3 {
                0 => vec![2.0, 2.0, 0.0, (2 * i) as f64, (2 * i + 1) as f64],
                _ => vec![0.0, 0.0, 0.0],
            })
            .collect();
        (bars, rows, json!({ "p": [["v", "number"]] }))
    }

    /// Rows read through `check_over` reach the product's column, and a bar-local sum holds every invariant.
    #[test]
    fn check_over_serves_the_pool_to_a_script_that_reads_its_rows() {
        let src = script(
            "p: Product,\n    v: NumberColumn,\n    s: Plot,",
            "let p = d.product(\"p\", \"toy.levels\").done();\n        let v = d.number(p, \"v\");\n        S { p, v, s: d.plot(\"s\", Kind::Line) }",
            "let sum: f64 = (0..ctx.rows(self.p)).map(|i| ctx.number_at(self.v, i)).sum();\n        out.set(self.s, sum);",
        );
        let (bars, rows, columns) = pooled();
        let lane = Lane::shared();
        let def = lane.compile(&src).unwrap().def;
        let (r, batch) = lane.check_over(def, &Value::Null, &columns, bars, &rows);
        assert_all_ok(&r);
        let sums = &batch.unwrap().values[0];
        assert_eq!((sums[3], sums[4], sums[99]), (13.0, 0.0, 397.0));
        assert_eq!(r.plots[0].max, Some(397.0));
    }

    /// `ctx.at` and `asof` against the hour groups by their own derivation
    /// (`floor(time / 3600)`), `.forming` their bars' fold; 20m bars do not
    /// hold whole 15m ones.
    #[test]
    fn fixture_feeds_reach_back_turn_at_the_open_and_fold_the_forming_bar() {
        let bars = fixture();
        let n = bars.len();
        let src = script(
            "v: Plot,",
            "let _ = d.bars(\"d\").interval(\"1h\").depth(2).done();\n        let _ = d.bars(\"o\").interval(\"1h\").asof(Asof::Open).done();\n        let _ = d.bars(\"m\").interval(\"20m\").done();\n        S { v: d.plot(\"v\", Kind::Line) }",
            "out.set(self.v, 1.0);",
        );
        let m = Lane::shared().compile(&src).unwrap().manifest;
        let feeds = fixture_feeds(&m, &Value::Null, bars, n).unwrap();
        assert_eq!(feeds.len(), 21 + 15 + 15);
        let (d, o, twenty) = (&feeds[..21], &feeds[21..36], &feeds[36..]);
        let mut hours: Vec<(usize, usize)> = Vec::new();
        for (i, b) in bars.iter().enumerate() {
            match hours.last_mut() {
                Some((first, last)) if bars[*first].time / 3600 == b.time / 3600 => *last = i,
                _ => hours.push((i, i)),
            }
        }
        let time = |h: Option<usize>| h.map_or(f64::NAN, |h| bars[hours[h].0].time as f64);
        for i in 0..n {
            let closed = hours.iter().filter(|(_, last)| *last <= i).count();
            let opened = hours.iter().filter(|(_, last)| *last < i).count();
            assert!(same(d[0][i], time(closed.checked_sub(1))), "last {i}");
            assert!(same(d[7][i], time(closed.checked_sub(2))), "at(1) {i}");
            assert!(same(o[0][i], time(opened.checked_sub(1))), "asof open {i}");
            let completes = hours.iter().any(|(_, last)| *last == i);
            assert_eq!(!same(d[0][i], o[0][i]), completes, "differ {i}");
            let (first, _) = hours[opened];
            let held = &bars[first..=i];
            let fold = [
                bars[first].time as f64,
                bars[first].open,
                held.iter().map(|b| b.high).fold(f64::MIN, f64::max),
                held.iter().map(|b| b.low).fold(f64::MAX, f64::min),
                bars[i].close,
                held.iter().map(|b| b.volume).sum(),
            ];
            for (k, w) in fold.iter().enumerate() {
                assert!(same(d[13 + k][i], *w), "forming {k} at {i}");
                assert!(same(o[7 + k][i], *w), "asof open forming {k} at {i}");
            }
            assert_eq!((d[19][i], twenty[13][i]), (1.0, 0.0));
            assert!(twenty[7..13].iter().all(|c| c[i].is_nan()));
            assert!(d[20][i].is_nan() && o[14][i].is_nan() && twenty[14][i].is_nan());
        }
    }

    #[test]
    fn a_function_form_data_binds_per_params() {
        let src = script(
            "h: Series,\n    t: Plot,",
            "let _ = d.interval(\"tf\", \"1h\");\n        let h = d.bars(\"h\").interval_input(\"tf\").done();\n        S { h, t: d.plot(\"t\", Kind::Line) }",
            "out.set(self.t, ctx.last(self.h).time);",
        );
        let lane = Lane::shared();
        let compiled = lane.compile(&src).unwrap();
        let bars = |tf: &str| Data::Bars {
            interval: Some(tf.into()),
            symbol: None,
            depth: None,
            asof: None,
        };
        assert!(compiled.manifest.computed);
        assert_eq!(compiled.manifest.data, [("h".to_string(), bars("1h"))]);
        let two = lane.bound(compiled.def, &json!({ "tf": "2h" })).unwrap();
        assert_eq!(two.data, [("h".to_string(), bars("2h"))]);
        let r = lane.check(compiled.def, &json!({ "tf": "2h" }), &Value::Null);
        assert_all_ok(&r);
    }

    /// `h`, a `d.bars` entry of `spec` after the inputs `inputs` declare, never read.
    fn htf(inputs: &str, spec: &str) -> String {
        script(
            "v: Plot,",
            &format!(
                "{inputs}\n        let _ = d.bars(\"h\"){spec}.done();\n        S {{ v: d.plot(\"v\", Kind::Line) }}"
            ),
            "out.set(self.v, 1.0);",
        )
    }

    #[test]
    fn a_depth_past_500_is_refused_at_write() {
        let d = Lane::shared()
            .compile(&htf("", ".interval(\"1h\").depth(501)"))
            .unwrap_err();
        assert_eq!(d[0].message, "data h: depth 501: use 1 to 500");
    }

    #[test]
    fn fixture_feed_errors() {
        let lane = Lane::shared();
        let fault = |src: &str, params: Value| {
            let def = lane.compile(src).unwrap().def;
            lane.check(def, &params, &Value::Null).fault
        };
        let sourced = script(
            "src: Source,\n    v: Plot,",
            "let src = d.source(\"src\", \"close\");\n        S { src, v: d.plot(\"v\", Kind::Line) }",
            "out.set(self.v, ctx.source(self.src));",
        );
        assert_eq!(
            fault(&sourced, json!({ "src": { "binding": "b", "plot": "p" } })).as_deref(),
            Some("input src: the write check cannot read another indicator's plot")
        );
        assert_eq!(
            fault(&htf("", ".interval(\"7\")"), Value::Null).as_deref(),
            Some("data h: interval 7: not an interval word")
        );
        // One compile, its interval bound per case.
        let by_input = htf(
            "let _ = d.interval(\"tf\", \"1h\");",
            ".interval_input(\"tf\")",
        );
        let at = |tf: &str| fault(&by_input, json!({ "tf": tf }));
        assert_eq!(
            at("7m").as_deref(),
            Some("data h: interval 7m: does not nest in the fixture's 15m")
        );
        assert_eq!(
            at("2D").as_deref(),
            Some("data h: interval 2D: only D, W, M, Y and intraday intervals are fed")
        );
        for ok in ["1m", "5m", "15m", "2h", "D", "W", "M", "Y"] {
            assert_eq!(at(ok), None, "{ok}");
        }
    }

    #[test]
    fn a_long_log_on_every_bar_writes_clean_with_its_logs() {
        let r = checked(&script(
            "out: Plot,\n    line: String,",
            "S { out: d.plot(\"out\", Kind::Line), line: \"x\".repeat(1000) }",
            "out.log(&self.line);\n        out.set(self.out, bar.close);",
        ));
        assert_all_ok(&r);
        assert_eq!(r.logs.len(), 200);
        assert!(r.logs.iter().all(|l| l.len() == 1000));
    }

    #[test]
    fn a_wasm_script_is_checked_with_declared_by_check_and_check_over() {
        let lane = Lane::shared();
        let def = lane.compile(RSI).unwrap().def;
        let r = lane.check(def, &Value::Null, &Value::Null);
        assert_all_ok(&r);
        assert_eq!(r.plots[0].name, "rsi");
        assert!(r.plots[0].last.is_some());
        let bars = fixture();
        let rows = vec![Vec::new(); bars.len()];
        let (over, batch) = lane.check_over(def, &Value::Null, &Value::Null, bars, &rows);
        assert_all_ok(&over);
        assert_eq!(over.plots[0].last, r.plots[0].last);
        assert_eq!(batch.unwrap().values[0].len(), bars.len());
    }

    /// Every input of a Rust script is read where it is declared (decision 15): `declared` names the
    /// unwritten plots alone.
    #[test]
    fn declared_names_each_unread_input_and_unwritten_plot() {
        let src = script(
            "length: i64,\n    out: Plot,\n    idle: Plot,\n    still: Plot,",
            "let length = d.int(\"length\", 3);\n        let _ = d.float(\"unread\", 1.0);\n        S { length, out: d.plot(\"out\", Kind::Line), idle: d.plot(\"idle\", Kind::Line), still: d.plot(\"still\", Kind::Line) }",
            "out.set(self.out, bar.close * self.length as f64);",
        );
        let r = checked(&src);
        assert_eq!(r.fault, None);
        let d = invariant(&r, "declared");
        assert!(!d.ok);
        assert_eq!(d.detail.as_deref(), Some("plot idle, still never written"));
    }

    /// A scratch of `source` written and checked under `params` as `indicators/write` does: the report's
    /// fault.
    fn written(source: &str, params: &Value) -> Option<String> {
        let lane = Lane::shared();
        let def = lane.scratch(source).unwrap().def;
        let r = lane.check(def, params, &Value::Null);
        lane.drop_def(def);
        r.fault
    }

    /// A loop in the declaration read at the write, in the one a bind reruns and in `new` at setup each
    /// run out a step's fuel; one in `next` runs out the fixture's.
    #[test]
    fn a_loop_in_declare_new_or_next_is_refused_at_the_write_with_its_calls_budget() {
        let step = "ran past its budget (134,000,000 fuel on one bar)";
        let always = script("v: Plot,", "loop {}", "out.set(self.v, 1.0);");
        let d = Lane::shared().scratch(&always).expect_err("the loop");
        assert_eq!((d.len(), d[0].line, d[0].message.as_str()), (1, 0, step));
        let declare = script(
            "v: Plot,",
            "let n = d.int(\"n\", 0);\n        let _ = d.interval(\"tf\", \"1h\");\n        let _ = d.bars(\"h\").interval_input(\"tf\").done();\n        if n == 1 {\n            loop {}\n        }\n        S { v: d.plot(\"v\", Kind::Line) }",
            "out.set(self.v, 1.0);",
        );
        let new = script(
            "v: Plot,",
            "let n = d.int(\"n\", 0);\n        if n == 1 {\n            loop {}\n        }\n        S { v: d.plot(\"v\", Kind::Line) }",
            "out.set(self.v, 1.0);",
        );
        let next = script("v: Plot,", "S { v: d.plot(\"v\", Kind::Line) }", "loop {}");
        let n = json!({ "n": 1 });
        for (what, source, params, sentence) in [
            ("declare", &declare, &n, step),
            ("new", &new, &n, step),
            (
                "next",
                &next,
                &Value::Null,
                "ran past its budget (25,000 fuel a bar over 1,024 bars)",
            ),
        ] {
            let fault = written(source, params).unwrap_or_default();
            assert!(fault.starts_with(sentence), "{what}: {fault}");
        }
        // Unbound, the declaration and `new` run clean.
        assert_eq!(written(&declare, &Value::Null), None);
        assert_eq!(written(&new, &Value::Null), None);
    }

    /// A script whose every bar loops `per_bar` times.
    fn looping(per_bar: u32) -> String {
        script(
            "out: Plot,",
            "S { out: d.plot(\"out\", Kind::Line) }",
            &format!(
                "let mut acc = 0.0;\n        for i in 0..{per_bar} {{\n            acc += bar.close * f64::from(i);\n        }}\n        out.set(self.out, acc);"
            ),
        )
    }

    /// A history at run has a step's fuel and its bars'; the write check's, its bars' alone.
    #[test]
    fn the_write_check_gives_a_wasm_history_its_bars_fuel_alone() {
        let lane = Lane::shared();
        let def = lane.compile(&looping(10_000)).unwrap().def;
        let bars = fixture();
        let id = lane.instance(def, &Value::Null).unwrap();
        let free = lane.history(id, bars, &[], false);
        lane.drop_instance(id);
        assert!(free.is_ok(), "a history's own fuel holds it: {free:?}");
        let r = lane.check(def, &Value::Null, &Value::Null);
        let fault = r.fault.expect("the check's fuel stops it");
        assert!(
            fault.starts_with("ran past its budget (25,000 fuel a bar over 1,024 bars) at ")
                && fault.ends_with("Z. Heavier per-bar work is a Python plugin with a layer"),
            "{fault}"
        );
        let light = lane.compile(&looping(100)).unwrap().def;
        assert_all_ok(&lane.check(light, &Value::Null, &Value::Null));
    }

    /// The check's fuel is the whole fixture's from its first bar, however the history is chunked.
    #[test]
    fn the_write_check_passes_work_front_loaded_under_its_fixtures_fuel() {
        let lane = Lane::shared();
        let source = script(
            "out: Plot,",
            "S { out: d.plot(\"out\", Kind::Line) }",
            "let mut x = bar.close;\n        if ctx.first {\n            for _ in 0..1_600_000u32 {\n                x = x * 0.999_999 + 1.0;\n            }\n        }\n        out.set(self.out, x);",
        );
        let def = lane.compile(&source).unwrap().def;
        assert_all_ok(&lane.check(def, &Value::Null, &Value::Null));
    }
}
