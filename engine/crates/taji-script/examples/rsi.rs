use taji::*;

#[derive(Clone)]
pub struct Rsi {
    rsi: Plot,
    change: ta::Change,
    up: ta::Rma,
    down: ta::Rma,
}

impl Indicator for Rsi {
    const NAME: &'static str = "RSI";
    const PANE: Pane = Pane::Own;

    fn new(d: &mut Declare) -> Self {
        let length = d.length("length", 14);
        d.min(2);
        let rsi = d.plot("rsi", Kind::Line);
        d.levels("levels", &[30.0, 70.0]);
        Rsi {
            rsi,
            change: ta::Change::new(1),
            up: ta::Rma::new(length),
            down: ta::Rma::new(length),
        }
    }

    fn next(&mut self, bar: &Bar, _ctx: &Ctx, out: &mut Out<'_>) {
        let d = self.change.next(bar.close);
        // NaN stays NaN (`f64::max` would make it 0), so the first bar feeds neither average.
        let up = self.up.next(if na(d) { NA } else { d.max(0.0) });
        let down = self.down.next(if na(d) { NA } else { (-d).max(0.0) });
        // A side saturates under 1e-10, down side first.
        let rsi = if down <= 1e-10 {
            100.0
        } else if up <= 1e-10 {
            0.0
        } else {
            100.0 - 100.0 / (1.0 + up / down)
        };
        out.set(self.rsi, rsi);
    }
}

taji::export!(Rsi);
