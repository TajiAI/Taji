use taji::*;

// The shape probe's light indicator (M7i decision 11): RSI(14), an SMA(9) of it and the bar it crosses above.
#[derive(Clone)]
pub struct PerfLight {
    rsi_plot: Plot,
    mean_plot: Plot,
    cross_plot: Plot,
    rsi: ta::Rsi,
    mean: ta::Sma,
    cross: ta::CrossOver,
}

impl Indicator for PerfLight {
    const NAME: &'static str = "Perf light";
    const PANE: Pane = Pane::Own;

    fn new(d: &mut Declare) -> Self {
        PerfLight {
            rsi_plot: d.plot("rsi", Kind::Line),
            mean_plot: d.plot("mean", Kind::Line),
            cross_plot: d.plot("cross", Kind::Histogram),
            rsi: ta::Rsi::new(14),
            mean: ta::Sma::new(9),
            cross: ta::CrossOver::new(),
        }
    }

    fn next(&mut self, bar: &Bar, _ctx: &Ctx, out: &mut Out<'_>) {
        let rsi = self.rsi.next(bar.close);
        let mean = self.mean.next(rsi);
        out.set(self.rsi_plot, rsi);
        out.set(self.mean_plot, mean);
        out.set(
            self.cross_plot,
            f64::from(u8::from(self.cross.next(rsi, mean))),
        );
    }
}

taji::export!(PerfLight);
