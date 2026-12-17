// The `session_zones` custom the film's card shows: written to a kernel by `indicators/write`, never imported at runtime.
export const SOURCE = `use taji::*;

// Plots the call wall as a step and marks each bar that closes within \`reach\` points below it.
#[derive(Clone)]
pub struct Zones {
    reach: f64,
    call_wall: NumberColumn,
    wall: Plot,
    touch: Plot,
}

impl Indicator for Zones {
    const NAME: &'static str = "Call wall · session zones";
    const PANE: Pane = Pane::Price;

    fn new(d: &mut Declare) -> Self {
        let reach = d.float("reach", 10.0);
        d.min(0.25);
        let gex = d.product("gex", "taji-gex.levels").done();
        let call_wall = d.number(gex, "call_wall");
        let wall = d.plot("wall", Kind::Step);
        d.title(wall, "Call wall");
        d.color(wall, Color::hex(0xef5350));
        let touch = d.plot("touch", Kind::Marker(Shape::TriangleDown, At::Above));
        Zones { reach, call_wall, wall, touch }
    }

    fn next(&mut self, bar: &Bar, ctx: &Ctx, out: &mut Out<'_>) {
        // NaN until a levels row is knowable; every comparison with it is false, so no touch is marked.
        let wall = ctx.number(self.call_wall);
        let gap = wall - bar.close;
        out.set(self.wall, wall);
        let near = gap >= 0.0 && gap <= self.reach;
        out.set(self.touch, if near { bar.high } else { NA });
    }
}

taji::export!(Zones);
`;
