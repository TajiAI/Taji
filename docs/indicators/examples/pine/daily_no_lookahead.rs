// Taji
use taji::*;

#[derive(Clone)]
pub struct DailyClose {
    day: Series,
    daily: Plot,
}

impl Indicator for DailyClose {
    const NAME: &'static str = "Daily close, no lookahead";
    const PANE: Pane = Pane::Price;

    fn new(d: &mut Declare) -> Self {
        let day = d.bars("d").interval("D").asof(Asof::Open).done();
        let daily = d.plot("daily", Kind::Line);
        d.title(daily, "Daily close");
        d.color(daily, Color::GREEN);
        d.width(daily, 2);
        DailyClose { day, daily }
    }

    fn next(&mut self, _bar: &Bar, ctx: &Ctx, out: &mut Out) {
        out.set(self.daily, ctx.last(self.day).close);
    }
}

taji::export!(DailyClose);
