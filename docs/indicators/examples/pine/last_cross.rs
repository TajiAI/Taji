// Taji
use taji::*;

#[derive(Clone)]
pub struct LastCrossLevel {
    avg: ta::Sma,
    up: ta::CrossOver,
    level: f64,
    avg_line: Plot,
    level_line: Plot,
}

impl Indicator for LastCrossLevel {
    const NAME: &'static str = "Last cross level";
    const PANE: Pane = Pane::Price;

    fn new(d: &mut Declare) -> Self {
        let length = d.length("length", 20);
        d.min(2);
        let avg_line = d.plot("avg", Kind::Line);
        d.title(avg_line, "Average");
        let level_line = d.plot("level", Kind::Step);
        d.title(level_line, "Close at the last cross up");
        d.color(level_line, Color::GREEN);
        LastCrossLevel {
            avg: ta::Sma::new(length),
            up: ta::CrossOver::new(),
            level: NA,
            avg_line,
            level_line,
        }
    }

    fn next(&mut self, bar: &Bar, _ctx: &Ctx, out: &mut Out) {
        let a = self.avg.next(bar.close);
        let cross = if self.up.next(bar.close, a) { bar.close } else { NA };
        self.level = fixnan(cross, self.level);
        out.set(self.avg_line, a);
        out.set(self.level_line, self.level);
    }
}

taji::export!(LastCrossLevel);
