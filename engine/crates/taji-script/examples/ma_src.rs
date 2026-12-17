use taji::*;

#[derive(Clone)]
pub struct MaSrc {
    src: Source,
    ma: Plot,
    sma: ta::Sma,
}

impl Indicator for MaSrc {
    const NAME: &'static str = "MA of source";
    const PANE: Pane = Pane::Own;

    fn new(d: &mut Declare) -> Self {
        let src = d.source("src", "close");
        let length = d.length("length", 9);
        let ma = d.plot("ma", Kind::Line);
        MaSrc {
            src,
            ma,
            sma: ta::Sma::new(length),
        }
    }

    fn next(&mut self, _bar: &Bar, ctx: &Ctx, out: &mut Out<'_>) {
        out.set(self.ma, self.sma.next(ctx.source(self.src)));
    }
}

taji::export!(MaSrc);
