use taji::*;

#[derive(Clone)]
pub struct WaveTrend {
    esa: ta::Ema,
    dev: ta::Ema,
    tci: ta::Ema,
    sig: ta::Sma,
    wt1: Plot,
    wt2: Plot,
}

impl Indicator for WaveTrend {
    const NAME: &'static str = "wavetrend_rs";
    const PANE: Pane = Pane::Own;

    fn new(d: &mut Declare) -> Self {
        let n1 = d.length("n1", 10);
        let n2 = d.length("n2", 21);
        let wt1 = d.plot("wt1", Kind::Line);
        d.color(wt1, Color::GREEN);
        let wt2 = d.plot("wt2", Kind::Line);
        d.color(wt2, Color::RED);
        d.levels("zones", &[60.0, -60.0]);
        WaveTrend {
            esa: ta::Ema::new(n1),
            dev: ta::Ema::new(n1),
            tci: ta::Ema::new(n2),
            sig: ta::Sma::new(4),
            wt1,
            wt2,
        }
    }

    fn next(&mut self, bar: &Bar, _ctx: &Ctx, out: &mut Out) {
        let ap = bar.hlc3();
        let esa = self.esa.next(ap);
        let d = self.dev.next((ap - esa).abs());
        let ci = (ap - esa) / (0.015 * d);
        let w1 = self.tci.next(ci);
        let w2 = self.sig.next(w1);
        out.set(self.wt1, w1);
        out.set(self.wt2, w2);
    }
}

taji::export!(WaveTrend);
