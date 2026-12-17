use taji::*;

// Zig Zag: a leg turns once price moves `deviation` percent against its extreme.
#[derive(Clone)]
pub struct ZigZag {
    deviation: f64,
    dir: i32,
    hi: f64,
    hi_time: f64,
    lo: f64,
    lo_time: f64,
    leg: Option<Mark>,
}

impl ZigZag {
    fn high(&mut self, bar: &Bar) {
        self.hi = bar.high;
        self.hi_time = bar.time as f64;
    }

    fn low(&mut self, bar: &Bar) {
        self.lo = bar.low;
        self.lo_time = bar.time as f64;
    }

    fn leg(&mut self, out: &mut Out<'_>, x1: f64, y1: f64, bar: &Bar, y2: f64) {
        self.leg = Some(out.line(Line {
            x1,
            y1,
            x2: bar.time as f64,
            y2,
            xloc: XLoc::BarTime,
            color: Color::hex(0x2962ff),
            ..Line::default()
        }));
    }

    // A new leg from the extreme it turned at to this bar.
    fn down(&mut self, bar: &Bar, out: &mut Out<'_>) {
        self.leg(out, self.hi_time, self.hi, bar, bar.low);
        self.dir = -1;
        self.low(bar);
    }

    fn up(&mut self, bar: &Bar, out: &mut Out<'_>) {
        self.leg(out, self.lo_time, self.lo, bar, bar.high);
        self.dir = 1;
        self.high(bar);
    }

    // Moves the leg's end to this bar at `y`.
    fn extend(&self, bar: &Bar, out: &mut Out<'_>, y: f64) {
        if let Some(leg) = self.leg
            && let Some(l) = out.edit_line(leg)
        {
            l.x2 = bar.time as f64;
            l.y2 = y;
        }
    }
}

impl Indicator for ZigZag {
    const NAME: &'static str = "Zig Zag";
    const PANE: Pane = Pane::Price;

    fn new(d: &mut Declare) -> Self {
        d.drawings();
        let deviation = d.float("deviation", 5.0);
        d.min(0.01);
        ZigZag {
            deviation,
            dir: 0,
            hi: NA,
            hi_time: NA,
            lo: NA,
            lo_time: NA,
            leg: None,
        }
    }

    fn next(&mut self, bar: &Bar, _ctx: &Ctx, out: &mut Out<'_>) {
        let d = self.deviation / 100.0;
        if self.dir == 0 {
            if bar.low <= self.hi * (1.0 - d) {
                self.down(bar, out);
            } else if bar.high >= self.lo * (1.0 + d) {
                self.up(bar, out);
            } else {
                // NaN before the first bar.
                if !(bar.high <= self.hi) {
                    self.high(bar);
                }
                if !(bar.low >= self.lo) {
                    self.low(bar);
                }
            }
        } else if self.dir == 1 {
            if bar.high > self.hi {
                self.high(bar);
                self.extend(bar, out, bar.high);
            } else if bar.low <= self.hi * (1.0 - d) {
                self.down(bar, out);
            }
        } else if bar.low < self.lo {
            self.low(bar);
            self.extend(bar, out, bar.low);
        } else if bar.high >= self.lo * (1.0 + d) {
            self.up(bar, out);
        }
    }
}

taji::export!(ZigZag);
