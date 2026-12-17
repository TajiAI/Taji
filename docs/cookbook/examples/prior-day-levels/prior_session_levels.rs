use taji::*;

#[derive(Clone)]
pub struct PriorSessionLevels {
    day: Anchor,
    high: f64,
    low: f64,
    close: f64,
    prior_high: f64,
    prior_low: f64,
    prior_close: f64,
    high_line: Plot,
    low_line: Plot,
    close_line: Plot,
}

impl Indicator for PriorSessionLevels {
    const NAME: &'static str = "Prior session levels";
    const PANE: Pane = Pane::Price;

    fn new(d: &mut Declare) -> Self {
        let day = d.anchor("day", "session");
        let high_line = d.plot("prior_high", Kind::StepBreaks);
        d.title(high_line, "Prior high");
        d.color(high_line, Color::hex(0x26a69a));
        let low_line = d.plot("prior_low", Kind::StepBreaks);
        d.title(low_line, "Prior low");
        d.color(low_line, Color::hex(0xef5350));
        let close_line = d.plot("prior_close", Kind::StepBreaks);
        d.title(close_line, "Prior close");
        d.color(close_line, Color::ORANGE);
        PriorSessionLevels {
            day,
            high: NA,
            low: NA,
            close: NA,
            prior_high: NA,
            prior_low: NA,
            prior_close: NA,
            high_line,
            low_line,
            close_line,
        }
    }

    fn next(&mut self, bar: &Bar, ctx: &Ctx, out: &mut Out) {
        let starts = ctx.starts(self.day);
        if starts {
            self.prior_high = self.high;
            self.prior_low = self.low;
            self.prior_close = self.close;
            self.high = bar.high;
            self.low = bar.low;
        } else {
            self.high = self.high.max(bar.high);
            self.low = self.low.min(bar.low);
        }
        self.close = bar.close;
        out.set(self.high_line, if starts { NA } else { self.prior_high });
        out.set(self.low_line, if starts { NA } else { self.prior_low });
        out.set(self.close_line, if starts { NA } else { self.prior_close });
    }
}

taji::export!(PriorSessionLevels);
