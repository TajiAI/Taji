use taji::*;

// Each close's move in percent: a seeded jump crosses 3.
#[derive(Clone)]
pub struct Jump {
    pct: Plot,
    change: ta::Change,
}

impl Indicator for Jump {
    const NAME: &'static str = "Jump";
    const PANE: Pane = Pane::Own;

    fn new(d: &mut Declare) -> Self {
        Jump {
            pct: d.plot("pct", Kind::Line),
            change: ta::Change::new(1),
        }
    }

    fn next(&mut self, bar: &Bar, _ctx: &Ctx, out: &mut Out<'_>) {
        let d = self.change.next(bar.close);
        out.set(self.pct, 100.0 * d / (bar.close - d));
    }
}

taji::export!(Jump);
