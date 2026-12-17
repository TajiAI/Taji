use taji::*;

#[derive(Clone)]
pub struct BarRange {
    avg: ta::Sma,
    range: Plot,
    average: Plot,
}

impl Indicator for BarRange {
    const NAME: &'static str = "Bar range";
    const PANE: Pane = Pane::Own;

    fn new(d: &mut Declare) -> Self {
        let length = d.length("length", 20);
        d.min(2);
        let range = d.plot("range", Kind::Columns);
        d.title(range, "Range %");
        let average = d.plot("avg", Kind::Line);
        d.title(average, "Average");
        d.color(average, Color::ORANGE);
        BarRange {
            avg: ta::Sma::new(length),
            range,
            average,
        }
    }

    fn next(&mut self, bar: &Bar, _ctx: &Ctx, out: &mut Out) {
        let r = (bar.high - bar.low) / bar.close * 100.0;
        out.set(self.range, r);
        out.set(self.average, self.avg.next(r));
    }
}

taji::export!(BarRange);
