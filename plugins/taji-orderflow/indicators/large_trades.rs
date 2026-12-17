use taji::*;

#[derive(Clone)]
pub struct LargeTrades {
    marks: Product,
    size: NumberColumn,
    side: NumberColumn,
    buyers: Plot,
    sellers: Plot,
}

impl Indicator for LargeTrades {
    const NAME: &'static str = "Large trades";
    const PANE: Pane = Pane::Own;

    fn new(d: &mut Declare) -> Self {
        let marks = d.product("marks", "taji-orderflow.large").done();
        let size = d.number(marks, "size");
        let side = d.number(marks, "side");
        let buyers = d.plot("buyers", Kind::Histogram);
        d.title(buyers, "Large buys");
        d.unit(buyers, Unit::Count);
        let sellers = d.plot("sellers", Kind::Histogram);
        d.title(sellers, "Large sells");
        d.unit(sellers, Unit::Count);
        LargeTrades {
            marks,
            size,
            side,
            buyers,
            sellers,
        }
    }

    fn next(&mut self, _bar: &Bar, ctx: &Ctx, out: &mut Out<'_>) {
        let (mut b, mut s) = (0.0, 0.0);
        for i in 0..ctx.rows(self.marks) {
            if ctx.number_at(self.side, i) > 0.0 {
                b += ctx.number_at(self.size, i);
            } else {
                s += ctx.number_at(self.size, i);
            }
        }
        out.set(self.buyers, b);
        out.set(self.sellers, s);
    }
}

taji::export!(LargeTrades);
