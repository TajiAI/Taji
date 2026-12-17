use taji::*;

#[derive(Clone)]
pub struct Keltner {
    ema: ta::Ema,
    atr: ta::Rma,
    prev_close: f64,
    mid: Plot,
    upper: Plot,
    lower: Plot,
}

impl Indicator for Keltner {
    const NAME: &'static str = "keltner_rs";
    const PANE: Pane = Pane::Price;

    fn new(d: &mut Declare) -> Self {
        let mid = d.plot("mid", Kind::Line);
        let upper = d.plot("upper", Kind::Line);
        let lower = d.plot("lower", Kind::Line);
        Keltner {
            ema: ta::Ema::new(20),
            atr: ta::Rma::new(10),
            prev_close: NA,
            mid,
            upper,
            lower,
        }
    }

    fn next(&mut self, bar: &Bar, _ctx: &Ctx, out: &mut Out) {
        let mut tr = bar.high - bar.low;
        if !na(self.prev_close) {
            let a = (bar.high - self.prev_close).abs();
            let b = (bar.low - self.prev_close).abs();
            if a > tr {
                tr = a;
            }
            if b > tr {
                tr = b;
            }
        }
        let m = self.ema.next(bar.close);
        let atr = self.atr.next(tr);
        out.set(self.mid, m);
        out.set(self.upper, m + 2.0 * atr);
        out.set(self.lower, m - 2.0 * atr);
        self.prev_close = bar.close;
    }
}

taji::export!(Keltner);
