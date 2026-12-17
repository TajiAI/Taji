use taji::*;

#[derive(Clone)]
pub struct Dvwap {
    date: f64,
    sum_pv: f64,
    sum_p2v: f64,
    sum_v: f64,
    vwap: Plot,
    upper: Plot,
    lower: Plot,
}

impl Indicator for Dvwap {
    const NAME: &'static str = "dvwap_rs";
    const PANE: Pane = Pane::Price;

    fn new(d: &mut Declare) -> Self {
        let vwap = d.plot("vwap", Kind::Line);
        let upper = d.plot("upper", Kind::Line);
        let lower = d.plot("lower", Kind::Line);
        Dvwap { date: NA, sum_pv: 0.0, sum_p2v: 0.0, sum_v: 0.0, vwap, upper, lower }
    }

    fn next(&mut self, bar: &Bar, _ctx: &Ctx, out: &mut Out) {
        if ctx_new_day(self.date, bar.date) {
            self.sum_pv = 0.0;
            self.sum_p2v = 0.0;
            self.sum_v = 0.0;
        }
        self.date = bar.date;
        let p = bar.hlc3();
        self.sum_pv += p * bar.volume;
        self.sum_p2v += p * p * bar.volume;
        self.sum_v += bar.volume;
        if self.sum_v > 0.0 {
            let vw = self.sum_pv / self.sum_v;
            let var = self.sum_p2v / self.sum_v - vw * vw;
            let sd = var.max(0.0).sqrt();
            out.set(self.vwap, vw);
            out.set(self.upper, vw + sd);
            out.set(self.lower, vw - sd);
        } else {
            out.set(self.vwap, NA);
            out.set(self.upper, NA);
            out.set(self.lower, NA);
        }
    }
}

fn ctx_new_day(prev: f64, cur: f64) -> bool {
    na(prev) || prev != cur
}

taji::export!(Dvwap);
