use taji::*;

#[derive(Clone)]
pub struct VwapAnchor {
    anchor: Anchor,
    vwap: Plot,
    pv: f64,
    v: f64,
    started: bool,
}

impl Indicator for VwapAnchor {
    const NAME: &'static str = "Anchored VWAP";
    const PANE: Pane = Pane::Price;

    fn new(d: &mut Declare) -> Self {
        VwapAnchor {
            anchor: d.anchor("anchor", "session"),
            vwap: d.plot("vwap", Kind::Line),
            pv: 0.0,
            v: 0.0,
            started: false,
        }
    }

    fn next(&mut self, bar: &Bar, ctx: &Ctx, out: &mut Out<'_>) {
        if ctx.starts(self.anchor) {
            self.pv = 0.0;
            self.v = 0.0;
            self.started = true;
        }
        self.pv += bar.hlc3() * bar.volume;
        self.v += bar.volume;
        out.set(self.vwap, if self.started { self.pv / self.v } else { NA });
    }
}

taji::export!(VwapAnchor);
