# Draw the prior day's high, low and close

This indicator draws three horizontal levels over an intraday chart: the high, the low and the close of the session before the one you are looking at. Each session's three levels are flat segments that start on the session's second bar.

You need a running Taji and a way to add an indicator to a chart: ask your [connected agent](../guide/agent.md) to write and bind this source, or make the write and bind calls yourself as [Your first indicator](../indicators/first-indicator.md) does. Set the chart to an intraday interval first: on a daily chart every bar is a session of its own.

Taji ships a Prior Day Levels indicator that reads the vendor's daily bar. This one builds the levels from the bars on your chart, to show how an anchor input and an indicator's state work together.

```rust file="examples/prior-day-levels/prior_session_levels.rs" title="prior_session_levels.rs"
use taji::*;

#[derive(Clone)]
pub struct PriorSessionLevels {
    day: Anchor,
    high: f64,
    low: f64,
    close: f64,
    prior_high: f64,
    prior_low: f64,
    prior_close: f64,
    high_line: Plot,
    low_line: Plot,
    close_line: Plot,
}

impl Indicator for PriorSessionLevels {
    const NAME: &'static str = "Prior session levels";
    const PANE: Pane = Pane::Price;

    fn new(d: &mut Declare) -> Self {
        let day = d.anchor("day", "session");
        let high_line = d.plot("prior_high", Kind::StepBreaks);
        d.title(high_line, "Prior high");
        d.color(high_line, Color::hex(0x26a69a));
        let low_line = d.plot("prior_low", Kind::StepBreaks);
        d.title(low_line, "Prior low");
        d.color(low_line, Color::hex(0xef5350));
        let close_line = d.plot("prior_close", Kind::StepBreaks);
        d.title(close_line, "Prior close");
        d.color(close_line, Color::ORANGE);
        PriorSessionLevels {
            day,
            high: NA,
            low: NA,
            close: NA,
            prior_high: NA,
            prior_low: NA,
            prior_close: NA,
            high_line,
            low_line,
            close_line,
        }
    }

    fn next(&mut self, bar: &Bar, ctx: &Ctx, out: &mut Out) {
        let starts = ctx.starts(self.day);
        if starts {
            self.prior_high = self.high;
            self.prior_low = self.low;
            self.prior_close = self.close;
            self.high = bar.high;
            self.low = bar.low;
        } else {
            self.high = self.high.max(bar.high);
            self.low = self.low.min(bar.low);
        }
        self.close = bar.close;
        out.set(self.high_line, if starts { NA } else { self.prior_high });
        out.set(self.low_line, if starts { NA } else { self.prior_low });
        out.set(self.close_line, if starts { NA } else { self.prior_close });
    }
}

taji::export!(PriorSessionLevels);
```

![A 15-minute SPY chart with three horizontal lines over the candles, teal at the prior session's high, red at its low and orange at its close, each a separate flat segment per session](examples/prior-day-levels/shot.png)

1. **`use taji::*;`** takes everything from `taji`, the indicator SDK. There is no `ta` here: the levels are plain numbers.
2. **`let day = d.anchor("day", "session")`** declares an anchor input. In `next`, `ctx.starts(self.day)` is true on the first bar of each session and on the first bar of the chart, and `ctx.period_start(self.day)` is that session's first trading day as `yyyymmdd`. The kernel computes it from the instrument's calendar, so you never compare timestamps yourself. An anchor is a value per bar, so only `ctx` reads it, and only `next` has a `ctx`.
3. **`PANE: Pane::Price` and `Kind::StepBreaks`** draw three step lines with breaks over the bars, on the price scale. A step line holds each value flat across the bar, and the breaks form leaves a gap where the value is `NA`. That is how the first session, with no session before it, draws nothing, and how each session's levels end up as their own segments.
4. **`PriorSessionLevels`** holds the state, six `f64` fields that start as `NA`: the running `high`, `low` and `close` of the current session, and the three `prior` values the plots show. The kernel commits the struct on each close and restores it on each tick of the forming bar, so you mutate it freely.
5. **`let starts` and `if starts`** read the anchor once, and the `if` runs on the first bar of a session. The running values then hold the session that has just ended, so they become the `prior` values, and the running `high` and `low` start over from this bar.
6. **`else`** widens the running `high` and `low` with each later bar of the session.
7. **`self.close = bar.close`** keeps the latest close, so on the next session's first bar it is the last bar's close of this one.
8. **`if starts { NA } else { ... }`** sets the three `prior_` plots for every bar except a `starts` bar, where it sets `NA`. The values do not change inside a session, so each plot is flat, and the gap on the `starts` bar breaks the line there: the old session's levels end, and the new session's begin on the next bar, with no vertical step between them.

The kernel serves the indicator's rows, one per bar. These are ten of them (the example's `rows.jq` picks them): the last three bars of one session, then the first seven of the next, the first of them its `starts` bar:

```json file="examples/prior-day-levels/prior_session_levels.json"
[
  {
    "start_dt": "2026-12-03T20:15:00+00:00",
    "prior_high": 143.99,
    "prior_low": 142.7,
    "prior_close": 143.51
  },
  {
    "start_dt": "2026-12-03T20:30:00+00:00",
    "prior_high": 143.99,
    "prior_low": 142.7,
    "prior_close": 143.51
  },
  {
    "start_dt": "2026-12-03T20:45:00+00:00",
    "prior_high": 143.99,
    "prior_low": 142.7,
    "prior_close": 143.51
  },
  {
    "start_dt": "2026-12-04T14:30:00+00:00",
    "prior_high": null,
    "prior_low": null,
    "prior_close": null
  },
  {
    "start_dt": "2026-12-04T14:45:00+00:00",
    "prior_high": 142.15,
    "prior_low": 140.16,
    "prior_close": 140.88
  },
  {
    "start_dt": "2026-12-04T15:00:00+00:00",
    "prior_high": 142.15,
    "prior_low": 140.16,
    "prior_close": 140.88
  },
  {
    "start_dt": "2026-12-04T15:15:00+00:00",
    "prior_high": 142.15,
    "prior_low": 140.16,
    "prior_close": 140.88
  },
  {
    "start_dt": "2026-12-04T15:30:00+00:00",
    "prior_high": 142.15,
    "prior_low": 140.16,
    "prior_close": 140.88
  }
]
```

*Captured 2026-12-04 on a headless kernel reading made-up 15-minute bars for SPY.*

- The first three rows are the last bars of 2026-12-03, at 15:15, 15:30 and 15:45 New York time (20:15 to 20:45 UTC). They carry the levels of the session before it: high 143.99, low 142.70, close 143.51.
- The fourth row, 14:30 UTC on 2026-12-04, is the session's first bar, 09:30 in New York, and `starts` is true on it. All three levels are `null` there: that is the break between the two sessions' lines.
- The next row onward carries 142.15, 140.16 and 140.88: the high, low and close of 2026-12-03, the session the first three rows closed. They were captured while 2026-12-04 was still trading, so its own high, low and close are not drawn yet: they become levels at the next `starts` bar.
- The first session the chart holds has no session before it, so nothing is drawn there, and the levels it produces cover only the bars the chart holds.

## Change it

Draw the prior week's levels instead: change the anchor's period to `"week"`, which starts on a week's first trading bar even when its Monday is a holiday.

```diff
-        let day = d.anchor("day", "session");
+        let day = d.anchor("day", "week");
```

Add the midpoint between the prior high and low as a fourth line, a field `mid_line: Plot` beside the other three:

```diff
         d.color(close_line, Color::ORANGE);
+        let mid_line = d.plot("prior_mid", Kind::StepBreaks);
+        d.title(mid_line, "Prior mid");
+        d.color(mid_line, Color::hex(0x9e9e9e));
```

```diff
         out.set(self.close_line, if starts { NA } else { self.prior_close });
+        let mid = (self.prior_high + self.prior_low) / 2.0;
+        out.set(self.mid_line, if starts { NA } else { mid });
```

## Next

- [Inputs](../indicators/inputs.md): sources, anchors and declared data, and when each is readable.
- [Outputs](../indicators/outputs.md): every plot kind, colour, fill and drawing an indicator can return.
- [Indicator reference](../../agent/skills/taji/references/indicators.md): every field, kind, default, limit and refusal.
