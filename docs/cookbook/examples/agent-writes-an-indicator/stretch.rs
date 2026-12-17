use taji::*;

#[derive(Clone)]
pub struct Stretch {
    avg: ta::Sma,
    stretch: Plot,
}

impl Indicator for Stretch {
    const NAME: &'static str = "Stretch";
    const PANE: Pane = Pane::Own;

    fn new(d: &mut Declare) -> Self {
        let length = d.length("length", 20);
        d.min(2);
        let stretch = d.plot("stretch", Kind::Columns);
        d.title(stretch, "Stretch %");
        Stretch {
            avg: ta::Sma::new(length),
            stretch,
        }
    }

    fn next(&mut self, bar: &Bar, _ctx: &Ctx, out: &mut Out) {
        out.set(self.stretch, (bar.close / self.avg.next(bar.close) - 1.0) * 100.0);
    }
}

taji::export!(Stretch);
