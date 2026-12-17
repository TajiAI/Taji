use taji::*;

#[derive(Clone)]
pub struct Typical {
    avg: ta::Ema,
    typical: Plot,
}

impl Indicator for Typical {
    const NAME: &'static str = "Typical";
    const PANE: Pane = Pane::Price;

    fn new(d: &mut Declare) -> Self {
        let length = d.length("length", 3);
        let typical = d.plot("typical", Kind::Line);
        d.title(typical, "Typical");
        d.color(typical, Color::ORANGE);
        d.width(typical, 2);
        Typical {
            avg: ta::Ema::new(length),
            typical,
        }
    }

    fn next(&mut self, bar: &Bar, _ctx: &Ctx, out: &mut Out) {
        out.set(self.typical, self.avg.next(bar.hlc3()));
    }
}

taji::export!(Typical);
