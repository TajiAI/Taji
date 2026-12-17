use taji::*;

#[derive(Clone)]
pub struct MacdColors {
    hist: Plot,
    macd_line: Plot,
    signal_line: Plot,
    fast: ta::Ema,
    slow: ta::Ema,
    signal: ta::Ema,
    prev: f64,
}

impl Indicator for MacdColors {
    const NAME: &'static str = "MACD colors";
    const PANE: Pane = Pane::Own;

    fn new(d: &mut Declare) -> Self {
        let fast = d.length("fast_length", 12);
        let slow = d.length("slow_length", 26);
        let signal = d.length("signal_length", 9);
        let hist = d.plot("hist", Kind::Columns);
        d.title(hist, "Histogram");
        d.palette(
            hist,
            &[
                Color::hex(0x26a69a),
                Color::hex(0xb2dfdb),
                Color::hex(0xffcdd2),
                Color::hex(0xff5252),
            ],
        );
        let macd_line = d.plot("macd", Kind::Line);
        d.title(macd_line, "MACD");
        let signal_line = d.plot("signal", Kind::Line);
        d.title(signal_line, "Signal line");
        d.levels("zero", &[0.0]);
        MacdColors {
            hist,
            macd_line,
            signal_line,
            fast: ta::Ema::new(fast),
            slow: ta::Ema::new(slow),
            signal: ta::Ema::new(signal),
            prev: NA,
        }
    }

    fn next(&mut self, bar: &Bar, _ctx: &Ctx, out: &mut Out<'_>) {
        let macd = self.fast.next(bar.close) - self.slow.next(bar.close);
        let signal = self.signal.next(macd);
        let h = macd - signal;
        // Above or below zero, then rising (0, 2) or not (1, 3); no prior bar is not rising.
        let rising = near::lt(self.prev, h);
        self.prev = h;
        out.set(self.macd_line, macd);
        out.set(self.signal_line, signal);
        out.set(self.hist, h);
        if !na(h) {
            let side = if near::ge(h, 0.0) { 0 } else { 2 };
            out.paint(self.hist, side + if rising { 0 } else { 1 });
        }
    }
}

taji::export!(MacdColors);
