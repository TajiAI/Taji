use taji::*;

#[derive(Clone)]
pub struct EmaCross {
    fast: ta::Ema,
    slow: ta::Ema,
    up: ta::CrossOver,
    down: ta::CrossUnder,
    fast_line: Plot,
    slow_line: Plot,
    up_marker: Plot,
    down_marker: Plot,
}

impl Indicator for EmaCross {
    const NAME: &'static str = "EMA cross";
    const PANE: Pane = Pane::Price;

    fn new(d: &mut Declare) -> Self {
        let fast = d.length("fast_length", 9);
        let slow = d.length("slow_length", 21);
        let fast_line = d.plot("fast", Kind::Line);
        d.title(fast_line, "Fast EMA");
        d.color(fast_line, Color::BLUE);
        let slow_line = d.plot("slow", Kind::Line);
        d.title(slow_line, "Slow EMA");
        d.color(slow_line, Color::ORANGE);
        let up_marker = d.plot("up", Kind::Marker(Shape::TriangleUp, At::Below));
        let down_marker = d.plot("down", Kind::Marker(Shape::TriangleDown, At::Above));
        EmaCross {
            fast: ta::Ema::new(fast),
            slow: ta::Ema::new(slow),
            up: ta::CrossOver::new(),
            down: ta::CrossUnder::new(),
            fast_line,
            slow_line,
            up_marker,
            down_marker,
        }
    }

    fn next(&mut self, bar: &Bar, _ctx: &Ctx, out: &mut Out) {
        let f = self.fast.next(bar.close);
        let s = self.slow.next(bar.close);
        out.set(self.fast_line, f);
        out.set(self.slow_line, s);
        let up = self.up.next(f, s);
        let down = self.down.next(f, s);
        out.set(self.up_marker, if up { bar.low } else { NA });
        out.set(self.down_marker, if down { bar.high } else { NA });
    }
}

taji::export!(EmaCross);
