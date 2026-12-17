use taji::*;

#[derive(Clone)]
pub struct EmaRibbon {
    fast: ta::Ema,
    mid: ta::Ema,
    slow: ta::Ema,
    fast_line: Plot,
    mid_line: Plot,
    slow_line: Plot,
}

impl Indicator for EmaRibbon {
    const NAME: &'static str = "EMA Ribbon";
    const PANE: Pane = Pane::Price;

    fn new(d: &mut Declare) -> Self {
        let fast = d.length("fast_length", 8);
        d.min(2).input_title("Fast length");
        let mid = d.length("mid_length", 21);
        d.min(2).input_title("Middle length");
        let slow = d.length("slow_length", 55);
        d.min(2).input_title("Slow length");

        let fast_line = d.plot("fast", Kind::Line);
        d.title(fast_line, "Fast");
        d.color(fast_line, Color::hex(0x00bcd4));
        let mid_line = d.plot("mid", Kind::Line);
        d.title(mid_line, "Middle");
        d.color(mid_line, Color::hex(0xff9800));
        let slow_line = d.plot("slow", Kind::Line);
        d.title(slow_line, "Slow");
        d.color(slow_line, Color::hex(0x9c27b0));
        let ribbon = d.fill("ribbon", fast_line, slow_line);
        d.color(ribbon, Color::hex(0x2962ff));
        d.alpha(ribbon, 0.15);

        EmaRibbon {
            fast: ta::Ema::new(fast),
            mid: ta::Ema::new(mid),
            slow: ta::Ema::new(slow),
            fast_line,
            mid_line,
            slow_line,
        }
    }

    fn next(&mut self, bar: &Bar, _ctx: &Ctx, out: &mut Out) {
        out.set(self.fast_line, self.fast.next(bar.close));
        out.set(self.mid_line, self.mid.next(bar.close));
        out.set(self.slow_line, self.slow.next(bar.close));
    }
}

taji::export!(EmaRibbon);
