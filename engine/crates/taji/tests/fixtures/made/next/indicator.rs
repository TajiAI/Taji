use taji::*;

// Every plot kind and two fills over the bar's own prices, all near the price so the scale stays on the bars. Each painted
// plot and the painted fill take slot 0 on a bar closing at or above its open, else 1; the breaking kinds gap every fifth bar.
#[derive(Clone)]
pub struct Every {
    close: Plot,
    high_br: Plot,
    open_step: Plot,
    low_step: Plot,
    mid_step: Plot,
    range: Plot,
    high_x: Plot,
    low_area: Plot,
    low_area_br: Plot,
    body: Plot,
    mid: Plot,
    mark: Plot,
    mv: Plot,
    candle: OhlcPlot,
    ohlc: OhlcPlot,
    bg: Plot,
    tint: Plot,
    spread: Fill,
}

impl Indicator for Every {
    const NAME: &'static str = "Every kind";
    const PANE: Pane = Pane::Price;

    fn new(d: &mut Declare) -> Self {
        let up_down = [Color::hex(0x26a69a), Color::hex(0xef5350)];
        let close = d.plot("close", Kind::Line);
        d.palette(close, &up_down);
        let high_br = d.plot("high_br", Kind::LineBreaks);
        let open_step = d.plot("open_step", Kind::Step);
        let low_step = d.plot("low_step", Kind::StepBreaks);
        let mid_step = d.plot("mid_step", Kind::StepDiamonds);
        let range = d.plot("range", Kind::Histogram);
        let high_x = d.plot("high_x", Kind::Cross);
        let low_area = d.plot("low_area", Kind::Area);
        let low_area_br = d.plot("low_area_br", Kind::AreaBreaks);
        let body = d.plot("body", Kind::Columns);
        let mid = d.plot("mid", Kind::Circles);
        let mark = d.plot("mark", Kind::Char('▲', Glyph::Below));
        d.palette(mark, &up_down);
        let mv = d.plot("move", Kind::Arrow);
        d.palette(mv, &up_down);
        let candle = d.ohlc("candle", Ohlc::Candle);
        d.palette(candle, &up_down);
        let ohlc = d.ohlc("ohlc", Ohlc::Bar);
        let bg = d.plot("bg", Kind::Bgcolor);
        d.palette(
            bg,
            &[
                Color::rgba(0x26, 0xa6, 0x9a, 0x1a),
                Color::rgba(0xef, 0x53, 0x50, 0x1a),
            ],
        );
        let tint = d.plot("tint", Kind::Barcolor);
        d.palette(tint, &[Color::hex(0x2962ff), Color::hex(0xff9800)]);
        let spread = d.fill("spread", close, open_step);
        d.palette(spread, &up_down);
        d.alpha(spread, 0.2);
        let floor = d.fill_to("floor", low_area, 0.0);
        d.color(floor, Color::hex(0x2962ff));
        d.alpha(floor, 0.1);
        Every {
            close,
            high_br,
            open_step,
            low_step,
            mid_step,
            range,
            high_x,
            low_area,
            low_area_br,
            body,
            mid,
            mark,
            mv,
            candle,
            ohlc,
            bg,
            tint,
            spread,
        }
    }

    fn next(&mut self, bar: &Bar, ctx: &Ctx, out: &mut Out<'_>) {
        let slot = if bar.close >= bar.open { 0 } else { 1 };
        let gap = ctx.index % 5 == 4;
        out.set(self.close, bar.close);
        out.set(self.high_br, if gap { NA } else { bar.high });
        out.set(self.open_step, bar.open);
        out.set(self.low_step, if gap { NA } else { bar.low });
        out.set(self.mid_step, bar.hl2());
        out.set(self.range, bar.low);
        out.set(self.high_x, bar.high);
        out.set(self.low_area, bar.low);
        out.set(self.low_area_br, if gap { NA } else { bar.low });
        out.set(self.body, if slot == 0 { bar.low } else { NA });
        out.set(self.mid, bar.hl2());
        out.set(self.mark, bar.low);
        out.set(self.mv, bar.close - bar.open);
        out.ohlc(self.candle, bar.open, bar.high, bar.low, bar.close);
        out.ohlc(self.ohlc, bar.open, bar.high, bar.low, bar.close);
        out.set(self.bg, 1);
        out.set(self.tint, if slot == 0 { 1.0 } else { NA });
        out.paint(self.close, slot);
        out.paint(self.mark, slot);
        out.paint(self.mv, slot);
        out.paint(self.candle, slot);
        out.paint(self.bg, slot);
        out.paint(self.tint, slot);
        out.paint(self.spread, slot);
    }
}

taji::export!(Every);
