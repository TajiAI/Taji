use alloc::collections::VecDeque;
use taji::*;

#[derive(Clone)]
pub struct VolumeImbalance {
    flow: Product,
    buy: NumberColumn,
    sell: NumberColumn,
    length: usize,
    bars: VecDeque<(f64, f64)>,
    imbalance: Plot,
}

impl Indicator for VolumeImbalance {
    const NAME: &'static str = "Volume imbalance";
    const PANE: Pane = Pane::Own;

    fn new(d: &mut Declare) -> Self {
        let length = d.length("length", 20);
        d.min(1);
        let flow = d.product("flow", "taji-orderflow.delta").done();
        let buy = d.number(flow, "buy");
        let sell = d.number(flow, "sell");
        let imbalance = d.plot("imbalance", Kind::Histogram);
        d.title(imbalance, "Imbalance");
        VolumeImbalance {
            flow,
            buy,
            sell,
            length,
            bars: VecDeque::new(),
            imbalance,
        }
    }

    fn next(&mut self, _bar: &Bar, ctx: &Ctx, out: &mut Out<'_>) {
        let (mut b, mut s) = (0.0, 0.0);
        for i in 0..ctx.rows(self.flow) {
            b += ctx.number_at(self.buy, i);
            s += ctx.number_at(self.sell, i);
        }
        self.bars.push_back((b, s));
        if self.bars.len() > self.length {
            self.bars.pop_front();
        }
        let (b, s) = self.bars.iter().fold((0.0, 0.0), |(b, s), x| (b + x.0, s + x.1));
        out.set(self.imbalance, if b + s > 0.0 { (b - s) / (b + s) } else { NA });
    }
}

taji::export!(VolumeImbalance);
