use taji::*;

// The shape probe's heavy indicator (M7i decision 10): RSI(14), SMA(200) and a stdev(200) looped over its
// window every bar, its ring a `Vec` the derived `Clone` copies on each forming tick.
#[derive(Clone)]
pub struct PerfHeavy {
    rsi_plot: Plot,
    mean_plot: Plot,
    stdev_plot: Plot,
    rsi: ta::Rsi,
    ring: Vec<f64>,
    pos: usize,
    count: usize,
    sum: f64,
}

impl Indicator for PerfHeavy {
    const NAME: &'static str = "Perf heavy";
    const PANE: Pane = Pane::Own;

    fn new(d: &mut Declare) -> Self {
        PerfHeavy {
            rsi_plot: d.plot("rsi", Kind::Line),
            mean_plot: d.plot("mean", Kind::Line),
            stdev_plot: d.plot("stdev", Kind::Line),
            rsi: ta::Rsi::new(14),
            ring: vec![0.0; 200],
            pos: 0,
            count: 0,
            sum: 0.0,
        }
    }

    fn next(&mut self, bar: &Bar, _ctx: &Ctx, out: &mut Out<'_>) {
        out.set(self.rsi_plot, self.rsi.next(bar.close));
        let n = self.ring.len();
        if self.count == n {
            self.sum -= self.ring[self.pos];
        } else {
            self.count += 1;
        }
        self.ring[self.pos] = bar.close;
        self.sum += bar.close;
        self.pos = (self.pos + 1) % n;
        if self.count < n {
            return;
        }
        let mean = self.sum / n as f64;
        let mut squares = 0.0;
        for &x in &self.ring {
            squares += (x - mean) * (x - mean);
        }
        out.set(self.mean_plot, mean);
        out.set(self.stdev_plot, (squares / n as f64).sqrt());
    }
}

taji::export!(PerfHeavy);
