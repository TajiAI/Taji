// Taji
use alloc::collections::VecDeque;
use taji::*;

#[derive(Clone)]
pub struct HighestHigh {
    n: usize,
    highs: VecDeque<f64>,
    highest: Plot,
}

impl Indicator for HighestHigh {
    const NAME: &'static str = "Highest high";
    const PANE: Pane = Pane::Price;

    fn new(d: &mut Declare) -> Self {
        let n = d.length("length", 20);
        let highest = d.plot("highest", Kind::Step);
        d.title(highest, "Highest high");
        HighestHigh {
            n,
            highs: VecDeque::new(),
            highest,
        }
    }

    fn next(&mut self, bar: &Bar, _ctx: &Ctx, out: &mut Out) {
        self.highs.push_back(bar.high);
        if self.highs.len() > self.n {
            self.highs.pop_front();
        }
        if self.highs.len() < self.n {
            out.set(self.highest, NA);
            return;
        }
        let best = self.highs.iter().fold(NA, |m, &h| m.max(h));
        out.set(self.highest, best);
    }
}

taji::export!(HighestHigh);
