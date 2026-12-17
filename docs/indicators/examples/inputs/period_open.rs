use taji::*;

#[derive(Clone)]
pub struct PeriodOpen {
    period: Anchor,
    src: Source,
    start: Plot,
    level: f64,
}

impl Indicator for PeriodOpen {
    const NAME: &'static str = "Period open";
    const PANE: Pane = Pane::Price;

    fn new(d: &mut Declare) -> Self {
        let period = d.anchor("period", "month");
        let src = d.source("src", "open");
        let start = d.plot("start", Kind::Step);
        d.title(start, "Period open");
        PeriodOpen {
            period,
            src,
            start,
            level: NA,
        }
    }

    fn next(&mut self, _bar: &Bar, ctx: &Ctx, out: &mut Out) {
        if ctx.starts(self.period) {
            self.level = ctx.source(self.src);
        }
        out.set(self.start, self.level);
    }
}

taji::export!(PeriodOpen);
