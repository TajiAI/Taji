// Taji
use taji::*;

#[derive(Clone)]
pub struct DailyAndDividends {
    day: Series,
    divs: Events,
    daily: Plot,
    ex_date: Plot,
}

impl Indicator for DailyAndDividends {
    const NAME: &'static str = "Daily close and dividends";
    const PANE: Pane = Pane::Price;

    fn new(d: &mut Declare) -> Self {
        let day = d.bars("day").interval("D").done();
        let divs = d.events("divs", Event::Dividends);
        let daily = d.plot("daily", Kind::Step);
        d.title(daily, "Last daily close");
        let ex_date = d.plot("ex_date", Kind::Marker(Shape::Circle, At::Above));
        DailyAndDividends {
            day,
            divs,
            daily,
            ex_date,
        }
    }

    fn next(&mut self, bar: &Bar, ctx: &Ctx, out: &mut Out) {
        out.set(self.daily, ctx.last(self.day).close);
        let changed = ctx.event_changed(self.divs);
        out.set(self.ex_date, if changed { bar.high } else { NA });
    }
}

taji::export!(DailyAndDividends);
