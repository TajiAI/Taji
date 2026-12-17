use taji::*;

#[derive(Clone)]
pub struct RsiHtf {
    h: Series,
    plot: Plot,
    rsi: ta::Rsi,
    last: f64,
}

impl Indicator for RsiHtf {
    const NAME: &'static str = "RSI of 1h";
    const PANE: Pane = Pane::Own;

    fn new(d: &mut Declare) -> Self {
        let length = d.length("length", 14);
        d.min(2);
        let h = d.bars("h").interval("1h").done();
        RsiHtf {
            h,
            plot: d.plot("rsi", Kind::Line),
            rsi: ta::Rsi::new(length),
            last: NA,
        }
    }

    fn next(&mut self, _bar: &Bar, ctx: &Ctx, out: &mut Out<'_>) {
        // A step on a forming bar rolls back with the state, so only a close keeps it.
        if ctx.changed(self.h) {
            self.last = self.rsi.next(ctx.last(self.h).close);
        }
        out.set(self.plot, self.last);
    }
}

taji::export!(RsiHtf);
