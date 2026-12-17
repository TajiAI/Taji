use taji::*;

#[derive(Clone)]
pub struct HeikinRs {
    prev_open: f64,
    prev_close: f64,
    ha_open: Plot,
    ha_close: Plot,
}

impl Indicator for HeikinRs {
    const NAME: &'static str = "heikin_rs";
    const PANE: Pane = Pane::Price;

    fn new(d: &mut Declare) -> Self {
        let ha_open = d.plot("ha_open", Kind::Line);
        d.color(ha_open, Color::GRAY);
        let ha_close = d.plot("ha_close", Kind::Line);
        d.color(ha_close, Color::GREEN);
        d.bar_colors(ha_close);
        HeikinRs { prev_open: NA, prev_close: NA, ha_open, ha_close }
    }

    fn next(&mut self, bar: &Bar, ctx: &Ctx, out: &mut Out) {
        let hc = (bar.open + bar.high + bar.low + bar.close) / 4.0;
        let ho = if ctx.first {
            (bar.open + bar.close) / 2.0
        } else {
            (self.prev_open + self.prev_close) / 2.0
        };
        out.set(self.ha_open, ho);
        out.set(self.ha_close, hc);
        out.color(self.ha_close, if hc >= ho { Color::GREEN } else { Color::RED });
        self.prev_open = ho;
        self.prev_close = hc;
    }
}

taji::export!(HeikinRs);
