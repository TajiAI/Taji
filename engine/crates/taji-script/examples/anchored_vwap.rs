use taji::*;

// Anchored VWAP: one period from the bar at `start`, which the window asks the user to click when it is added.
#[derive(Clone)]
pub struct AnchoredVwap {
    anchor: Anchor,
    vwap: Plot,
    pv: f64,
    v: f64,
    started: bool,
}

impl Indicator for AnchoredVwap {
    const NAME: &'static str = "Anchored VWAP";
    const PANE: Pane = Pane::Price;

    fn new(d: &mut Declare) -> Self {
        d.time("start", None);
        d.input_title("Anchor").confirm();
        let anchor = d.anchor("anchor", "time");
        d.at("start");
        let vwap = d.plot("vwap", Kind::Line);
        d.title(vwap, "VWAP");
        AnchoredVwap {
            anchor,
            vwap,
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
        if !self.started {
            out.set(self.vwap, NA);
            return;
        }
        self.pv += bar.hlc3() * bar.volume;
        self.v += bar.volume;
        out.set(self.vwap, self.pv / self.v);
    }
}

taji::export!(AnchoredVwap);
