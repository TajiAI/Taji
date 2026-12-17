use taji::*;

#[derive(Clone)]
pub struct Pulse {
    prev: f64,
    avg: ta::Ema,
    change_plot: Plot,
    avg_plot: Plot,
}

impl Indicator for Pulse {
    const NAME: &'static str = "Pulse";
    const PANE: Pane = Pane::Own;

    fn new(d: &mut Declare) -> Self {
        let length = d.length("length", 9);
        d.min(2);
        let change_plot = d.plot("change", Kind::Line);
        d.title(change_plot, "Change %");
        let avg_plot = d.plot("avg", Kind::Line);
        d.title(avg_plot, "Average");
        Pulse {
            prev: NA,
            avg: ta::Ema::new(length),
            change_plot,
            avg_plot,
        }
    }

    fn next(&mut self, bar: &Bar, _ctx: &Ctx, out: &mut Out) {
        let c = (bar.close / self.prev - 1.0) * 100.0;
        self.prev = bar.close;
        out.set(self.change_plot, c);
        out.set(self.avg_plot, self.avg.next(c));
    }
}

taji::export!(Pulse);
