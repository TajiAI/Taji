use taji::*;

// RSI plus about 4 KB of plain state, which every tick restores.
#[derive(Clone)]
pub struct Heavy {
    rsi: Plot,
    change: ta::Change,
    up: ta::Rma,
    down: ta::Rma,
    n: usize,
    last: f64,
    tag: String,
    closes: Vec<f64>,
}

impl Indicator for Heavy {
    const NAME: &'static str = "RSI heavy";
    const PANE: Pane = Pane::Own;

    fn new(d: &mut Declare) -> Self {
        let length = d.length("length", 14);
        d.min(2);
        Heavy {
            rsi: d.plot("rsi", Kind::Line),
            change: ta::Change::new(1),
            up: ta::Rma::new(length),
            down: ta::Rma::new(length),
            n: 0,
            last: 0.0,
            tag: String::from("rsi"),
            closes: (0..450).map(|i| f64::from(i) * 1.5 + 0.1).collect(),
        }
    }

    fn next(&mut self, bar: &Bar, _ctx: &Ctx, out: &mut Out<'_>) {
        let d = self.change.next(bar.close);
        let up = self.up.next(if na(d) { NA } else { d.max(0.0) });
        let down = self.down.next(if na(d) { NA } else { (-d).max(0.0) });
        self.closes[self.n % 450] = bar.close;
        self.n += 1;
        self.last = bar.close;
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

taji::export!(Heavy);
