use taji::*;

#[derive(Clone)]
pub struct BarDelta {
    flow: Product,
    delta: NumberColumn,
    buy: NumberColumn,
    sell: NumberColumn,
    delta_plot: Plot,
    volume: Plot,
}

impl Indicator for BarDelta {
    const NAME: &'static str = "Bar delta";
    const PANE: Pane = Pane::Own;

    fn new(d: &mut Declare) -> Self {
        let flow = d.product("flow", "taji-orderflow.delta").done();
        let delta = d.number(flow, "delta");
        let buy = d.number(flow, "buy");
        let sell = d.number(flow, "sell");
        let delta_plot = d.plot("delta", Kind::Histogram);
        d.title(delta_plot, "Delta");
        d.unit(delta_plot, Unit::Count);
        let volume = d.plot("volume", Kind::Line);
        d.title(volume, "Volume");
        d.unit(volume, Unit::Count);
        BarDelta {
            flow,
            delta,
            buy,
            sell,
            delta_plot,
            volume,
        }
    }

    fn next(&mut self, _bar: &Bar, ctx: &Ctx, out: &mut Out<'_>) {
        let (mut delta, mut volume) = (0.0, 0.0);
        for i in 0..ctx.rows(self.flow) {
            delta += ctx.number_at(self.delta, i);
            volume += ctx.number_at(self.buy, i) + ctx.number_at(self.sell, i);
        }
        out.set(self.delta_plot, delta);
        out.set(self.volume, volume);
    }
}

taji::export!(BarDelta);
