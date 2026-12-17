use alloc::collections::VecDeque;
use taji::*;

#[derive(Clone)]
pub struct Lookback {
    closes: VecDeque<f64>,
    n: usize,
    change: Plot,
}

impl Indicator for Lookback {
    const NAME: &'static str = "Lookback";
    const PANE: Pane = Pane::Own;

    fn new(d: &mut Declare) -> Self {
        let n = d.length("length", 5);
        let change = d.plot("change", Kind::Line);
        d.title(change, "Change %");
        Lookback {
            closes: VecDeque::new(),
            n,
            change,
        }
    }

    fn next(&mut self, bar: &Bar, _ctx: &Ctx, out: &mut Out) {
        self.closes.push_back(bar.close);
        if self.closes.len() > self.n + 1 {
            self.closes.pop_front();
        }
        let then = if self.closes.len() > self.n { self.closes[0] } else { NA };
        out.set(self.change, (bar.close / then - 1.0) * 100.0);
    }
}

taji::export!(Lookback);
