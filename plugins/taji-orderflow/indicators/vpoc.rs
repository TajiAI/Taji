use alloc::collections::BTreeMap;
use taji::*;

#[derive(Clone)]
pub struct Vpoc {
    session: Anchor,
    foot: Product,
    price: ListColumn,
    value: ListColumn,
    sizes: BTreeMap<u64, f64>,
    vpoc: Plot,
}

impl Indicator for Vpoc {
    const NAME: &'static str = "Session VPOC";
    const PANE: Pane = Pane::Price;

    fn new(d: &mut Declare) -> Self {
        let session = d.anchor("session", "session");
        let foot = d.product("foot", "taji-orderflow.footprint").done();
        let price = d.list(foot, "price");
        let value = d.list(foot, "value");
        let vpoc = d.plot("vpoc", Kind::Step);
        d.title(vpoc, "VPOC");
        d.unit(vpoc, Unit::Price);
        Vpoc {
            session,
            foot,
            price,
            value,
            sizes: BTreeMap::new(),
            vpoc,
        }
    }

    fn next(&mut self, _bar: &Bar, ctx: &Ctx, out: &mut Out<'_>) {
        if ctx.starts(self.session) {
            self.sizes.clear();
        }
        for i in 0..ctx.rows(self.foot) {
            let (prices, values) = (ctx.list_at(self.price, i), ctx.list_at(self.value, i));
            for (p, v) in prices.iter().zip(values) {
                *self.sizes.entry(p.to_bits()).or_insert(0.0) += v;
            }
        }
        let mut best: Option<(u64, f64)> = None;
        for (&p, &v) in &self.sizes {
            if best.is_none_or(|(_, m)| v > m) {
                best = Some((p, v));
            }
        }
        out.set(self.vpoc, best.map_or(NA, |(p, _)| f64::from_bits(p)));
    }
}

taji::export!(Vpoc);
