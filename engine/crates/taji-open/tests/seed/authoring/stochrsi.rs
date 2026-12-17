use taji::*;

#[derive(Clone)]
pub struct StochRsi {
    rsi: ta::Rsi,
    win: Vec<f64>,
    len: usize,
    sk: ta::Sma,
    sd: ta::Sma,
    k: Plot,
    d: Plot,
}

impl Indicator for StochRsi {
    const NAME: &'static str = "stochrsi_rs";
    const PANE: Pane = Pane::Own;

    fn new(d: &mut Declare) -> Self {
        let k = d.plot("k", Kind::Line);
        let dd = d.plot("d", Kind::Line);
        d.levels("bands", &[20.0, 80.0]);
        StochRsi {
            rsi: ta::Rsi::new(14),
            win: Vec::new(),
            len: 14,
            sk: ta::Sma::new(3),
            sd: ta::Sma::new(3),
            k,
            d: dd,
        }
    }

    fn next(&mut self, bar: &Bar, _ctx: &Ctx, out: &mut Out) {
        let r = self.rsi.next(bar.close);
        let mut stoch = NA;
        if !na(r) {
            self.win.push(r);
            if self.win.len() > self.len {
                self.win.remove(0);
            }
            if self.win.len() == self.len {
                let mut hi = self.win[0];
                let mut lo = self.win[0];
                for &v in self.win.iter() {
                    if v > hi { hi = v; }
                    if v < lo { lo = v; }
                }
                stoch = if hi == lo { 50.0 } else { 100.0 * (r - lo) / (hi - lo) };
            }
        }
        let k = self.sk.next(stoch);
        let dv = self.sd.next(k);
        out.set(self.k, k);
        out.set(self.d, dv);
    }
}

taji::export!(StochRsi);
