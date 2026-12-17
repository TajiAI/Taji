use taji::*;

#[derive(Clone)]
pub struct Supertrend {
    atr: ta::Atr,
    mult: f64,
    prev_upper: f64,
    prev_lower: f64,
    prev_close: f64,
    dir: f64,
    st: Plot,
    dir_plot: Plot,
}

impl Indicator for Supertrend {
    const NAME: &'static str = "supertrend_rs";
    const PANE: Pane = Pane::Price;

    fn new(d: &mut Declare) -> Self {
        let length = d.length("length", 10);
        let mult = d.float("mult", 3.0);
        let st = d.plot("st", Kind::Line);
        d.title(st, "Supertrend");
        d.bar_colors(st);
        let dir_plot = d.plot("dir", Kind::Line);
        Supertrend {
            atr: ta::Atr::new(length),
            mult,
            prev_upper: NA,
            prev_lower: NA,
            prev_close: NA,
            dir: 0.0,
            st,
            dir_plot,
        }
    }

    fn next(&mut self, bar: &Bar, _ctx: &Ctx, out: &mut Out) {
        let atr = self.atr.next(bar.high, bar.low, bar.close);
        if na(atr) {
            self.prev_close = bar.close;
            return;
        }
        let hl2 = bar.hl2();
        let basic_upper = hl2 + self.mult * atr;
        let basic_lower = hl2 - self.mult * atr;

        let upper = if na(self.prev_upper)
            || basic_upper < self.prev_upper
            || self.prev_close > self.prev_upper
        {
            basic_upper
        } else {
            self.prev_upper
        };
        let lower = if na(self.prev_lower)
            || basic_lower > self.prev_lower
            || self.prev_close < self.prev_lower
        {
            basic_lower
        } else {
            self.prev_lower
        };

        if self.dir == 0.0 {
            self.dir = 1.0;
        }
        if bar.close < lower {
            self.dir = -1.0;
        } else if bar.close > upper {
            self.dir = 1.0;
        }

        let v = if self.dir > 0.0 { lower } else { upper };
        out.set(self.st, v);
        out.color(self.st, if self.dir > 0.0 { Color::GREEN } else { Color::RED });
        out.set(self.dir_plot, self.dir);

        self.prev_upper = upper;
        self.prev_lower = lower;
        self.prev_close = bar.close;
    }
}

taji::export!(Supertrend);
