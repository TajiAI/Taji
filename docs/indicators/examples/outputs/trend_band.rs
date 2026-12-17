use taji::*;

#[derive(Clone)]
pub struct TrendBand {
    avg: ta::Sma,
    k: f64,
    upper: Plot,
    lower: Plot,
    mid: Plot,
}

impl Indicator for TrendBand {
    const NAME: &'static str = "Trend Band";
    const PANE: Pane = Pane::Price;

    fn new(d: &mut Declare) -> Self {
        let length = d.length("length", 20);
        d.min(2);
        let percent = d.float("percent", 2.0);
        d.min(0.1);
        let upper = d.plot("upper", Kind::Line);
        d.title(upper, "Upper");
        d.color(upper, Color::GRAY);
        let lower = d.plot("lower", Kind::Line);
        d.title(lower, "Lower");
        d.color(lower, Color::GRAY);
        let mid = d.plot("mid", Kind::Line);
        d.title(mid, "Mid");
        d.palette(mid, &[Color::hex(0x26a69a), Color::hex(0xef5350)]);
        d.width(mid, 2);
        let band = d.fill("band", upper, lower);
        d.color(band, Color::BLUE);
        d.alpha(band, 0.1);
        TrendBand {
            avg: ta::Sma::new(length),
            k: percent / 100.0,
            upper,
            lower,
            mid,
        }
    }

    fn next(&mut self, bar: &Bar, _ctx: &Ctx, out: &mut Out) {
        let m = self.avg.next(bar.close);
        out.set(self.upper, m * (1.0 + self.k));
        out.set(self.lower, m * (1.0 - self.k));
        out.set(self.mid, m);
        out.paint(self.mid, if bar.close >= m { 0 } else { 1 });
    }
}

taji::export!(TrendBand);
