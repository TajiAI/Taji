use alloc::collections::VecDeque;
use alloc::string::{String, ToString};

use crate::Color;
use crate::declare::sealed::Target;
use crate::declare::{Caps, Declare, OhlcPlot, Painted, Pane, Plot, PlotKind};
use crate::draw::{Drawings, Times};

/// The newest log lines kept.
pub(crate) const LOGS: usize = 200;

/// The newest [`LOGS`] lines and how many were ever kept.
#[derive(Default)]
pub(crate) struct Log {
    pub(crate) lines: VecDeque<String>,
    total: u64,
}

impl Log {
    fn push(&mut self, line: String) {
        if self.lines.len() == LOGS {
            self.lines.pop_front();
        }
        self.lines.push_back(line);
        self.total += 1;
    }
}

impl Clone for Log {
    fn clone(&self) -> Self {
        Log {
            lines: self.lines.clone(),
            total: self.total,
        }
    }

    /// Both frames hold one run's log, so a commit or restore copies only the
    /// lines `self` has not kept yet; forming bars log nothing, so a restore
    /// copies none.
    fn clone_from(&mut self, source: &Self) {
        let new = source
            .total
            .checked_sub(self.total)
            .and_then(|n| usize::try_from(n).ok())
            .filter(|n| *n <= source.lines.len());
        match new {
            Some(n) => {
                for line in source.lines.range(source.lines.len() - n..) {
                    self.push(line.clone());
                }
            }
            None => {
                self.lines.clone_from(&source.lines);
                self.total = source.total;
            }
        }
    }
}

/// This bar's outputs, and the drawings, tables, cards and bars panel that
/// stay until changed. Every plot starts each bar as na and uncoloured.
pub struct Out<'a> {
    pub(crate) decl: &'a Declare,
    pub(crate) outs: &'a mut [f64],
    pub(crate) written: &'a mut [bool],
    pub(crate) logs: &'a mut Log,
    pub(crate) closed: bool,
    pub(crate) draw: &'a mut Drawings,
    pub(crate) times: &'a Times,
    /// The indicator's [`crate::Indicator::CAPS`] and [`crate::Indicator::PANE`].
    pub(crate) caps: Caps,
    pub(crate) pane: Pane,
}

impl Out<'_> {
    #[track_caller]
    fn put(&mut self, slot: i32, k: usize, v: f64) {
        if let Ok(s) = usize::try_from(slot) {
            self.outs[s + k] = v;
        }
    }

    /// Writes `plot`'s value on this bar. Pass [`crate::NA`] for no value.
    /// Takes `f64`, `f32`, `i32`, `u32` and smaller numbers; convert an
    /// `i64` or `usize` with `as f64`.
    #[track_caller]
    pub fn set(&mut self, plot: Plot, value: impl Into<f64>) {
        let i = usize::from(plot.0);
        let Some(p) = self.decl.plots.get(i) else {
            panic!("not a plot of this indicator")
        };
        if matches!(p.kind, PlotKind::Levels(_)) {
            panic!("`{}` is levels: they take no per-bar value", p.name);
        }
        let slot = p.slot;
        self.put(slot, 0, value.into());
        self.written[i] = true;
    }

    /// Writes a candle's or bar's four values on this bar.
    #[track_caller]
    pub fn ohlc(&mut self, plot: OhlcPlot, open: f64, high: f64, low: f64, close: f64) {
        let i = usize::from(plot.0);
        let Some(p) = self.decl.plots.get(i) else {
            panic!("not a plot of this indicator")
        };
        let slot = p.slot;
        for (k, v) in [open, high, low, close].into_iter().enumerate() {
            self.put(slot, k, v);
        }
        self.written[i] = true;
    }

    /// (colour column, palette size, bar colours) of `p`, by its name for a panic.
    #[track_caller]
    fn paint_of(&self, p: Target) -> (i32, usize, bool, &str) {
        let (look, colour, name) = match p {
            Target::Plot(i) => match self.decl.plots.get(i) {
                Some(p) => (&p.look, p.colour, &p.name),
                None => panic!("not a plot of this indicator"),
            },
            Target::Fill(i) => match self.decl.fills.get(i) {
                Some(f) => (&f.look, f.colour, &f.name),
                None => panic!("not a fill of this indicator"),
            },
        };
        (colour, look.colors.len(), look.computed, name)
    }

    /// Colours `p` on this bar with slot `slot` of its [`Declare::palette`].
    #[track_caller]
    pub fn paint(&mut self, p: impl Painted, slot: usize) {
        let (colour, n, _, name) = self.paint_of(p.target());
        if slot >= n {
            panic!("`{name}` has a palette of {n}: slot {slot} is not in it");
        }
        self.put(colour, 0, slot as f64);
    }

    /// Colours `p` on this bar with `color`; it needs [`Declare::bar_colors`].
    #[track_caller]
    pub fn color(&mut self, p: impl Painted, color: Color) {
        let (colour, _, computed, name) = self.paint_of(p.target());
        if !computed {
            panic!("`{name}` takes a colour per bar only after d.bar_colors({name}) in new");
        }
        self.put(colour, 0, color.served());
    }

    /// A line in the indicator's log, kept on closed bars only, the newest 200.
    pub fn log(&mut self, message: &str) {
        if !self.closed {
            return;
        }
        self.logs.push(message.to_string());
    }
}
