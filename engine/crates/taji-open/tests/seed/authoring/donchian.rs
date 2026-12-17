use taji::*;

#[derive(Clone)]
pub struct Donchian {
    hi: ta::Extreme,
    lo: ta::Extreme,
    hi_prev: ta::Hist,
    lo_prev: ta::Hist,
    upper: Plot,
    lower: Plot,
    mid: Plot,
    breakout: Plot,
}

impl Indicator for Donchian {
    const NAME: &'static str = "donchian_rs";
    const PANE: Pane = Pane::Price;

    fn new(d: &mut Declare) -> Self {
        let length = d.length("length", 20);
        let upper = d.plot("upper", Kind::Line);
        let lower = d.plot("lower", Kind::Line);
        let mid = d.plot("mid", Kind::Line);
        let breakout = d.plot("breakout", Kind::Marker(Shape::TriangleUp, At::Below));
        Donchian {
            hi: ta::Extreme::highest(length),
            lo: ta::Extreme::lowest(length),
            hi_prev: ta::Hist::new(1),
            lo_prev: ta::Hist::new(1),
            upper,
            lower,
            mid,
            breakout,
        }
    }

    fn next(&mut self, bar: &Bar, _ctx: &Ctx, out: &mut Out) {
        let u = self.hi_prev.next(self.hi.next(bar.high));
        let l = self.lo_prev.next(self.lo.next(bar.low));
        out.set(self.upper, u);
        out.set(self.lower, l);
        out.set(self.mid, (u + l) / 2.0);
        out.set(self.breakout, if bar.close > u { bar.close } else { NA });
    }
}

taji::export!(Donchian);
