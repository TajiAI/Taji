//! Taji's side of the module, safe and generic over the author's type:
//! `shim.rs` holds one [`Run`] and forwards each export to it. Not for authors.

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::cell::Cell;
use core::fmt::{self, Display, Write};

use crate::declare::Bound;
use crate::draw::{Drawings, Times};
use crate::feeds::{Closed, Loaded, Placed, Reads, Syminfo};
use crate::out::Log;
use crate::text::{Escaped, strings};
use crate::{Bar, Caps, Ctx, Declare, Indicator, Out, Pane};

/// `shim.rs`'s allocator, carried here so the shim links against the SDK alone.
#[cfg(target_arch = "wasm32")]
pub use dlmalloc::GlobalDlmalloc;

/// The module ABI's number, `__abi`.
pub const ABI: u32 = 1;
/// The bytes `shim.rs`'s scratch holds: a name, or a name and its value.
pub const SCRATCH: usize = 64 << 10;
/// The most bars one `__history` call runs.
pub const CHUNK: usize = 1024;
/// `__history`'s `tail`: the history ends here closed, then commits.
pub const ENDS_CLOSED: i32 = 0;
/// `__history`'s `tail`: the history ends here, its last bar a forming step
/// after the commit.
pub const ENDS_FORMING: i32 = 1;
/// `__history`'s `tail`: the history goes on past this chunk, so no commit
/// and no `ctx.last`.
pub const GOES_ON: i32 = 2;
/// `__step`'s and the history's flags.
pub(crate) const CLOSED: i32 = 1;
pub(crate) const LIVE: i32 = 2;
const LAST: i32 = 4;

/// What a commit keeps and a restore puts back: the author's struct and the
/// SDK's own per-run state.
struct Frame<T> {
    author: T,
    index: usize,
    logs: Log,
    closed: Closed,
    draw: Drawings,
}

impl<T: Clone> Clone for Frame<T> {
    fn clone(&self) -> Self {
        Frame {
            author: self.author.clone(),
            index: self.index,
            logs: self.logs.clone(),
            closed: self.closed.clone(),
            draw: self.draw.clone(),
        }
    }
    fn clone_from(&mut self, source: &Self) {
        self.author.clone_from(&source.author);
        self.index = source.index;
        self.logs.clone_from(&source.logs);
        self.closed.clone_from(&source.closed);
        self.draw.clone_from(&source.draw);
    }
}

/// What a bar reads beyond itself: its feed row, its pool, read from `at`
/// on, and the symbol.
struct Feed<'a> {
    row: &'a [f64],
    pool: &'a [f64],
    at: usize,
    syminfo: &'a Syminfo,
}

/// An instance after `__setup`.
struct Live<T> {
    decl: Declare,
    working: Frame<T>,
    committed: Frame<T>,
    /// A forming step ran since the last commit.
    dirty: bool,
    /// The bar's outputs then paints, at the slots the host gave.
    outs: Vec<f64>,
    /// Per plot: `set` or `ohlc` was called on it.
    written: Vec<bool>,
    loaded: Loaded,
    /// A series' `.forming` was read in the call running.
    formed: Cell<bool>,
    /// … or in any call since `__setup`.
    repaints: bool,
    times: Times,
    /// The last call's drawings JSON differs from the one answered before it.
    drawn: bool,
}

/// One instance's state: the host's buffers, its binds and slots, and the
/// running indicator.
pub struct Run<T> {
    binds: Vec<(String, Bound)>,
    slots: Vec<(String, i32, i32)>,
    /// `__place`'s: (kind, name, offset).
    places: Vec<(i32, String, i32)>,
    columns: Vec<Placed>,
    syminfo: Syminfo,
    live: Option<Live<T>>,
    /// The JSON the last `__manifest`, `__logs` or `__unused` answered.
    text: String,
    width: usize,
    row: Vec<f64>,
    pool: Vec<f64>,
    bars: Vec<f64>,
    rows: Vec<f64>,
    results: Vec<f64>,
}

impl<T: Indicator> Default for Run<T> {
    fn default() -> Self {
        Run {
            binds: Vec::new(),
            slots: Vec::new(),
            places: Vec::new(),
            columns: Vec::new(),
            syminfo: Syminfo::default(),
            live: None,
            text: String::new(),
            width: 0,
            row: Vec::new(),
            pool: Vec::new(),
            bars: Vec::new(),
            rows: Vec::new(),
            results: Vec::new(),
        }
    }
}

/// The author's type's items, which `export!`'s `__TajiIndicator` forwards
/// to: held as values, so `T: Indicator` is proved once, by [`exported`].
pub struct Exported<T> {
    pub name: &'static str,
    pub pane: Pane,
    pub caps: Caps,
    pub new: fn(&mut Declare) -> T,
    pub next: fn(&mut T, &Bar, &Ctx<'_>, &mut Out<'_>),
    pub clone: fn(&T) -> T,
    /// The author's own `clone_from`, which the frame's commit and restore reach.
    pub clone_from: fn(&mut T, &T),
}

/// `export!`'s one check that its type is an [`Indicator`], at the author's line.
pub const fn exported<T: Indicator>() -> Exported<T> {
    Exported {
        name: T::NAME,
        pane: T::PANE,
        caps: T::CAPS,
        new: T::new,
        next: T::next,
        clone: T::clone,
        clone_from: T::clone_from,
    }
}

/// One past the `n` columns from `slot`; 0 for a negative slot, which is none.
fn end(slot: i32, n: usize) -> usize {
    usize::try_from(slot).map_or(0, |s| s + n)
}

/// The host's binds and columns, which every declaration reads.
type Host = (Vec<(String, Bound)>, Vec<Placed>);

/// `T::new` under the host's binds and columns: the declaration, the state
/// and both back.
fn declare<T: Indicator>((binds, columns): Host) -> (Declare, T, Host) {
    if !(1..=64).contains(&T::NAME.chars().count()) {
        panic!("Indicator::NAME `{}`: use 1 to 64 characters", T::NAME);
    }
    let mut d = Declare::new(binds, columns);
    let s = T::new(&mut d);
    let host = d.take_host();
    (d, s, host)
}

#[track_caller]
fn set_up<T>(live: &mut Option<Live<T>>) -> &mut Live<T> {
    match live {
        Some(l) => l,
        None => panic!("the host ran a bar before __setup"),
    }
}

/// The bar the host lays as time, open, high, low, close, volume, date,
/// phase, NaN where unknown.
pub fn bar_of(b: &[f64; 8]) -> Bar {
    Bar {
        time: b[0] as i64,
        open: b[1],
        high: b[2],
        low: b[3],
        close: b[4],
        volume: b[5],
        date: b[6],
        phase: if b[7].is_nan() { -1 } else { b[7] as i32 },
    }
}

/// The `len` bytes at `from` of the scratch the host wrote names and values
/// to, as text.
pub fn scratch_text(scratch: &[u8], from: usize, len: usize) -> &str {
    match scratch.get(from..from + len).map(core::str::from_utf8) {
        Some(Ok(s)) => s,
        _ => panic!("scratch: {len} bytes at {from} are not UTF-8 in the buffer"),
    }
}

impl<T: Indicator> Run<T> {
    fn bind(&mut self, name: &str, b: Bound) {
        self.binds.retain(|(n, _)| n != name);
        self.binds.push((String::from(name), b));
    }

    /// The input `name` takes `v` (a bool 1 or 0), read by `Declare` from
    /// the next declaration on.
    pub fn bind_num(&mut self, name: &str, v: f64) {
        self.bind(name, Bound::Num(v));
    }

    /// As [`Run::bind_num`], a text value.
    pub fn bind_str(&mut self, name: &str, value: &str) {
        self.bind(name, Bound::Str(String::from(value)));
    }

    fn take_host(&mut self) -> Host {
        (
            core::mem::take(&mut self.binds),
            core::mem::take(&mut self.columns),
        )
    }

    /// The manifest JSON under the binds so far.
    pub fn manifest(&mut self) -> &str {
        let (d, _, (binds, columns)) = declare::<T>(self.take_host());
        (self.binds, self.columns) = (binds, columns);
        self.text = d.json(T::NAME, T::PANE, T::CAPS);
        &self.text
    }

    /// The plot or fill `name` writes its first value at `value` of the
    /// outputs and its colour at `colour`, -1 for none; a candle's or bar's
    /// four values follow `value`.
    pub fn slot(&mut self, name: &str, value: i32, colour: i32) {
        self.slots.retain(|(n, ..)| n != name);
        self.slots.push((String::from(name), value, colour));
    }

    /// The fed input (`kind` 0) or `data` entry (1) `name` reads the feed
    /// row from `offset`.
    pub fn place(&mut self, kind: i32, name: &str, offset: i32) {
        self.places
            .retain(|(k, n, _)| (*k, n.as_str()) != (kind, name));
        self.places.push((kind, String::from(name), offset));
    }

    /// Column or event field `column` of `data` entry `entry` is of `kind`
    /// (0 number, 1 bool, 2 list), at `index` in its row.
    pub fn column(&mut self, entry: &str, column: &str, kind: i32, index: i32) {
        self.columns
            .retain(|p| (p.entry.as_str(), p.column.as_str()) != (entry, column));
        self.columns.push(Placed {
            entry: String::from(entry),
            column: String::from(column),
            kind,
            index,
        });
    }

    /// `ctx.syminfo()`'s number `key`: 3 `mintick`, 4 `pointvalue`.
    pub fn sym_num(&mut self, key: i32, v: f64) {
        self.syminfo.set_num(key, v);
    }

    /// `ctx.syminfo()`'s string `key`: 0 `tickerid`, 1 `type`, 2
    /// `currency`, 5 `timezone`, 6 `session`.
    pub fn sym_str(&mut self, key: i32, v: &str) {
        self.syminfo.set_str(key, String::from(v));
    }

    /// `ctx.index` of the bar running or last run, 0 before `__setup`: after
    /// a trap in a history, the bar it trapped on.
    pub fn index(&self) -> u32 {
        self.live.as_ref().map_or(0, |l| l.working.index as u32)
    }

    /// Whether a series' `.forming` was read since `__setup`.
    pub fn repaints(&self) -> bool {
        self.live.as_ref().is_some_and(|l| l.repaints)
    }

    /// Runs `T::new` under the binds and columns, places the slots and the
    /// feeds, and commits.
    pub fn setup(&mut self) {
        let (mut decl, author, (binds, columns)) = declare::<T>(self.take_host());
        (self.binds, self.columns) = (binds, columns);
        for (kind, name, offset) in &self.places {
            decl.place(*kind, name, *offset);
        }
        let at = |name: &str| {
            self.slots
                .iter()
                .find(|(n, ..)| n == name)
                .map_or((-1, -1), |(_, v, c)| (*v, *c))
        };
        let mut width = 0;
        for p in &mut decl.plots {
            (p.slot, p.colour) = at(&p.name);
            width = width.max(end(p.slot, p.columns())).max(end(p.colour, 1));
        }
        for f in &mut decl.fills {
            f.colour = at(&f.name).1;
            width = width.max(end(f.colour, 1));
        }
        let working = Frame {
            author,
            index: 0,
            logs: Log::default(),
            closed: Closed::default(),
            draw: Drawings::default(),
        };
        self.live = Some(Live {
            written: vec![false; decl.plots.len()],
            times: Times::new(decl.draws),
            decl,
            committed: working.clone(),
            working,
            dirty: false,
            outs: vec![f64::NAN; width],
            loaded: Loaded::default(),
            formed: Cell::new(false),
            repaints: false,
            drawn: false,
        });
    }

    #[track_caller]
    fn live(&mut self) -> &mut Live<T> {
        set_up(&mut self.live)
    }

    /// The feed row of `n` columns a live step reads.
    pub fn row(&mut self, n: usize) -> &mut [f64] {
        self.width = n;
        self.row.clear();
        self.row.resize(n, 0.0);
        &mut self.row
    }

    /// The pool of `n` values a step or chunk reads from its start.
    pub fn pool(&mut self, n: usize) -> &mut [f64] {
        self.pool.clear();
        self.pool.resize(n, 0.0);
        &mut self.pool
    }

    /// `n` bars of 8 values, as [`bar_of`] reads each.
    pub fn bars(&mut self, n: usize) -> &mut [f64] {
        if n > CHUNK {
            panic!("a chunk of {n} bars: at most {CHUNK}");
        }
        self.bars.clear();
        self.bars.resize(n * 8, 0.0);
        &mut self.bars
    }

    /// `n` feed rows of [`Run::row`]'s width.
    pub fn rows(&mut self, n: usize) -> &mut [f64] {
        if n > CHUNK {
            panic!("a chunk of {n} rows: at most {CHUNK}");
        }
        self.rows.clear();
        self.rows.resize(n * self.width, 0.0);
        &mut self.rows
    }

    /// The last history chunk's outputs then paints, a row per bar.
    pub fn results(&mut self) -> &mut [f64] {
        &mut self.results
    }

    /// The live step's outputs then paints.
    pub fn outs(&mut self) -> &mut [f64] {
        &mut self.live().outs
    }

    /// Runs the first `n` bars of [`Run::bars`], closed, into
    /// [`Run::results`]; `tail` says whether the history ends here
    /// ([`ENDS_CLOSED`], [`ENDS_FORMING`], [`GOES_ON`]).
    pub fn history(&mut self, n: usize, tail: i32) {
        if n * 8 > self.bars.len() {
            panic!(
                "a chunk of {n} bars past the {} written",
                self.bars.len() / 8
            );
        }
        if !matches!(tail, GOES_ON | ENDS_FORMING | ENDS_CLOSED) {
            panic!("history: tail {tail}");
        }
        let Run {
            bars,
            rows,
            pool,
            results,
            live,
            syminfo,
            width,
            ..
        } = self;
        let l = set_up(live);
        let fw = *width;
        if n * fw > rows.len() {
            panic!(
                "a chunk of {n} bars past the {} rows written",
                rows.len() / fw
            );
        }
        l.restore();
        l.formed.set(false);
        let w = l.outs.len();
        results.clear();
        results.resize(n * w, f64::NAN);
        let ends = tail != GOES_ON;
        let mut feed = Feed {
            row: &[],
            pool,
            at: 0,
            syminfo,
        };
        for (i, b) in bars.as_chunks::<8>().0.iter().take(n).enumerate() {
            feed.row = &rows[i * fw..(i + 1) * fw];
            let bar = bar_of(b);
            let last = if ends && i + 1 == n { LAST } else { 0 };
            if last != 0 && tail == ENDS_FORMING {
                l.commit();
                l.next(&bar, LAST, &mut feed);
                l.dirty = true;
            } else {
                l.next(&bar, CLOSED | last, &mut feed);
            }
            results[i * w..(i + 1) * w].copy_from_slice(&l.outs);
        }
        l.drawn = ends && l.working.draw.render(&l.times);
        if tail == ENDS_CLOSED {
            l.commit();
        }
        l.repaints |= l.formed.get();
    }

    /// A live bar: restores if a forming step ran, runs `next`, and commits
    /// on a close. `flags`: 1 closed, 2 live, 4 last. Answers bit 0 drawings
    /// changed, bit 1 a `.forming` read.
    pub fn step(&mut self, bar: &Bar, flags: i32) -> i32 {
        let Run {
            row,
            pool,
            live,
            syminfo,
            ..
        } = self;
        let l = set_up(live);
        l.restore();
        l.formed.set(false);
        let mut feed = Feed {
            row,
            pool,
            at: 0,
            syminfo,
        };
        l.next(bar, flags, &mut feed);
        l.drawn = l.working.draw.render(&l.times);
        if flags & CLOSED != 0 {
            l.commit();
        } else {
            l.dirty = true;
        }
        let formed = l.formed.get();
        l.repaints |= formed;
        i32::from(l.drawn) | i32::from(formed) << 1
    }

    /// The drawings JSON, when the last step or history's end changed it.
    pub fn drawings(&mut self) -> Option<&str> {
        let l = self.live.as_mut()?;
        core::mem::take(&mut l.drawn).then(|| l.working.draw.memo())
    }

    /// The newest log lines as a JSON array.
    pub fn logs(&mut self) -> &str {
        let mut o = String::new();
        strings(
            &mut o,
            self.live().working.logs.lines.iter().map(String::as_str),
        );
        self.text = o;
        &self.text
    }

    /// `{"inputs": [], "plots": [...]}`: every plot never written.
    pub fn unused(&mut self) -> &str {
        let l = self.live();
        let mut o = String::from("{\"inputs\":[],\"plots\":");
        let plots = l.decl.plots.iter().zip(&l.written);
        strings(
            &mut o,
            plots
                .filter(|(p, w)| p.columns() > 0 && !**w)
                .map(|(p, _)| p.name.as_str()),
        );
        o.push('}');
        self.text = o;
        &self.text
    }
}

impl<T: Indicator> Live<T> {
    fn restore(&mut self) {
        if self.dirty {
            self.working.clone_from(&self.committed);
            self.dirty = false;
        }
    }

    fn commit(&mut self) {
        self.committed.clone_from(&self.working);
    }

    fn next(&mut self, bar: &Bar, flags: i32, feed: &mut Feed<'_>) {
        let closed = flags & CLOSED != 0;
        let data = &self.decl.data;
        self.loaded.load(data, feed.row, feed.pool, &mut feed.at);
        let f = &mut self.working;
        if self.times.record(f.index, bar.time as f64) {
            f.draw.sweep(&self.times);
        }
        let ctx = Ctx {
            index: f.index,
            first: f.index == 0,
            closed,
            live: flags & LIVE != 0,
            last: flags & LAST != 0,
            reads: Reads {
                decl: &self.decl,
                row: feed.row,
                pool: feed.pool,
                loaded: &self.loaded,
                closed: &f.closed,
                syminfo: feed.syminfo,
                formed: &self.formed,
            },
        };
        self.outs.fill(f64::NAN);
        let mut out = Out {
            decl: &self.decl,
            outs: &mut self.outs,
            written: &mut self.written,
            logs: &mut f.logs,
            closed,
            draw: &mut f.draw,
            times: &self.times,
            caps: T::CAPS,
            pane: T::PANE,
        };
        f.author.next(bar, &ctx, &mut out);
        if closed {
            f.closed.close(data, &self.loaded, feed.pool);
            f.index += 1;
        }
    }
}

/// `{"message", "file", "line", "column"}` of a panic, its message cut to
/// `cap` bytes of JSON, for `__panic`; `shim.rs`'s panic handler writes it.
pub fn panic_json(
    out: &mut impl Write,
    message: &dyn Display,
    at: Option<(&str, u32, u32)>,
    cap: usize,
) -> fmt::Result {
    out.write_str("{\"message\":\"")?;
    // A message past `cap` is cut there.
    let _ = write!(Escaped::new(out, cap), "{message}");
    out.write_str("\"")?;
    if let Some((file, line, column)) = at {
        out.write_str(",\"file\":\"")?;
        let _ = Escaped::new(out, cap).write_str(file);
        write!(out, "\",\"line\":{line},\"column\":{column}")?;
    }
    out.write_str("}")
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{Color, Fill, Kind, OhlcPlot, Pane, Plot};
    use alloc::string::ToString;
    use core::cell::RefCell;
    use std::panic::{AssertUnwindSafe, catch_unwind, set_hook};
    use std::sync::Once;

    std::thread_local! {
        static AT: RefCell<Option<(String, u32)>> = const { RefCell::new(None) };
    }

    /// `f`'s panic: its message and the line it names.
    #[track_caller]
    pub(crate) fn caught(f: impl FnOnce()) -> (String, u32) {
        static HOOK: Once = Once::new();
        HOOK.call_once(|| {
            set_hook(alloc::boxed::Box::new(|info| {
                let at = (
                    info.payload_as_str().unwrap_or_default().to_string(),
                    info.location().map_or(0, |l| l.line()),
                );
                AT.with(|a| *a.borrow_mut() = Some(at));
            }));
        });
        assert!(catch_unwind(AssertUnwindSafe(f)).is_err(), "no panic");
        AT.with(|a| a.borrow_mut().take())
            .expect("the hook saw the panic")
    }

    /// The 1-based line of the first line of `src` holding `mark`.
    pub(crate) fn line_of(src: &str, mark: &str) -> u32 {
        src.lines()
            .position(|l| l.contains(mark))
            .expect("the mark") as u32
            + 1
    }

    pub(crate) fn bar(close: f64) -> Bar {
        Bar {
            time: 0,
            open: 1.0,
            high: close.max(1.0),
            low: close.min(1.0),
            close,
            volume: 0.0,
            date: 0.0,
            phase: 0,
        }
    }

    /// `taji-script`'s golden `<name>.json`.
    pub(crate) fn golden(name: &str) -> serde_json::Value {
        let path = std::format!(
            "{}/engine/crates/taji-script/tests/golden/{name}.json",
            env!("TAJI_CHECKOUT")
        );
        serde_json::from_str(&std::fs::read_to_string(path).expect("the golden")).expect("its JSON")
    }

    fn bits(hex: &serde_json::Value) -> u64 {
        u64::from_str_radix(hex.as_str().expect("a hex string"), 16).expect("hex")
    }

    #[derive(Clone)]
    struct Gradient {
        pos: Plot,
        mov: Plot,
        under: crate::Fill,
        index: f64,
    }

    impl Indicator for Gradient {
        const NAME: &'static str = "Gradient";
        const PANE: Pane = Pane::Own;
        fn new(d: &mut Declare) -> Self {
            let pos = d.plot("pos", Kind::Line);
            d.bar_colors(pos);
            d.width(pos, 2);
            let mov = d.plot("move", Kind::Columns);
            d.bar_colors(mov);
            let under = d.fill_to("under", pos, -1.0);
            d.bar_colors(under);
            Gradient {
                pos,
                mov,
                under,
                index: 0.0,
            }
        }
        fn next(&mut self, _: &Bar, ctx: &Ctx, out: &mut Out<'_>) {
            let p = (ctx.index % 5) as f64 - 1.0;
            let bottom = Color::rgb(255, 0, 0);
            let top = Color::hex(0x0000ff).with_transp(50.0);
            let c = Color::gradient(p, 0.0, 2.0, Some(bottom), Some(top)).expect("a colour");
            out.set(self.pos, p);
            out.set(self.mov, p);
            out.color(self.pos, c);
            out.color(self.mov, c);
            out.color(self.under, c.with_transp(80.0));
            self.index = ctx.index as f64;
        }
    }

    fn gradient() -> Run<Gradient> {
        let mut run = Run::<Gradient>::default();
        for (n, v, c) in [("pos", 0, 2), ("move", 1, 3), ("under", -1, 4)] {
            run.slot(n, v, c);
        }
        run.setup();
        run
    }

    #[test]
    fn gradient_paints_its_goldens_values_and_colours_bit_for_bit() {
        let g = golden("example.gradient");
        let mut run = gradient();
        for i in 0..10 {
            run.step(&bar(1.0), CLOSED);
            let o = run.outs().to_vec();
            for (k, col) in [0, 1].into_iter().enumerate() {
                assert_eq!(
                    o[col].to_bits(),
                    bits(&g["batch"]["values"][k][i]),
                    "value {k} at {i}"
                );
            }
            for (k, col) in [2, 3, 4].into_iter().enumerate() {
                assert_eq!(
                    o[col].to_bits(),
                    bits(&g["batch"]["paints"][k][i]),
                    "paint {k} at {i}"
                );
            }
        }
        let want: taji_indicators::manifest::Manifest =
            serde_json::from_value(g["manifest"].clone()).expect("the golden's");
        let got: taji_indicators::manifest::Manifest =
            serde_json::from_str(run.manifest()).expect("the SDK's");
        assert_eq!(got, want);
    }

    /// `closes` run as a history in chunks of 8, the last chunk's `tail`
    /// `last`; its results, a row per bar.
    fn chunked(closes: &[f64], last: i32) -> (Run<Gradient>, Vec<f64>) {
        let mut run = gradient();
        let mut results = Vec::new();
        for (k, chunk) in closes.chunks(8).enumerate() {
            let buf = run.bars(chunk.len());
            for (b, c) in buf.as_chunks_mut::<8>().0.iter_mut().zip(chunk) {
                b.copy_from_slice(&[0.0, 1.0, c.max(1.0), c.min(1.0), *c, 0.0, 0.0, 0.0]);
            }
            let ends = (k + 1) * 8 >= closes.len();
            run.history(chunk.len(), if ends { last } else { GOES_ON });
            results.extend_from_slice(run.results());
        }
        (run, results)
    }

    #[test]
    fn a_history_in_chunks_equals_live_closes_and_its_tail_forms_after_a_commit() {
        let closes: Vec<f64> = (0..30).map(|i| 1.0 + f64::from(i % 7)).collect();
        let mut live = gradient();
        let mut want = Vec::new();
        for c in &closes {
            live.step(&bar(*c), CLOSED | LIVE);
            want.extend_from_slice(live.outs());
        }
        let (mut chunked, got) = chunked(&closes, ENDS_FORMING);
        assert_eq!(got.len(), want.len());
        assert!(
            got.iter()
                .zip(&want)
                .all(|(a, b)| a.to_bits() == b.to_bits())
        );
        let l = chunked.live.as_ref().expect("set up");
        assert_eq!(
            (l.committed.index, l.working.index, l.dirty),
            (29, 29, true)
        );
        chunked.step(&bar(2.0), CLOSED | LIVE);
        assert_eq!(chunked.live.as_ref().map(|l| l.working.index), Some(30));
    }

    #[test]
    fn a_history_ending_closed_commits_so_live_ticks_roll_back_to_its_end() {
        // § Interfaces' `__history(n, tail)`: 0 ends closed, 1 ends forming.
        assert_eq!((ENDS_CLOSED, ENDS_FORMING), (0, 1));
        let closes: Vec<f64> = (0..31).map(|i| 1.0 + f64::from(i % 7)).collect();
        let mut live = gradient();
        for c in &closes {
            live.step(&bar(*c), CLOSED | LIVE);
        }
        let (mut run, _) = chunked(&closes, ENDS_CLOSED);
        for (tick, flags) in [(3.0, LIVE), (4.0, LIVE), (5.0, CLOSED | LIVE), (6.0, LIVE)] {
            live.step(&bar(tick), flags);
            run.step(&bar(tick), flags);
            let (a, b) = (run.outs().to_vec(), live.outs().to_vec());
            assert!(a.iter().zip(&b).all(|(a, b)| a.to_bits() == b.to_bits()));
        }
    }

    #[derive(Clone)]
    struct Counter {
        sum: Plot,
        total: f64,
        seen: Vec<f64>,
    }

    impl Indicator for Counter {
        const NAME: &'static str = "Counter";
        const PANE: Pane = Pane::Own;
        fn new(d: &mut Declare) -> Self {
            Counter {
                sum: d.plot("sum", Kind::Line),
                total: 0.0,
                seen: Vec::new(),
            }
        }
        fn next(&mut self, bar: &Bar, ctx: &Ctx, out: &mut Out<'_>) {
            self.total += bar.close;
            self.seen.push(bar.close);
            out.set(self.sum, self.total);
            out.log(&std::format!("{} {}", ctx.index, self.total));
        }
    }

    #[test]
    fn forming_ticks_roll_back_and_only_closes_log() {
        let mut run = Run::<Counter>::default();
        run.slot("sum", 0, -1);
        run.setup();
        run.step(&bar(1.0), CLOSED | LIVE);
        for tick in [5.0, 6.0, 7.0] {
            run.step(&bar(tick), LIVE);
            assert_eq!(run.outs()[0], 1.0 + tick);
            assert_eq!(run.logs(), r#"["0 1"]"#);
        }
        run.step(&bar(2.0), CLOSED | LIVE);
        assert_eq!(run.outs()[0], 3.0);
        assert_eq!(
            run.live.as_ref().map(|l| l.working.author.seen.clone()),
            Some(vec![1.0, 2.0])
        );
        assert_eq!(run.logs(), r#"["0 1","1 3"]"#);
        assert_eq!(run.unused(), r#"{"inputs":[],"plots":[]}"#);
    }

    #[derive(Clone)]
    struct FirstOnly {
        p: Plot,
    }

    impl Indicator for FirstOnly {
        const NAME: &'static str = "First only";
        const PANE: Pane = Pane::Own;
        fn new(d: &mut Declare) -> Self {
            let p = d.plot("p", Kind::Line);
            d.bar_colors(p);
            FirstOnly { p }
        }
        fn next(&mut self, _: &Bar, ctx: &Ctx, out: &mut Out<'_>) {
            if ctx.first {
                out.set(self.p, 1.0);
                out.color(self.p, Color::RED);
            }
        }
    }

    #[test]
    fn a_plot_and_its_colour_not_set_on_a_bar_are_na_there() {
        let mut run = Run::<FirstOnly>::default();
        run.slot("p", 0, 1);
        run.setup();
        run.step(&bar(1.0), CLOSED);
        assert!(run.outs().iter().all(|v| !v.is_nan()));
        run.step(&bar(1.0), CLOSED);
        assert!(run.outs().iter().all(|v| v.is_nan()));
    }

    #[test]
    fn the_log_keeps_the_newest_200() {
        let mut run = Run::<Counter>::default();
        run.setup();
        for _ in 0..205 {
            run.step(&bar(1.0), CLOSED);
        }
        let logs: Vec<String> = serde_json::from_str(run.logs()).expect("a JSON array");
        assert_eq!((logs.len(), logs[0].as_str()), (200, "5 6"));
        let l = run.live.as_ref().expect("set up");
        assert_eq!(l.committed.logs.lines, l.working.logs.lines);
    }

    #[test]
    fn a_history_logging_past_200_commits_the_newest_200() {
        let mut run = Run::<Counter>::default();
        run.setup();
        run.bars(300).fill(1.0);
        run.history(300, ENDS_CLOSED);
        let l = run.live.as_ref().expect("set up");
        assert_eq!(l.committed.logs.lines, l.working.logs.lines);
        assert_eq!(
            l.committed.logs.lines.front().map(String::as_str),
            Some("100 101")
        );
    }

    /// Where each kept log line's bytes live.
    fn lines_at(f: &Frame<Counter>) -> Vec<*const u8> {
        f.logs.lines.iter().map(|l| l.as_ptr()).collect()
    }

    struct Blank;
    impl crate::draw::tests::Script for Blank {
        fn next(_: &mut crate::draw::tests::State, _: &Bar, _: &Ctx<'_>, _: &mut Out<'_>) {}
    }

    #[test]
    fn only_an_instance_declaring_drawings_keeps_the_bar_time_ring_reserved_once_at_its_size() {
        let mut plain = Run::<Counter>::default();
        plain.setup();
        let mut drawing = crate::draw::tests::run::<Blank>();
        let ring = |r: &Option<Vec<f64>>| r.as_ref().map(|v| (v.as_ptr(), v.capacity(), v.len()));
        drawing.step(&bar(1.0), CLOSED);
        let first = drawing.live.as_ref().and_then(|l| ring(&l.times.ring));
        for _ in 0..12_000 {
            plain.step(&bar(1.0), CLOSED);
            drawing.step(&bar(1.0), CLOSED);
        }
        assert_eq!(
            plain.live.as_ref().map(|l| l.times.ring.is_some()),
            Some(false)
        );
        let last = drawing.live.as_ref().and_then(|l| ring(&l.times.ring));
        let (at, capacity, len) = last.expect("a ring");
        assert_eq!((capacity, len), (crate::draw::RING, crate::draw::RING));
        assert_eq!(first.map(|f| (f.0, f.1)), Some((at, crate::draw::RING)));
    }

    #[test]
    fn a_restore_or_a_commit_copies_no_log_line_both_frames_hold() {
        let mut run = Run::<Counter>::default();
        run.setup();
        for _ in 0..3 {
            run.step(&bar(1.0), CLOSED);
        }
        let l = run.live.as_ref().expect("set up");
        let (working, committed) = (lines_at(&l.working), lines_at(&l.committed));
        run.step(&bar(1.0), LIVE);
        run.step(&bar(1.0), LIVE);
        run.step(&bar(1.0), CLOSED);
        let l = run.live.as_ref().expect("set up");
        assert_eq!(lines_at(&l.working)[..3], working);
        assert_eq!(lines_at(&l.committed)[..3], committed);
        assert_eq!(run.logs(), r#"["0 1","1 2","2 3","3 4"]"#);
    }

    #[derive(Clone)]
    struct Inputs {
        got: (i64, usize, &'static str, String, bool, f64, Color),
    }

    impl Indicator for Inputs {
        const NAME: &'static str = "Inputs";
        const PANE: Pane = Pane::Price;
        fn new(d: &mut Declare) -> Self {
            let n = d.int("n", 3); // bound int
            let len = d.length("len", 14);
            let mode = d.choice("mode", "fast", &["fast", "slow"]); // bound choice
            let label = d.text("label", "x"); // bound text
            let on = d.bool("on", false);
            let k = d.float("k", 1.5);
            let c = d.color_input("c", Color::RED); // bound colour
            let _ = d.plot("p", Kind::Line);
            Inputs {
                got: (n, len, mode, label, on, k, c),
            }
        }
        fn next(&mut self, _: &Bar, _: &Ctx, _: &mut Out<'_>) {}
    }

    #[test]
    fn declare_reads_each_bound_value_and_the_default_where_none() {
        let mut run = Run::<Inputs>::default();
        run.bind_num("n", 7.0);
        run.bind_str("mode", "slow");
        run.bind_str("label", "a \"b\"");
        run.bind_num("on", 1.0);
        run.bind_str("c", "#00FF0080");
        run.setup();
        let got = run.live.as_ref().map(|l| l.working.author.got.clone());
        let want = (
            7,
            14,
            "slow",
            "a \"b\"".to_string(),
            true,
            1.5,
            Color::rgba(0, 255, 0, 0x80),
        );
        assert_eq!(got, Some(want));
        assert_eq!(run.unused(), r#"{"inputs":[],"plots":["p"]}"#);
    }

    #[test]
    fn a_bind_naming_no_input_or_of_the_wrong_kind_panics() {
        let mut run = Run::<Inputs>::default();
        run.bind_num("nope", 1.0);
        assert_eq!(caught(|| run.setup()).0, "unknown input nope");
        for (name, value, mark, message) in [
            ("n", Some("7"), "// bound int", "input n: not a number"),
            ("label", None, "// bound text", "input label: not a string"),
            (
                "mode",
                Some("medium"),
                "// bound choice",
                "input mode: `medium` is not one of its options",
            ),
            (
                "c",
                Some("red"),
                "// bound colour",
                "input c: `red` is not #rrggbb or #rrggbbaa",
            ),
        ] {
            let mut run = Run::<Inputs>::default();
            match value {
                Some(v) => run.bind_str(name, v),
                None => run.bind_num(name, 1.0),
            }
            let line = line_of(include_str!("rt.rs"), mark);
            assert_eq!(caught(|| run.setup()), (message.to_string(), line));
        }
    }

    #[derive(Clone)]
    struct Phases(Plot, Option<i64>, Option<i64>);

    impl Indicator for Phases {
        const NAME: &'static str = "Phases";
        const PANE: Pane = Pane::Own;
        fn new(d: &mut Declare) -> Self {
            let start = d.time("start", None);
            d.confirm();
            let since = d.time("since", Some(1_700_000_000));
            Phases(d.plot("phase", Kind::Line), start, since)
        }
        fn next(&mut self, bar: &Bar, _: &Ctx, out: &mut Out<'_>) {
            out.set(self.0, f64::from(bar.phase));
        }
    }

    #[test]
    fn a_bar_of_unknown_phase_reads_minus_one_and_never_premarket() {
        let mut run = Run::<Phases>::default();
        run.slot("phase", 0, -1);
        run.setup();
        let bars = run.bars(4);
        for (i, phase) in [f64::NAN, 0.0, 1.0, 2.0].into_iter().enumerate() {
            bars[i * 8 + 7] = phase;
        }
        run.history(4, ENDS_CLOSED);
        assert_eq!(run.results(), [-1.0, 0.0, 1.0, 2.0]);
    }

    /// A time input is bound, and declared to the kernel, in milliseconds; a
    /// script reads it, and gives its default, in the seconds `bar.time` is.
    #[test]
    fn a_time_input_is_seconds_in_the_script_and_milliseconds_in_the_manifest() {
        let mut run = Run::<Phases>::default();
        let manifest: serde_json::Value = serde_json::from_str(run.manifest()).expect("a manifest");
        assert_eq!(
            manifest["inputs"][1][1]["default"], 1_700_000_000_000_i64,
            "{manifest}"
        );
        run.setup();
        let read = |run: &Run<Phases>| {
            let author = &run.live.as_ref().expect("live").working.author;
            (author.1, author.2)
        };
        assert_eq!(read(&run), (None, Some(1_700_000_000)));
        let mut run = Run::<Phases>::default();
        run.bind_num("start", 1_705_654_800_000.0);
        run.bind_num("since", -1_500.0);
        run.setup();
        assert_eq!(read(&run), (Some(1_705_654_800), Some(-2)));
    }

    #[derive(Clone)]
    struct Misuse {
        p: Plot,
        lv: Plot,
    }

    impl Indicator for Misuse {
        const NAME: &'static str = "Misuse";
        const PANE: Pane = Pane::Own;
        fn new(d: &mut Declare) -> Self {
            Misuse {
                p: d.plot("p", Kind::Line),
                lv: d.levels("lv", &[30.0, 70.0]),
            }
        }
        fn next(&mut self, bar: &Bar, _: &Ctx, out: &mut Out<'_>) {
            match bar.phase {
                1 => out.color(self.p, Color::RED),             // colour
                2 => out.paint(self.p, 0),                      // paint
                3 => out.set(Plot(9), 1.0),                     // handle set
                4 => out.ohlc(OhlcPlot(9), 1.0, 1.0, 1.0, 1.0), // handle ohlc
                5 => out.color(Plot(9), Color::RED),            // handle colour
                6 => out.paint(Fill(9), 0),                     // handle fill
                _ => out.set(self.lv, 1.0),                     // set
            }
        }
    }

    #[test]
    fn a_kind_error_in_next_panics_at_the_callers_line() {
        for (phase, mark, message) in [
            (
                1,
                "// colour",
                "`p` takes a colour per bar only after d.bar_colors(p) in new",
            ),
            (2, "// paint", "`p` has a palette of 0: slot 0 is not in it"),
            (0, "// set", "`lv` is levels: they take no per-bar value"),
            (3, "// handle set", "not a plot of this indicator"),
            (4, "// handle ohlc", "not a plot of this indicator"),
            (5, "// handle colour", "not a plot of this indicator"),
            (6, "// handle fill", "not a fill of this indicator"),
        ] {
            let line = line_of(include_str!("rt.rs"), mark);
            let mut run = Run::<Misuse>::default();
            run.setup();
            let b = Bar { phase, ..bar(1.0) };
            assert_eq!(
                caught(|| _ = run.step(&b, CLOSED)),
                (message.to_string(), line)
            );
        }
    }

    #[derive(Clone)]
    struct Nameless;

    impl Indicator for Nameless {
        const NAME: &'static str = "";
        const PANE: Pane = Pane::Own;
        fn new(_: &mut Declare) -> Self {
            Nameless
        }
        fn next(&mut self, _: &Bar, _: &Ctx, _: &mut Out<'_>) {}
    }

    #[test]
    fn a_name_out_of_bounds_or_a_host_call_out_of_order_panics_naming_it() {
        assert_eq!(
            caught(|| _ = Run::<Nameless>::default().manifest().len()).0,
            "Indicator::NAME ``: use 1 to 64 characters"
        );
        let mut run = Run::<Counter>::default();
        let before = "the host ran a bar before __setup";
        assert_eq!(caught(|| _ = run.step(&bar(1.0), CLOSED)).0, before);
        run.bars(1);
        assert_eq!(caught(|| run.history(1, ENDS_CLOSED)).0, before);
        assert_eq!(
            caught(|| _ = scratch_text(&[0xff], 0, 1)).0,
            "scratch: 1 bytes at 0 are not UTF-8 in the buffer"
        );
        assert_eq!(
            caught(|| _ = scratch_text(&[0; SCRATCH], 0, SCRATCH + 1)).0,
            "scratch: 65537 bytes at 0 are not UTF-8 in the buffer"
        );
        run.setup();
        assert_eq!(
            caught(|| _ = run.bars(CHUNK + 1)).0,
            "a chunk of 1025 bars: at most 1024"
        );
        assert_eq!(
            caught(|| _ = run.rows(CHUNK + 1)).0,
            "a chunk of 1025 rows: at most 1024"
        );
        run.bars(1);
        assert_eq!(
            caught(|| run.history(2, ENDS_CLOSED)).0,
            "a chunk of 2 bars past the 1 written"
        );
        assert_eq!(caught(|| run.history(1, 3)).0, "history: tail 3");
    }

    #[test]
    fn a_panic_is_json_with_its_place_and_a_message_cut_at_its_cap() {
        let mut o = String::new();
        panic_json(&mut o, &"bad \"x\"", Some(("indicator.rs", 12, 5)), 64).expect("into a String");
        assert_eq!(
            o,
            r#"{"message":"bad \"x\"","file":"indicator.rs","line":12,"column":5}"#
        );
        let mut o = String::new();
        panic_json(&mut o, &"abcdef", None, 3).expect("into a String");
        assert_eq!(o, r#"{"message":"abc"}"#);
    }

    mod exported {
        use crate::{Bar, Ctx, Declare, Indicator, Out, Pane};

        /// Which of its `Clone` methods made it.
        struct Restored {
            by_clone_from: bool,
        }

        impl Clone for Restored {
            fn clone(&self) -> Self {
                Restored {
                    by_clone_from: false,
                }
            }
            fn clone_from(&mut self, _: &Self) {
                self.by_clone_from = true;
            }
        }

        impl Indicator for Restored {
            const NAME: &'static str = "Restored";
            const PANE: Pane = Pane::Own;
            fn new(_: &mut Declare) -> Self {
                Restored {
                    by_clone_from: false,
                }
            }
            fn next(&mut self, _: &Bar, _: &Ctx, _: &mut Out<'_>) {}
        }

        crate::export!(Restored);

        #[test]
        fn the_exported_types_clone_from_is_the_authors() {
            let source = __TajiIndicator(Restored {
                by_clone_from: false,
            });
            let mut kept = source.clone();
            assert!(!kept.0.by_clone_from);
            kept.clone_from(&source);
            assert!(kept.0.by_clone_from);
        }
    }
}
