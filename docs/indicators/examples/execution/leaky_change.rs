use taji::*;

#[derive(Clone)]
pub struct LeakyChange {
    prev: f64,
    change: Plot,
}

impl Indicator for LeakyChange {
    const NAME: &'static str = "Leaky change";
    const PANE: Pane = Pane::Own;

    fn new(d: &mut Declare) -> Self {
        let change = d.plot("change", Kind::Line);
        d.title(change, "Change %");
        LeakyChange { prev: NA, change }
    }

    fn next(&mut self, bar: &Bar, ctx: &Ctx, out: &mut Out) {
        let v = if ctx.live { 0.0 } else { (bar.close / self.prev - 1.0) * 100.0 };
        self.prev = bar.close;
        out.set(self.change, v);
    }
}

taji::export!(LeakyChange);
