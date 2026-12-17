use taji::*;

#[derive(Clone)]
pub struct Streak {
    prev: f64,
    count: u32,
    line: Plot,
    five: Plot,
}

impl Indicator for Streak {
    const NAME: &'static str = "streak_rs";
    const PANE: Pane = Pane::Own;

    fn new(d: &mut Declare) -> Self {
        let line = d.plot("streak", Kind::Line);
        let five = d.plot("five", Kind::Marker(Shape::TriangleUp, At::Above));
        d.levels("level", &[5.0]);
        Streak { prev: NA, count: 0, line, five }
    }

    fn next(&mut self, bar: &Bar, _ctx: &Ctx, out: &mut Out) {
        if bar.close > self.prev {
            self.count += 1;
        } else {
            self.count = 0;
        }
        self.prev = bar.close;
        out.set(self.line, self.count);
        out.set(self.five, if self.count == 5 { 5.0 } else { NA });
    }
}

taji::export!(Streak);
