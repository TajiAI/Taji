//! What `indicators/write` reports before a chart draws a script: one history
//! over a fixed fixture, the model's invariants against it, and the author's tests.

use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use serde::Serialize;
use serde_json::{Value, json};
use taji_indicators::anchor::{self, Period};
use taji_indicators::defs::Source;
use taji_indicators::manifest::{Anchoring, Asof, Data, Feed, Manifest, bars_row, fold};
use taji_indicators::stream::{Bar, synthetic_15m};
use taji_types::ohlcv::Timeframe;

use crate::lane::{HISTORY, InstanceId, NO_DRAWINGS, TICK, layout, utc, with_data};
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
    /// The author's tests.
    pub tests: Vec<TestResult>,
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
            tests: Vec::new(),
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
    /// Which invariant: `determinism`, `prefix` or `ticks_then_close`.
    pub name: &'static str,
    /// Whether the run held it.
    pub ok: bool,
    /// Why it failed.
    pub detail: Option<String>,
}

#[derive(Clone, Debug, Serialize, schemars::JsonSchema)]
pub struct TestResult {
    /// The test's name; `compile` when the author's suite failed to compile.
    pub name: String,
    /// Whether the test passed.
    pub ok: bool,
    /// Why it failed.
    pub message: Option<String>,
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
                        "input {n}: a test cannot read another indicator's plot"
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

fn same(a: f64, b: f64) -> bool {
    a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan())
}

/// The values, then the slots, and the final drawings: what the invariants compare.
fn flat(b: Batch) -> (Vec<Vec<f64>>, String) {
    (b.values.into_iter().chain(b.paints).collect(), b.drawings)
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
        let cols = self.history(id, o.bars, &feeds_of(o.rows, o.width), false);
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
        let mut cols = self.history(id, &o.bars[..n - TICKED], &head, false)?;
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
            let mut batch = self.history(id, &o.bars[..half], &head, false)?;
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

    /// The write check: the fixed fixture, then the author's `test`; `columns` is
    /// [`Lane::columns`]'s argument, held by the fixture's and the tests' every run.
    pub fn check(&self, def: DefId, params: &Value, columns: &Value, test: Option<&str>) -> Report {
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
        let (mut report, _) = self.over(&manifest, def, params, columns, bars, &rows);
        if report.fault.is_some() {
            return report;
        }
        if let Some(source) = test {
            // The loaded suite is the definition's, and a source compiles to one
            // definition: two checks at once would run each other's tests.
            static SUITE: Mutex<()> = Mutex::new(());
            let _held = SUITE
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let feeds_for = Box::new(move |params: &Value, data: Option<&str>| {
                let m = match data {
                    Some(data) => with_data(&manifest, data)?,
                    None => manifest.clone(),
                };
                Ok((layout(&m), fixture_feeds(&m, params, bars, n)?))
            });
            report.tests = match self.suite(def, source, columns, bars, feeds_for) {
                Err(message) => vec![TestResult {
                    name: "compile".into(),
                    ok: false,
                    message: Some(message),
                }],
                Ok(names) => names
                    .into_iter()
                    .map(|name| {
                        let r = self.call(HISTORY, def, "test", vec![json!(name)]);
                        TestResult {
                            name,
                            ok: r.is_ok(),
                            message: r.err().map(|f| f.message),
                        }
                    })
                    .collect(),
            };
        }
        report
    }

    /// The write check's report without the author's tests, over `bars` whose feed rows are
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
        let full = self.history(id, bars, &feeds_of(rows, o.width), false);
        report.ms = start.elapsed().as_secs_f64() * 1e3;
        let names: Vec<String> = self
            .call(TICK, def, "outs", vec![json!(id.local)])
            .ok()
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default();
        report.logs = self
            .call(TICK, def, "logs", vec![json!(id.local)])
            .ok()
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default();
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
        let outputs: Vec<_> = manifest.outputs().map(|(n, _)| n).collect();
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
        let ran = full.clone();
        let full = flat(full);
        let half = n / 2;
        let head: Vec<Vec<f64>> = full.0.iter().map(|c| c[..half].to_vec()).collect();
        let head = (head, full.1.clone());
        let runs = [
            ("determinism", self.fresh_history(&o), &full),
            ("prefix", self.prefixed(&o, half, &full.1), &head),
            ("ticks_then_close", self.ticked(&o), &full),
        ];
        report.invariants = runs
            .into_iter()
            .map(|(name, got, want)| {
                let detail = match got.map(flat) {
                    Ok((got, drawn)) => differ(&columns, bars, &got, &want.0).or_else(|| {
                        (drawn != want.1).then(|| {
                            format!("final drawings {} vs {}", short(&drawn), short(&want.1))
                        })
                    }),
                    Err(f) => Some(f.to_string()),
                };
                Invariant {
                    name,
                    ok: detail.is_none(),
                    detail,
                }
            })
            .collect();
        (report, Some(ran))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::lane::tests::script_with;
    use taji_indicators::defs::{self, Between};

    const RSI: &str = include_str!("../examples/rsi.ts");
    const MA_SRC: &str = include_str!("../examples/ma_src.ts");
    const RSI_HTF: &str = include_str!("../examples/rsi_htf.ts");
    const VWAP_ANCHOR: &str = include_str!("../examples/vwap_anchor.ts");
    const ANCHORED_VWAP: &str = include_str!("../examples/anchored_vwap.ts");
    const MACD_COLORS: &str = include_str!("../examples/macd_colors.ts");
    const ZIGZAG: &str = include_str!("../examples/zigzag.ts");
    const DASHBOARD: &str = include_str!("../examples/dashboard.ts");
    const EVERY_KIND: &str = include_str!("../examples/every_kind.ts");
    const DRAWINGS_PROBE: &str = include_str!("../examples/drawings_probe.ts");
    const GRADIENT: &str = include_str!("../examples/gradient.ts");
    const CVD: &str = include_str!("../examples/cvd.ts");

    fn checked(source: &str, test: Option<&str>) -> Report {
        let lane = Lane::shared();
        let def = lane.compile("c.ts", source).unwrap().def;
        lane.check(def, &Value::Null, &Value::Null, test)
    }

    fn invariant<'r>(r: &'r Report, name: &str) -> &'r Invariant {
        r.invariants.iter().find(|i| i.name == name).unwrap()
    }

    #[test]
    fn rsi_passes_every_invariant() {
        let r = checked(RSI, None);
        assert_eq!(r.fault, None);
        assert_eq!(r.bars, fixture().len());
        assert_eq!(r.invariants.len(), 3);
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
    fn module_state_fails_its_invariant() {
        let counter = "import { indicator, plot } from \"@taji/indicators\";\n\
let n = 0;\n\
export default indicator({ name: \"n\", pane: \"own\", plots: { n: plot.line() }, setup: () => ({}),\n\
  next(bar, s, { log }) { n += 1; log(`n ${n}`); return { n }; } });\n";
        let r = checked(counter, None);
        let d = invariant(&r, "determinism");
        assert!(!d.ok);
        let detail = d.detail.as_deref().unwrap();
        assert_eq!(
            detail,
            format!("row {}: n 1025 vs 1", utc(fixture()[0].time))
        );
        assert_eq!(r.logs.len(), 200);
        assert_eq!(r.logs.last().unwrap(), "n 1024");

        let carried = "import { indicator, plot } from \"@taji/indicators\";\n\
let prev = NaN;\n\
export default indicator({ name: \"p\", pane: \"own\", plots: { d: plot.line() }, setup: () => { prev = NaN; return {}; },\n\
  next(bar) { const d = bar.close - prev; prev = bar.close; return { d }; } });\n";
        let r = checked(carried, None);
        assert!(invariant(&r, "determinism").ok, "{:?}", r.invariants);
        assert!(invariant(&r, "prefix").ok, "{:?}", r.invariants);
        let t = invariant(&r, "ticks_then_close");
        assert!(!t.ok);
        assert!(t.detail.as_deref().unwrap().contains(": d "), "{t:?}");
    }

    #[test]
    fn a_fault_is_the_whole_report() {
        let src = "import { indicator, plot } from \"@taji/indicators\";\n\
export default indicator({ name: \"t\", pane: \"own\", plots: { v: plot.line() }, setup: () => ({}),\n\
  next(bar) { if (bar.time > 1705680000) throw new Error(\"late\"); return { v: 1 }; } });\n";
        let r = checked(src, Some("export default { a() {} };"));
        assert!(
            r.fault.as_deref().unwrap().starts_with("threw at "),
            "{r:?}"
        );
        assert!(r.plots.is_empty() && r.invariants.is_empty() && r.tests.is_empty());
    }

    #[test]
    fn tests_pass_fail_and_refuse_to_compile() {
        let tests = "import { ta } from \"@taji/indicators\";\n\
export default {\n\
  saturates(t) {\n\
    const r = t.run({}, [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16]);\n\
    t.assert(r.time.length === 16 && r.time[1] - r.time[0] === 900, \"900 s apart\");\n\
    t.near(r.rsi[15], 100, 1e-9, \"rising closes\");\n\
  },\n\
  longer(t) {\n\
    const a = t.run(), b = t.run({ length: 30 });\n\
    t.assert(a.rsi.filter(Number.isNaN).length < b.rsi.filter(Number.isNaN).length, \"more na\");\n\
  },\n\
  wrong(t) { t.near(t.run().rsi[20], -1, 0.5, \"rsi at 20\"); },\n\
  spins() { while (true) {} },\n\
};\n";
        let r = checked(RSI, Some(tests));
        let by: Vec<(&str, bool)> = r.tests.iter().map(|t| (t.name.as_str(), t.ok)).collect();
        assert_eq!(
            by,
            [
                ("saturates", true),
                ("longer", true),
                ("wrong", false),
                ("spins", false)
            ],
            "{:?}",
            r.tests
        );
        assert!(
            r.tests[2]
                .message
                .as_deref()
                .unwrap()
                .contains("rsi at 20: "),
            "{:?}",
            r.tests[2]
        );
        assert_eq!(r.tests[3].message.as_deref(), Some("ran past 1000 ms"));

        let r = checked(RSI, Some("export default { a(t) { t.assert(true, \"\") ;"));
        assert_eq!(r.tests.len(), 1);
        assert_eq!(
            (r.tests[0].name.as_str(), r.tests[0].ok),
            ("compile", false)
        );

        let r = checked(
            RSI,
            Some("import fs from \"node:fs\";\nexport default {};\n"),
        );
        assert_eq!(
            r.tests[0].message.as_deref(),
            Some("import: only @taji/indicators")
        );
    }

    #[test]
    fn checks_at_once_run_their_own_tests() {
        let runs: Vec<_> = ["a", "b"]
            .map(|name| {
                std::thread::spawn(move || {
                    let test =
                        format!("export default {{ {name}(t) {{ t.assert(true, \"\"); }} }};");
                    for _ in 0..20 {
                        let r = checked(RSI, Some(&test));
                        let names: Vec<&str> = r.tests.iter().map(|t| t.name.as_str()).collect();
                        assert_eq!(names, [name]);
                        assert!(r.tests[0].ok, "{:?}", r.tests);
                    }
                })
            })
            .into();
        for run in runs {
            run.join().unwrap();
        }
    }

    #[test]
    fn a_stored_last_passes_ticks_then_close() {
        let lane = Lane::shared();
        let bars = fixture();
        let feeds = crate::lane::tests::hourly(bars.len());
        let rows: Vec<Vec<f64>> = (0..bars.len())
            .map(|i| feeds.iter().map(|c| c[i]).collect())
            .collect();
        let def = lane
            .compile("prev.ts", crate::lane::tests::PREV)
            .unwrap()
            .def;
        let o = Over {
            def,
            params: &Value::Null,
            columns: &Value::Null,
            bars,
            rows: &rows,
            width: feeds.len(),
        };
        let full = lane.fresh_history(&o).unwrap().values;
        let ticked = lane.ticked(&o).unwrap().values;
        assert!(full[0].iter().any(|x| !x.is_nan()));
        assert_eq!(differ(&["v".into()], bars, &ticked, &full), None);
    }

    fn assert_all_ok(r: &Report) {
        assert_eq!(r.fault, None);
        assert_eq!(r.invariants.len(), 3);
        assert!(r.invariants.iter().all(|i| i.ok), "{:?}", r.invariants);
    }

    #[test]
    fn the_fed_examples_pass_every_invariant() {
        for source in [MA_SRC, RSI_HTF, VWAP_ANCHOR, CVD] {
            assert_all_ok(&checked(source, None));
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
        let compiled = lane.compile("h.ts", source).unwrap();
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
        let compiled = lane.compile("every_kind.ts", EVERY_KIND).unwrap();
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

    /// `color.from_gradient`: alpha and premultiplied channels
    /// interpolated and floored, the end colours at and outside the limits; an na colour reads
    /// 0 0 0 100, an na bottom keeps the top's channels, an na bound is na.
    #[test]
    fn from_gradient_is_p3s_at_the_ends_midway_and_clamped_and_serves_rgba_per_bar() {
        let test = "import { color } from \"@taji/indicators\";\n\
const g = (v, lo = 0) => color.from_gradient(v, lo, 2, color.rgb(255, 0, 0), color.new(\"#0000ff\", 50));\n\
const rgbt = (c) => [color.r(c), color.g(c), color.b(c), color.t(c)].join(\" \");\n\
export default {\n\
  gradient(t) {\n\
    for (const [v, want] of [[-5, \"255 0 0 0\"], [0, \"255 0 0 0\"], [1, \"169 0 85 25\"], [2, \"0 0 255 50\"], [9, \"0 0 255 50\"]])\n\
      t.assert(rgbt(g(v)) === want, `${v}: ${rgbt(g(v))} vs ${want}`);\n\
    t.assert(g(1) === \"#a90055bf\" && g(0) === \"#ff0000\", \"words\");\n\
    t.assert(g(NaN) === null && g(1, NaN) === null && rgbt(null) === \"0 0 0 100\", \"na\");\n\
    const nb = (v) => color.from_gradient(v, 0, 2, null, \"#4caf50\");\n\
    t.assert(nb(0) === null && rgbt(nb(1)) === \"76 175 80 50\" && nb(2) === \"#4caf50\", `na bottom: ${rgbt(nb(1))}`);\n\
    t.assert(color.t(color.new(\"#2962ff\", 50)) === 50 && color.t(color.new(\"#2962ff\", 37)) === 37, \"t reads back\");\n\
  },\n\
};\n";
        let r = checked(GRADIENT, Some(test));
        // `ticks_then_close` among them: the RGBA columns too.
        assert_all_ok(&r);
        assert_eq!(r.tests.len(), 1);
        assert!(r.tests[0].ok, "{:?}", r.tests);

        let bars = fixture();
        let lane = Lane::shared();
        let compiled = lane.compile("gradient.ts", GRADIENT).unwrap();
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

    /// A flat range is `0,0,0,100` for every value and colour,
    /// a real transparent black word, not na; the controls are `color.red` and a gradient over 4..6.
    #[test]
    fn a_flat_gradient_is_clear_black_for_every_value() {
        let test = "import { color } from \"@taji/indicators\";\n\
const red = \"#f23645\", green = \"#4caf50\";\n\
const rgbt = (c) => [color.r(c), color.g(c), color.b(c), color.t(c)].join(\",\");\n\
export default {\n\
  flat(t) {\n\
    const rows = [\n\
      [color.from_gradient(4, 5, 5, red, green), \"0,0,0,100\"],\n\
      [color.from_gradient(5, 5, 5, red, green), \"0,0,0,100\"],\n\
      [color.from_gradient(6, 5, 5, red, green), \"0,0,0,100\"],\n\
      [color.from_gradient(5, 5, 5, null, green), \"0,0,0,100\"],\n\
      [red, \"242,54,69,0\"],\n\
      [color.from_gradient(5, 4, 6, red, green), \"159,114,74,0\"],\n\
    ];\n\
    for (const [c, want] of rows) t.assert(rgbt(c) === want, `${rgbt(c)} vs ${want}`);\n\
    t.assert(color.from_gradient(5, 5, 5, red, green) === \"#00000000\" && color.from_gradient(NaN, 5, 5, red, green) === null, \"word\");\n\
  },\n\
};\n";
        let r = checked(GRADIENT, Some(test));
        assert_eq!(r.tests.len(), 1);
        assert!(r.tests[0].ok, "{:?}", r.tests);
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
        let compiled = lane.compile("macd_colors.ts", MACD_COLORS).unwrap();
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
        assert_all_ok(&checked(MACD_COLORS, None));
    }

    #[test]
    fn zigzag_and_dashboard_pass_every_invariant_and_count_their_drawings() {
        let r = checked(ZIGZAG, None);
        assert_all_ok(&r);
        assert!(r.plots.is_empty());
        assert_eq!(r.drawings.tables, 0);
        assert!(r.drawings.lines >= 2, "{:?}", r.drawings);
        let r = checked(DASHBOARD, None);
        assert_all_ok(&r);
        assert_eq!(
            r.drawings,
            Drawn {
                tables: 1,
                ..Drawn::default()
            }
        );
        assert_eq!(checked(RSI, None).drawings, Drawn::default());
    }

    #[test]
    fn a_card_and_a_bars_panel_count_in_the_report() {
        let src = "import { bars, card, indicator } from \"@taji/indicators\";\n\
export default indicator({ name: \"cb\", pane: \"own\", setup: () => ({}),\n\
  next(bar, s, { ctx }) { if (ctx.index === 0) {\n\
    card(\"top_left\", { values: [{ label: \"A\", value: 1, unit: \"count\" }] });\n\
    bars({ unit: \"count\", categories: [{ label: \"a\", value: 1 }, { label: \"b\", value: 2 }] }); }\n\
    return {}; } });\n";
        let r = checked(src, None);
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
        let r = checked(DRAWINGS_PROBE, None);
        assert_all_ok(&r);
        let d = r.drawings;
        assert_eq!(
            (d.lines, d.labels, d.boxes, d.tables),
            (2, 12, 1, 0),
            "{d:?}"
        );
        assert!(d.polylines >= 1, "{d:?}");
    }

    /// Module state that moves a line only on a later run fails each run's drawings.
    #[test]
    fn the_invariants_compare_the_final_drawings() {
        let src = "import { indicator, line } from \"@taji/indicators\";\n\
let runs = 0;\n\
export default indicator({ name: \"m\", pane: \"price\", setup: () => { runs += 1; return {}; },\n\
  next(bar, s, { ctx }) { if (ctx.index === 0) line.new({ x1: bar.time, y1: runs, x2: bar.time, y2: 0, xloc: \"bar_time\" }); } });\n";
        let r = checked(src, None);
        for name in ["determinism", "prefix", "ticks_then_close"] {
            let i = invariant(&r, name);
            assert!(!i.ok, "{name}");
            assert!(
                i.detail.as_deref().unwrap().starts_with("final drawings "),
                "{i:?}"
            );
        }
    }

    #[test]
    fn the_invariants_compare_slots() {
        let src = script_with(
            "",
            "",
            "v: plot.columns({ colors: [\"#ffffff\", \"#000000\"] })",
            "{}",
            "const g = globalThis as any; g.n = (g.n ?? 0) + 1; return { v: 1, colors: { v: g.n } };",
        );
        let r = checked(&src, None);
        let d = invariant(&r, "determinism");
        assert!(!d.ok);
        assert!(d.detail.as_deref().unwrap().contains(": v:color "), "{d:?}");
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
    /// (UTC ms, `input.time`), then one cumulative VWAP from it; unset,
    /// the write's check runs clean with no period.
    #[test]
    fn anchored_vwap_starts_on_the_first_bar_at_its_time() {
        let bars = fixture();
        let lane = Lane::shared();
        let compiled = lane.compile("anchored_vwap.ts", ANCHORED_VWAP).unwrap();
        let unset = compiled.manifest.params(&Value::Null).unwrap();
        let report = lane.check(compiled.def, &unset, &Value::Null, None);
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
        let both = "a: input.anchor(\"week\"), s: input.source(\"hl2\")";
        let src = script_with(
            both,
            "d: data.bars({ interval: \"1h\" })",
            "v: plot.line()",
            "{}",
            "return { v: 1 };",
        );
        let m = lane.compile("f.ts", &src).unwrap().manifest;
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

    /// The fixture holds no events: a `data.events` entry's `.last` fields
    /// are NaN, it never `changed`, and every invariant holds.
    #[test]
    fn data_events_read_none_on_the_fixture() {
        let src = script_with(
            "",
            "e: data.events(\"earnings\")",
            "a: plot.line(), d: plot.line(), c: plot.line()",
            "{}",
            "return { a: data.e.last.eps_actual, d: data.e.last.date, c: data.e.changed ? 1 : 0 };",
        );
        let r = checked(&src, None);
        assert_eq!(r.fault, None);
        assert!(r.invariants.iter().all(|i| i.ok), "{:?}", r.invariants);
        let n = fixture().len();
        assert_eq!((r.plots[0].na, r.plots[1].na), (n, n));
        assert_eq!((r.plots[2].min, r.plots[2].max), (Some(0.0), Some(0.0)));
    }

    /// The fixture holds no product rows: `.last` holds no column, it never
    /// `changed`, `.rows` is empty, and every invariant holds.
    #[test]
    fn data_product_reads_none_on_the_fixture() {
        let src = script_with(
            "",
            "p: data.product(\"toy.levels\", { dte: 30 })",
            "a: plot.line(), c: plot.line(), n: plot.line()",
            "{}",
            "return { a: data.p.last.value, c: data.p.changed ? 1 : 0, n: data.p.rows.length };",
        );
        let r = checked(&src, None);
        assert_eq!(r.fault, None);
        assert!(r.invariants.iter().all(|i| i.ok), "{:?}", r.invariants);
        assert_eq!(r.plots[0].na, fixture().len());
        for p in &r.plots[1..] {
            assert_eq!((p.min, p.max), (Some(0.0), Some(0.0)));
        }
    }

    /// Given the columns, `.last` holds each before a row, in the fixture's run and a test's `t.run`:
    /// NaN for a number, null for any other.
    #[test]
    fn the_write_check_holds_a_products_columns_before_a_row() {
        let src = script_with(
            "",
            "p: data.product(\"toy.levels\")",
            "x: plot.line(), b: plot.line()",
            "{}",
            "const l = data.p.last; return { x: Number.isNaN(l.x) ? 1 : 0, b: l.b === null ? 1 : 0 };",
        );
        let tests = "export default {\n\
  held(t) {\n\
    const r = t.run();\n\
    t.assert(r.x.every((v) => v === 1) && r.b.every((v) => v === 1), \"a column was not NaN or null\");\n\
  },\n\
};\n";
        let columns = json!({ "p": [["x", "number"], ["b", "bool"]] });
        let lane = Lane::shared();
        let def = lane.compile("held.ts", &src).unwrap().def;
        let r = lane.check(def, &Value::Null, &columns, Some(tests));
        assert_all_ok(&r);
        assert_eq!((r.plots[0].min, r.plots[0].max), (Some(1.0), Some(1.0)));
        assert_eq!((r.plots[1].min, r.plots[1].max), (Some(1.0), Some(1.0)));
        assert!(r.tests[0].ok, "{:?}", r.tests);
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

    /// Rows read through `check_over` reach `data.p.rows`, and a bar-local sum holds every invariant.
    #[test]
    fn check_over_serves_the_pool_to_a_script_that_reads_its_rows() {
        let src = script_with(
            "",
            "p: data.product(\"toy.levels\")",
            "s: plot.line()",
            "{}",
            "let sum = 0; for (const r of data.p.rows) sum += r.v; return { s: sum };",
        );
        let (bars, rows, columns) = pooled();
        let lane = Lane::shared();
        let def = lane.compile("pool.ts", &src).unwrap().def;
        let (r, batch) = lane.check_over(def, &Value::Null, &columns, bars, &rows);
        assert_all_ok(&r);
        let sums = &batch.unwrap().values[0];
        assert_eq!((sums[3], sums[4], sums[99]), (13.0, 0.0, 397.0));
        assert_eq!(r.plots[0].max, Some(397.0));
    }

    /// A sum in a closure variable counts each tick's rows again: only `ticks_then_close` sees it.
    #[test]
    fn check_over_fails_ticks_then_close_for_a_sum_kept_in_a_closure() {
        let src = script_with(
            "",
            "p: data.product(\"toy.levels\")",
            "s: plot.line()",
            "total = 0, {}",
            "for (const r of data.p.rows) total += r.v; return { s: total };",
        )
        .replace("export default", "let total = 0;\nexport default");
        let (bars, rows, columns) = pooled();
        let lane = Lane::shared();
        let def = lane.compile("closure.ts", &src).unwrap().def;
        let (r, _) = lane.check_over(def, &Value::Null, &columns, bars, &rows);
        assert_eq!(r.fault, None);
        assert!(invariant(&r, "determinism").ok, "{:?}", r.invariants);
        assert!(invariant(&r, "prefix").ok, "{:?}", r.invariants);
        let t = invariant(&r, "ticks_then_close");
        assert!(!t.ok);
        assert!(t.detail.as_deref().unwrap().contains(": s "), "{t:?}");
    }

    /// `.at(k)` and `asof` against the hour groups by their own derivation
    /// (`floor(time / 3600)`), `.forming` their bars' fold; 20m bars do not
    /// hold whole 15m ones.
    #[test]
    fn fixture_feeds_reach_back_turn_at_the_open_and_fold_the_forming_bar() {
        let bars = fixture();
        let n = bars.len();
        let src = script_with(
            "",
            "d: data.bars({ interval: \"1h\", depth: 2 }), o: data.bars({ interval: \"1h\", asof: \"open\" }), m: data.bars({ interval: \"20m\" })",
            "v: plot.line()",
            "{}",
            "return { v: 1 };",
        );
        let m = Lane::shared().compile("r.ts", &src).unwrap().manifest;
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

    const BY_INPUT: &str = "import { data, indicator, input, plot } from \"@taji/indicators\";\n\
export default indicator({ name: \"by\", pane: \"own\", inputs: { tf: input.interval(\"1h\"), depth: input.int(1) },\n\
  data: ({ inputs }) => ({ h: data.bars({ interval: inputs.tf, depth: inputs.depth }) }),\n\
  plots: { t: plot.line() }, setup: () => ({}),\n\
  next(bar, s, { data }) { return { t: data.h.at(0).time }; } });\n";

    #[test]
    fn a_function_form_data_binds_per_params() {
        let lane = Lane::shared();
        let compiled = lane.compile("by.ts", BY_INPUT).unwrap();
        let bars = |tf: &str, depth: Option<u16>| Data::Bars {
            interval: Some(tf.into()),
            symbol: None,
            depth,
            asof: None,
        };
        assert!(compiled.manifest.computed);
        assert_eq!(
            compiled.manifest.data,
            [("h".to_string(), bars("1h", Some(1)))]
        );
        let two = lane
            .bound(compiled.def, &json!({ "tf": "2h", "depth": 3 }))
            .unwrap();
        assert_eq!(two.data, [("h".to_string(), bars("2h", Some(3)))]);
        assert_eq!(
            lane.bound(compiled.def, &json!({ "depth": 501 }))
                .unwrap_err()
                .message,
            "data h: depth 501 outside 1..500"
        );
        let r = lane.check(
            compiled.def,
            &json!({ "tf": "2h", "depth": 3 }),
            &Value::Null,
            None,
        );
        assert_all_ok(&r);
        let tests = "export default {\n\
  follows_params(t) {\n\
    const h = t.run().t, d = t.run({ tf: \"D\", depth: 2 }).t;\n\
    t.assert(h.some((x, i) => x !== d[i] && x === x), \"D differs from 1h\");\n\
  },\n\
};\n";
        let r = lane.check(compiled.def, &Value::Null, &Value::Null, Some(tests));
        assert!(r.tests[0].ok, "{:?}", r.tests);
    }

    #[test]
    fn a_depth_past_500_is_refused_at_write() {
        let src = script_with(
            "",
            "h: data.bars({ interval: \"1h\", depth: 501 })",
            "v: plot.line()",
            "{}",
            "return { v: 1 };",
        );
        let d = Lane::shared().compile("deep.ts", &src).unwrap_err();
        assert_eq!(d[0].message, "data h: depth 501 outside 1..500");
    }

    #[test]
    fn fixture_feed_errors() {
        let lane = Lane::shared();
        let fault = |src: &str, params: Value| {
            let def = lane.compile("e.ts", src).unwrap().def;
            lane.check(def, &params, &Value::Null, None).fault
        };
        let htf = |interval: &str| {
            script_with(
                "",
                &format!("h: data.bars({{ interval: \"{interval}\" }})"),
                "v: plot.line()",
                "{}",
                "return { v: 1 };",
            )
        };
        assert_eq!(
            fault(MA_SRC, json!({ "src": { "binding": "b", "plot": "p" } })).as_deref(),
            Some("input src: a test cannot read another indicator's plot")
        );
        assert_eq!(
            fault(&htf("7m"), Value::Null).as_deref(),
            Some("data h: interval 7m: does not nest in the fixture's 15m")
        );
        assert_eq!(
            fault(&htf("7"), Value::Null).as_deref(),
            Some("data h: interval 7: not an interval word")
        );
        assert_eq!(
            fault(&htf("2D"), Value::Null).as_deref(),
            Some("data h: interval 2D: only D, W, M, Y and intraday intervals are fed")
        );
        for ok in ["1m", "5m", "15m", "2h", "D", "W", "M", "Y"] {
            assert_eq!(fault(&htf(ok), Value::Null), None, "{ok}");
        }
    }

    #[test]
    fn t_run_feeds_the_params_or_refuses() {
        let tests = "export default {\n\
  source_follows_params(t) {\n\
    const hi = t.run({ length: 1, src: \"high\" }), lo = t.run({ length: 1, src: \"low\" });\n\
    t.assert(hi.ma[5] > lo.ma[5], \"high above low\");\n\
  },\n\
  closes_feed_the_field_word(t) {\n\
    const c = t.run({ length: 2 }, [4, 6, 8]), v = t.run({ length: 2, src: \"volume\" }, [4, 6, 8]);\n\
    t.assert(c.ma[2] === 7 && v.ma[2] === 0, \"close 7, volume 0\");\n\
  },\n\
  plot_reference(t) { t.run({ src: { binding: \"b\", plot: \"p\" } }); },\n\
  plot_reference_on_closes(t) { t.run({ src: { binding: \"b\", plot: \"p\" } }, [1]); },\n\
};\n";
        let r = checked(MA_SRC, Some(tests));
        let by: Vec<(&str, bool)> = r.tests.iter().map(|t| (t.name.as_str(), t.ok)).collect();
        assert_eq!(
            by,
            [
                ("source_follows_params", true),
                ("closes_feed_the_field_word", true),
                ("plot_reference", false),
                ("plot_reference_on_closes", false)
            ],
            "{:?}",
            r.tests
        );
        for t in &r.tests[2..] {
            assert!(
                t.message
                    .as_deref()
                    .unwrap()
                    .ends_with("input src: a test cannot read another indicator's plot"),
                "{t:?}"
            );
        }

        let tests = "export default {\n\
  anchor_follows_params(t) {\n\
    const day = t.run().vwap, week = t.run({ anchor: \"week\" }).vwap;\n\
    t.assert(day.some((x, i) => x !== week[i]), \"week differs from session\");\n\
  },\n\
  closes(t) { t.run({}, [1, 2]); },\n\
};\n";
        let r = checked(VWAP_ANCHOR, Some(tests));
        assert!(r.tests[0].ok, "{:?}", r.tests);
        assert!(!r.tests[1].ok);
        assert!(
            r.tests[1]
                .message
                .as_deref()
                .unwrap()
                .ends_with("run(closes) cannot feed anchor or data inputs; run() on the fixture"),
            "{:?}",
            r.tests[1]
        );
        let r = checked(
            RSI_HTF,
            Some("export default { closes(t) { t.run({}, [1, 2]); } };"),
        );
        assert!(!r.tests[0].ok, "{:?}", r.tests);
    }
}
