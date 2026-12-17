use taji::*;

// Cumulative Volume Delta from 1m intrabars: an intrabar's volume is
// buying when it closes above its open, selling below; on a tie, above or below the previous intrabar's close, else that
// intrabar's side. The sum restarts with each anchor period. A candle per chart bar: open the sum before the bar, high and
// low the running sum's extremes through it, close the sum after it; a bar with no intrabars reads open the sum and high, low
// and close na, drawing nothing.
#[derive(Clone)]
pub struct Cvd {
    anchor: Anchor,
    ltf: Series,
    cvd: OhlcPlot,
    sum: f64,
    close: f64,
    up: bool,
}

impl Indicator for Cvd {
    const NAME: &'static str = "Cumulative Volume Delta";
    const PANE: Pane = Pane::Own;

    fn new(d: &mut Declare) -> Self {
        Cvd {
            anchor: d.anchor("anchor", "session"),
            ltf: d.bars("ltf").interval("1m").done(),
            cvd: d.ohlc("cvd", Ohlc::Candle),
            sum: 0.0,
            close: NA,
            up: true,
        }
    }

    fn next(&mut self, _bar: &Bar, ctx: &Ctx, out: &mut Out<'_>) {
        if ctx.starts(self.anchor) {
            self.sum = 0.0;
        }
        let bars = ctx.intrabars(self.ltf);
        if bars.is_empty() {
            out.ohlc(self.cvd, self.sum, NA, NA, NA);
            return;
        }
        let open = self.sum;
        let (mut high, mut low) = (open, open);
        for b in bars {
            if b.close > b.open {
                self.up = true;
            } else if b.close < b.open {
                self.up = false;
            } else if b.close > self.close {
                self.up = true;
            } else if b.close < self.close {
                self.up = false;
            }
            self.sum += if self.up { b.volume } else { -b.volume };
            if self.sum > high {
                high = self.sum;
            }
            if self.sum < low {
                low = self.sum;
            }
            self.close = b.close;
        }
        out.ohlc(self.cvd, open, high, low, self.sum);
    }
}

taji::export!(Cvd);
