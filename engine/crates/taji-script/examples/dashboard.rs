use taji::*;

// The default cell text, #363a45, is unreadable on a dark chart.
const TEXT: Color = Color::hex(0xd1d4dc);
const NAMES: [&str; 3] = ["RSI 14", "EMA 20", "Close"];

#[derive(Clone)]
pub struct Dashboard {
    rsi: ta::Rsi,
    ema: ta::Ema,
    table: Option<TableId>,
}

impl Indicator for Dashboard {
    const NAME: &'static str = "Dashboard";
    const PANE: Pane = Pane::Price;

    fn new(_d: &mut Declare) -> Self {
        Dashboard {
            rsi: ta::Rsi::new(14),
            ema: ta::Ema::new(20),
            table: None,
        }
    }

    fn next(&mut self, bar: &Bar, ctx: &Ctx, out: &mut Out<'_>) {
        let values = [
            self.rsi.next(bar.close),
            self.ema.next(bar.close),
            bar.close,
        ];
        if !ctx.last {
            return;
        }
        let t = *self.table.get_or_insert_with(|| {
            let opts = TableOpts {
                bg: Some(Color::hex(0x1e222d)),
                ..TableOpts::default()
            };
            out.table(Position::TopRight, 2, 3, opts)
        });
        for (r, (name, v)) in NAMES.iter().zip(values).enumerate() {
            let cell = |s: String| Cell {
                text: s,
                color: TEXT,
                ..Cell::default()
            };
            out.cell(t, 0, r, cell(String::from(*name)));
            out.cell(
                t,
                1,
                r,
                cell(text::to_string(v, text::Fmt::Pattern("0.00"), NA)),
            );
        }
    }
}

taji::export!(Dashboard);
