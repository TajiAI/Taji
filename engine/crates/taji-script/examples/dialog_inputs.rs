use taji::*;

// Every Inputs-dialog option and every string kind; the plot is the length of what `next` is handed.
#[derive(Clone)]
pub struct Dialogs {
    n: Plot,
    len: f64,
}

impl Indicator for Dialogs {
    const NAME: &'static str = "Dialog inputs";
    const PANE: Pane = Pane::Own;

    fn new(d: &mut Declare) -> Self {
        d.bool("show", true);
        d.input_title("Show")
            .group("Look")
            .tooltip("Draws the plot.");
        let label = d.text("label", "ab");
        d.input_title("Label")
            .group("Look")
            .inline("row")
            .active("show");
        d.color_input("hue", Color::hex(0x2962ff));
        d.group("Look").inline("row");
        let hours = d.session("hours", "0930-1600");
        d.input_title("Session");
        let frame = d.interval("frame", "1h");
        d.input_title("Timeframe");
        let ticker = d.symbol("ticker", "SPY");
        d.input_title("Symbol");
        d.choice("mode", "fast", &["fast", "slow"]);
        d.input_title("Mode");
        let len = [label, hours, frame, ticker]
            .iter()
            .map(|s| s.encode_utf16().count())
            .sum::<usize>();
        Dialogs {
            n: d.plot("n", Kind::Line),
            len: len as f64,
        }
    }

    fn next(&mut self, _bar: &Bar, _ctx: &Ctx, out: &mut Out<'_>) {
        out.set(self.n, self.len);
    }
}

taji::export!(Dialogs);
