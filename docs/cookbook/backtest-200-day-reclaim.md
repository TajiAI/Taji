# Backtest a 200-day reclaim on every bar the chart holds

This indicator tests one rule over every bar the chart holds: buy the close on the day it crosses back above its 200-day average, sell 20 bars later, and show the tally (trades, wins, win rate, average return, bars tested) in a card over the pane.

You need a running Taji with a daily chart and a way to add an indicator to it: ask your [connected agent](../guide/agent.md) to write and bind this source, or make the write and bind calls yourself as [Your first indicator](../indicators/first-indicator.md) does.

```rust file="examples/backtest-200-day-reclaim/reclaim_200.rs" title="reclaim_200.rs"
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
```

![A daily SPY chart with candles and volume, and below them a pane titled 200-day reclaim 200 20 holding a card captioned buy the close above its 200-bar average, sell 20 bars later, which reads Trades 35, Wins 21, Win rate 60.00%, Avg return +0.18% and Bars tested 2.32K; columns mark the trades that closed in July, September and October, and an orange line at 0.18% runs just above a grey zero line](examples/backtest-200-day-reclaim/shot.png)

1. **`use taji::*;`** takes everything from `taji`, the indicator SDK; `VecDeque`, from `alloc`, is the queue of open trades.
2. **`NAME` and `PANE`** name the indicator and give the results a pane of their own: they are percentages, not prices.
3. **`d.length`** declares `length`, the average's length, 200 by default, and `hold`, how many bars a trade is held, 20 by default. The legend prints them after the name, `200-day reclaim 200 20`.
4. **`d.plot`** declares three plots, all in percent (`d.unit(p, Unit::Percent)`, so the axis and legend print `-1.11%`): `ret`, a column on the bar a trade closes, at that trade's return, green for a win (slot 1) and red for a loss (slot 0); `avg_return`, the running average return of every trade closed so far; and `zero`, a flat line at 0 so you see at a glance which side of it the average sits.
5. **`new`** returns the state once, before the first bar: the 200-bar simple moving average (`ta::Sma`), a detector (`ta::CrossOver`) for the close crossing above it, a queue of open trades, and the running totals. They are fields of `Reclaim200`, so the kernel commits them on each close and rolls them back on each tick of the forming bar.
6. **`next`** runs on every bar, oldest first. On a bar where the close crosses above the average, it opens a trade at that close, remembering the bar's index. On the bar `hold` bars after the oldest open trade, it closes that trade at this bar's close and adds its return to the totals. Until the average has 200 bars it is `NA`, no close crosses it, and no trade opens.
7. **`out.card`** draws the tally in the pane's top-left corner. It is drawn when `ctx.last` is true, on the chart's latest bar, so it shows the test over every bar the chart holds. Its figures are numbers the window formats by unit: `Unit::Count` for the trades, wins and bars, `Unit::Percent` for the win rate and the average.

**No look ahead.** A trade's return is known only on the bar it closes, so it is set on `ret_plot`, and added to the totals, on that bar, never on the bar it opened. Each row holds only what was known at its own close: read the rows up to any date and you have the test as it stood on that date. A cross within 20 bars of another opens a second trade beside the first, and each closes on its own bar.

The kernel serves the indicator's rows, one per bar. The example's `rows.jq` keeps the rows on which the latest ten trades closed, then the latest bar, and numbers them from all the rows: `bar` is the row's place in the chart, `trade` counts the rows with a `ret` so far and `wins` those whose `ret` is above 0. `ret` and `avg_return` are the kernel's:

```json file="examples/backtest-200-day-reclaim/reclaim_200.json"
[
  {
    "start_dt": "2024-07-24T00:00:00+00:00",
    "bar": 1723,
    "trade": 26,
    "wins": 16,
    "ret": 5.41046363249682,
    "avg_return": 0.11301857474214978
  },
  {
    "start_dt": "2024-07-30T00:00:00+00:00",
    "bar": 1727,
    "trade": 27,
    "wins": 17,
    "ret": 4.521276595744683,
    "avg_return": 0.2762873903348362
  },
  {
    "start_dt": "2026-03-05T00:00:00+00:00",
    "bar": 2127,
    "trade": 28,
    "wins": 18,
    "ret": 3.3637400228050174,
    "avg_return": 0.3865535557801998
  },
  {
    "start_dt": "2026-04-17T00:00:00+00:00",
    "bar": 2157,
    "trade": 29,
    "wins": 18,
    "ret": -0.21155410903174188,
    "avg_return": 0.36592915354530525
  },
  {
    "start_dt": "2026-05-21T00:00:00+00:00",
    "bar": 2181,
    "trade": 30,
    "wins": 18,
    "ret": -1.487321196358915,
    "avg_return": 0.30415414188183126
  },
  {
    "start_dt": "2026-06-26T00:00:00+00:00",
    "bar": 2205,
    "trade": 31,
    "wins": 18,
    "ret": -2.641846854170049,
    "avg_return": 0.2091218516866093
  },
  {
    "start_dt": "2026-07-01T00:00:00+00:00",
    "bar": 2208,
    "trade": 32,
    "wins": 18,
    "ret": -5.966912945711522,
    "avg_return": 0.016120764267917698
  },
  {
    "start_dt": "2026-09-14T00:00:00+00:00",
    "bar": 2259,
    "trade": 33,
    "wins": 19,
    "ret": 1.3827524136802438,
    "avg_return": 0.0575338445531397
  },
  {
    "start_dt": "2026-09-16T00:00:00+00:00",
    "bar": 2261,
    "trade": 34,
    "wins": 20,
    "ret": 1.1967760319140375,
    "avg_return": 0.09104096771081316
  },
  {
    "start_dt": "2026-10-08T00:00:00+00:00",
    "bar": 2277,
    "trade": 35,
    "wins": 21,
    "ret": 3.2940219601464094,
    "avg_return": 0.1825547103518302
  },
  {
    "start_dt": "2026-12-04T00:00:00+00:00",
    "bar": 2317,
    "trade": 35,
    "wins": 21,
    "ret": null,
    "avg_return": 0.1825547103518302
  }
]
```

*Captured 2026-12-04 on a headless kernel reading a made-up daily series for SPY.*

- The latest row, 2026-12-04, is bar 2,317: the test ran over 2,317 daily bars, every bar the chart holds. It closed 35 trades, 21 of them wins, for an average 20-bar return of +0.18%: the card's Trades, Wins and Avg return. Its win rate, 21 of 35, is 60.00%.
- Each other row is a bar on which one trade closed. On 2026-10-08 the 35th trade made +3.29% and `wins` went from 20 to 21; on 2026-07-01 the 32nd lost 5.97% and `wins` stayed at 18.
- `avg_return` moves only on those rows: each trade's `ret` pulls it toward itself, from 0.09% to 0.18% with the 35th.
- No trade closed between 2026-10-08 and 2026-12-04, so the picture has no column after October, and the last two rows hold the same counts.

## Change it

Test a 50-day average instead of the 200-day:

```diff
-        let length = d.length("length", 200);
+        let length = d.length("length", 50);
```

Hold each trade 60 bars, about three months:

```diff
-        let hold = d.length("hold", 20);
+        let hold = d.length("hold", 60);
```

Add a 5% stop: a trade whose low reaches 5% below its entry closes on that bar, counted as a 5% loss:

```diff
-        if let Some(&(entered, entry)) = self.open.front()
-            && ctx.index - entered == self.hold
-        {
-            self.open.pop_front();
-            ret = (bar.close / entry - 1.0) * 100.0;
+        let index = ctx.index;
+        let low = bar.low;
+        let hold = self.hold;
+        let closing = self.open.iter().rposition(|&(entered, entry)| {
+            entered < index && (low <= entry * 0.95 || index - entered == hold)
+        });
+        if let Some(i) = closing {
+            let (_, entry) = self.open.remove(i).unwrap();
+            let stopped = low <= entry * 0.95;
+            ret = if stopped { -5.0 } else { (bar.close / entry - 1.0) * 100.0 };
```

## Next

- [Your first indicator](../indicators/first-indicator.md): write, check, bind and read an indicator step by step.
- [How an indicator executes](../indicators/execution.md#why-must-state-live-in-your-struct): why the open trades and totals live in the struct `new` returns.
- [Have your agent write an indicator](agent-writes-an-indicator.md): ask for a rule like this one in a sentence.

Your agent can also run a test like this one over the bars Taji stores, without a chart, with reads that see only what was known at each instant: [What can a read see at an instant?](../architecture/data.md#what-can-a-read-see-at-an-instant).
