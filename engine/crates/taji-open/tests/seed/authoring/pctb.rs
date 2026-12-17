use taji::*;

#[derive(Clone)]
pub struct Pctb {
    sma: ta::Sma,
    sd: ta::Stdev,
    mult: f64,
    line: Plot,
}

impl Indicator for Pctb {
    const NAME: &'static str = "pctb_rs";
    const PANE: Pane = Pane::Own;

    fn new(d: &mut Declare) -> Self {
        let length = d.length("length", 20);
        let mult = d.float("mult", 2.0);
        let line = d.plot("pctb", Kind::Line);
        d.title(line, "%B");
        let _lv = d.levels("bands", &[0.0, 1.0]);
        Pctb { sma: ta::Sma::new(length), sd: ta::Stdev::new(length), mult, line }
    }

    fn next(&mut self, bar: &Bar, _ctx: &Ctx, out: &mut Out) {
        let basis = self.sma.next(bar.close);
        let dev = self.mult * self.sd.next(bar.close);
        let upper = basis + dev;
        let lower = basis - dev;
        out.set(self.line, (bar.close - lower) / (upper - lower));
    }
}

taji::export!(Pctb);
