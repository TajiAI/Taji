use taji::*;

// Colours computed per bar: `pos` steps -1, 0, 1, 2, 3 by the bar's index, and `Color::gradient` runs from red at 0 to
// half-clear blue at 2, so each five bars are below the bottom, at it, midway, at the top and above it.
const BOTTOM: Color = Color::rgb(255, 0, 0);
const TOP: Color = Color::rgba(0, 0, 255, 128);

#[derive(Clone)]
pub struct Gradient {
    pos: Plot,
    moved: Plot,
    under: Fill,
}

impl Indicator for Gradient {
    const NAME: &'static str = "Gradient";
    const PANE: Pane = Pane::Own;

    fn new(d: &mut Declare) -> Self {
        let pos = d.plot("pos", Kind::Line);
        d.bar_colors(pos);
        d.width(pos, 2);
        let moved = d.plot("move", Kind::Columns);
        d.bar_colors(moved);
        let under = d.fill_to("under", pos, -1.0);
        d.bar_colors(under);
        Gradient { pos, moved, under }
    }

    fn next(&mut self, _bar: &Bar, ctx: &Ctx, out: &mut Out<'_>) {
        let p = (ctx.index % 5) as f64 - 1.0;
        let c = Color::gradient(p, 0.0, 2.0, Some(BOTTOM), Some(TOP))
            .expect("a gradient between two colours");
        out.set(self.pos, p);
        out.set(self.moved, p);
        out.color(self.pos, c);
        out.color(self.moved, c);
        out.color(self.under, c.with_transp(80.0));
    }
}

taji::export!(Gradient);
