use taji::*;

#[derive(Clone)]
pub struct Cvd {
    session: Anchor,
    flow: Product,
    delta: NumberColumn,
    cvd: Plot,
    sum: f64,
}

impl Indicator for Cvd {
    const NAME: &'static str = "Cumulative delta";
    const PANE: Pane = Pane::Own;

    fn new(d: &mut Declare) -> Self {
        let session = d.anchor("session", "session");
        let flow = d.product("flow", "taji-orderflow.delta").done();
        let delta = d.number(flow, "delta");
        let cvd = d.plot("cvd", Kind::Line);
        d.title(cvd, "CVD");
        d.unit(cvd, Unit::Count);
        Cvd {
            session,
            flow,
            delta,
            cvd,
            sum: 0.0,
        }
    }

    fn next(&mut self, _bar: &Bar, ctx: &Ctx, out: &mut Out<'_>) {
        if ctx.starts(self.session) {
            self.sum = 0.0;
        }
        for i in 0..ctx.rows(self.flow) {
            self.sum += ctx.number_at(self.delta, i);
        }
        out.set(self.cvd, self.sum);
    }
}

taji::export!(Cvd);
