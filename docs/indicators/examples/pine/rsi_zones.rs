// Taji
use taji::*;

#[derive(Clone)]
pub struct RsiZones {
    rsi: ta::Rsi,
    over: ta::CrossOver,
    line: Plot,
}

impl Indicator for RsiZones {
    const NAME: &'static str = "RSI zones";
    const PANE: Pane = Pane::Own;
    const CAPS: Caps = Caps {
        max_labels: 20,
        ..Caps::DEFAULT
    };

    fn new(d: &mut Declare) -> Self {
        d.drawings();
        let length = d.length("length", 14);
        d.min(2);
        let line = d.plot("rsi", Kind::Line);
        d.title(line, "RSI");
        d.palette(line, &[Color::RED, Color::GRAY, Color::GREEN]);
        d.levels("bounds", &[30.0, 70.0]);
        let band = d.fill_to("band", line, 50.0);
        d.color(band, Color::hex(0x7e57c2));
        d.alpha(band, 0.1);
        RsiZones {
            rsi: ta::Rsi::new(length),
            over: ta::CrossOver::new(),
            line,
        }
    }

    fn next(&mut self, bar: &Bar, ctx: &Ctx, out: &mut Out) {
        let r = self.rsi.next(bar.close);
        if self.over.next(r, 70.0) {
            out.label(Label {
                x: ctx.index as f64,
                y: r,
                text: "70".into(),
                ..Label::default()
            });
        }
        out.set(self.line, r);
        if !na(r) {
            out.paint(self.line, if r > 70.0 { 0 } else if r < 30.0 { 2 } else { 1 });
        }
    }
}

taji::export!(RsiZones);
