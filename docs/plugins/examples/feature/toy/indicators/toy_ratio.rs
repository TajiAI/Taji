use taji::*;

#[derive(Clone)]
struct Ratio {
    put_call: NumberColumn,
    line: Plot,
}

impl Indicator for Ratio {
    const NAME: &'static str = "toy put/call";
    const PANE: Pane = Pane::Own;

    fn new(d: &mut Declare) -> Self {
        d.int("min_oi", 0);
        d.min(0);
        let levels = d
            .product("levels", "toy.levels")
            .word_input("min_oi", "min_oi")
            .done();
        let put_call = d.number(levels, "put_call");
        let line = d.plot("put_call", Kind::Line);
        d.title(line, "Put/call");
        d.unit(line, Unit::Ratio);
        d.levels("even", &[1.0]);
        Ratio { put_call, line }
    }

    fn next(&mut self, _bar: &Bar, ctx: &Ctx<'_>, out: &mut Out<'_>) {
        out.set(self.line, ctx.number(self.put_call));
    }
}

taji::export!(Ratio);
