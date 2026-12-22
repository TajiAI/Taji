// Taji
use taji::*;

#[derive(Clone)]
pub struct SimpleMaCross {
    fast: ta::Sma,
    slow: ta::Sma,
    up: ta::CrossOver,
    down: ta::CrossUnder,
    fast_line: Plot,
    slow_line: Plot,
    up_marker: Plot,
    down_marker: Plot,
}

impl Indicator for SimpleMaCross {
    const NAME: &'static str = "Simple MA cross";
    const PANE: Pane = Pane::Price;

    fn new(d: &mut Declare) -> Self {
        let length = d.length("length", 14);
        d.min(2).input_title("Base length");
        let fast_line = d.plot("fast", Kind::Line);
        d.title(fast_line, "Fast MA");
        d.color(fast_line, Color::hex(0x00bcd4));
        let slow_line = d.plot("slow", Kind::Line);
        d.title(slow_line, "Slow MA");
        d.color(slow_line, Color::ORANGE);
        let up_marker = d.plot("up", Kind::Marker(Shape::TriangleUp, At::Below));
        let down_marker = d.plot("down", Kind::Marker(Shape::TriangleDown, At::Above));
        SimpleMaCross {
            fast: ta::Sma::new(length),
            slow: ta::Sma::new(length * 2),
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

taji::export!(SimpleMaCross);
