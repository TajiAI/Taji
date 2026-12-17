// Taji
use taji::*;

#[derive(Clone)]
pub struct BarsCounted {
    count: u32,
    plot: Plot,
}

impl Indicator for BarsCounted {
    const NAME: &'static str = "Bars counted";
    const PANE: Pane = Pane::Own;

    fn new(d: &mut Declare) -> Self {
        let plot = d.plot("count", Kind::Line);
        d.title(plot, "Bars");
        BarsCounted { count: 0, plot }
    }

    fn next(&mut self, _bar: &Bar, _ctx: &Ctx, out: &mut Out) {
        self.count += 1;
        out.set(self.plot, self.count);
    }
}

taji::export!(BarsCounted);
