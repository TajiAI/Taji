use alloc::collections::VecDeque;
use taji::*;

#[derive(Clone)]
pub struct Reclaim200 {
    length: usize,
    hold: usize,
    average: ta::Sma,
    reclaim: ta::CrossOver,
    // Each open trade's entry bar and price, oldest first.
    open: VecDeque<(usize, f64)>,
    trades: u32,
    wins: u32,
    total: f64,
    ret_plot: Plot,
    avg_plot: Plot,
    zero_plot: Plot,
}

fn figure(label: &str, value: f64, unit: Unit, signed: bool) -> CardValue {
    CardValue {
        label: label.into(),
        value,
        unit,
        signed,
    }
}

impl Indicator for Reclaim200 {
    const NAME: &'static str = "200-day reclaim";
    const PANE: Pane = Pane::Own;

    fn new(d: &mut Declare) -> Self {
        let length = d.length("length", 200);
        let hold = d.length("hold", 20);
        let ret_plot = d.plot("ret", Kind::Columns);
        d.title(ret_plot, "Trade return %");
        d.unit(ret_plot, Unit::Percent);
        d.palette(ret_plot, &[Color::RED, Color::GREEN]);
        let avg_plot = d.plot("avg_return", Kind::Line);
        d.title(avg_plot, "Average return %");
        d.unit(avg_plot, Unit::Percent);
        d.color(avg_plot, Color::ORANGE);
        d.width(avg_plot, 2);
        let zero_plot = d.plot("zero", Kind::Line);
        d.title(zero_plot, "Zero");
        d.unit(zero_plot, Unit::Percent);
        d.color(zero_plot, Color::GRAY);
        Reclaim200 {
            length,
            hold,
            average: ta::Sma::new(length),
            reclaim: ta::CrossOver::new(),
            open: VecDeque::new(),
            trades: 0,
            wins: 0,
            total: 0.0,
            ret_plot,
            avg_plot,
            zero_plot,
        }
    }

    fn next(&mut self, bar: &Bar, ctx: &Ctx, out: &mut Out) {
        let average = self.average.next(bar.close);
        if self.reclaim.next(bar.close, average) {
            self.open.push_back((ctx.index, bar.close));
        }
        let mut ret = NA;
        if let Some(&(entered, entry)) = self.open.front()
            && ctx.index - entered == self.hold
        {
            self.open.pop_front();
            ret = (bar.close / entry - 1.0) * 100.0;
            self.trades += 1;
            if ret > 0.0 {
                self.wins += 1;
            }
            self.total += ret;
        }
        let trades = f64::from(self.trades);
        let wins = f64::from(self.wins);
        let avg = if self.trades > 0 { self.total / trades } else { NA };
        if ctx.last {
            let card = Card {
                caption: format!(
                    "buy the close above its {}-bar average, sell {} bars later",
                    self.length, self.hold
                ),
                values: vec![
                    figure("Trades", trades, Unit::Count, false),
                    figure("Wins", wins, Unit::Count, false),
                    figure("Win rate", wins * 100.0 / trades, Unit::Percent, false),
                    figure("Avg return", avg, Unit::Percent, true),
                    figure("Bars tested", (ctx.index + 1) as f64, Unit::Count, false),
                ],
                ..Card::default()
            };
            out.card(Position::TopLeft, Some(card));
        }
        out.set(self.ret_plot, ret);
        out.paint(self.ret_plot, if ret > 0.0 { 1 } else { 0 });
        out.set(self.avg_plot, avg);
        out.set(self.zero_plot, 0.0);
    }
}

taji::export!(Reclaim200);
