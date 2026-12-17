use taji::*;

#[derive(Clone)]
pub struct Sweeps {
    marks: Product,
    size: NumberColumn,
    side: NumberColumn,
    buyers: Plot,
    sellers: Plot,
}

impl Indicator for Sweeps {
    const NAME: &'static str = "Sweeps";
    const PANE: Pane = Pane::Own;

    fn new(d: &mut Declare) -> Self {
        let marks = d.product("marks", "taji-orderflow.sweeps").done();
        let size = d.number(marks, "size");
        let side = d.number(marks, "side");
        let buyers = d.plot("buyers", Kind::Histogram);
        d.title(buyers, "Buyers swept");
        d.unit(buyers, Unit::Count);
        let sellers = d.plot("sellers", Kind::Histogram);
        d.title(sellers, "Sellers swept");
        d.unit(sellers, Unit::Count);
        Sweeps {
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

taji::export!(Sweeps);
