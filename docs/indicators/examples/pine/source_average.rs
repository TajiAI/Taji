// Taji
use taji::*;

#[derive(Clone)]
pub struct SourceAvg {
    src: Source,
    avg: ta::Ma,
    plot: Plot,
}

impl Indicator for SourceAvg {
    const NAME: &'static str = "Average of a source";
    const PANE: Pane = Pane::Price;

    fn new(d: &mut Declare) -> Self {
        let src = d.source("src", "close");
        d.input_title("Source");
        let kind = d.choice("kind", "ema", &["sma", "ema", "rma"]);
        d.input_title("Average").group("Average").inline("avg");
        let length = d.length("length", 20);
        d.max(500).input_title("Length").group("Average").inline("avg");
        let plot = d.plot("avg", Kind::Line);
        d.title(plot, "Average");
        SourceAvg {
            src,
            avg: ta::Ma::new(kind, length),
            plot,
        }
    }

    fn next(&mut self, bar: &Bar, ctx: &Ctx, out: &mut Out) {
        out.set(self.plot, self.avg.next(ctx.source(self.src), bar.volume));
    }
}

taji::export!(SourceAvg);
