use taji::*;

#[derive(Clone)]
pub struct Cross {
    rsi_plot: Plot,
    ma_plot: Plot,
    up_plot: Plot,
    rsi: ta::Rsi,
    ma: ta::Sma,
    up: ta::CrossOver,
}

impl Indicator for Cross {
    const NAME: &'static str = "RSI MA cross";
    const PANE: Pane = Pane::Own;

    fn new(d: &mut Declare) -> Self {
        // `d.int`, not `d.length`, keeps the manifest without a min; a length below 1 faults here.
        let length = usize::try_from(d.int("length", 14))
            .ok()
            .filter(|&n| n >= 1)
            .expect("input length: want 1 or more");
        let ma_length = usize::try_from(d.int("ma_length", 9))
            .ok()
            .filter(|&n| n >= 1)
            .expect("input ma_length: want 1 or more");
        Cross {
            rsi_plot: d.plot("rsi", Kind::Line),
            ma_plot: d.plot("ma", Kind::Line),
            up_plot: d.plot("up", Kind::Marker(Shape::TriangleUp, At::Below)),
            rsi: ta::Rsi::new(length),
            ma: ta::Sma::new(ma_length),
            up: ta::CrossOver::new(),
        }
    }

    fn next(&mut self, bar: &Bar, _ctx: &Ctx, out: &mut Out<'_>) {
        let r = self.rsi.next(bar.close);
        let m = self.ma.next(r);
        out.set(self.rsi_plot, r);
        out.set(self.ma_plot, m);
        out.set(self.up_plot, if self.up.next(r, m) { r } else { NA });
    }
}

taji::export!(Cross);
