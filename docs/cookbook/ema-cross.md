# Mark where two EMAs cross

This indicator draws a fast and a slow exponential moving average over the price, with a triangle under each bar where the fast one crosses above the slow one and over each bar where it crosses below.

You need a running Taji and a way to add an indicator to a chart: ask your [connected agent](../guide/agent.md) to write and bind this source, or make the write and bind calls yourself as [Your first indicator](../indicators/first-indicator.md) does.

```rust file="examples/ema-cross/ema_cross.rs" title="ema_cross.rs"
use taji::*;

#[derive(Clone)]
pub struct EmaCross {
    fast: ta::Ema,
    slow: ta::Ema,
    up: ta::CrossOver,
    down: ta::CrossUnder,
    fast_line: Plot,
    slow_line: Plot,
    up_marker: Plot,
    down_marker: Plot,
}

impl Indicator for EmaCross {
    const NAME: &'static str = "EMA cross";
    const PANE: Pane = Pane::Price;

    fn new(d: &mut Declare) -> Self {
        let fast = d.length("fast_length", 9);
        let slow = d.length("slow_length", 21);
        let fast_line = d.plot("fast", Kind::Line);
        d.title(fast_line, "Fast EMA");
        d.color(fast_line, Color::BLUE);
        let slow_line = d.plot("slow", Kind::Line);
        d.title(slow_line, "Slow EMA");
        d.color(slow_line, Color::ORANGE);
        let up_marker = d.plot("up", Kind::Marker(Shape::TriangleUp, At::Below));
        let down_marker = d.plot("down", Kind::Marker(Shape::TriangleDown, At::Above));
        EmaCross {
            fast: ta::Ema::new(fast),
            slow: ta::Ema::new(slow),
            up: ta::CrossOver::new(),
            down: ta::CrossUnder::new(),
            fast_line,
            slow_line,
            up_marker,
            down_marker,
        }
    }

    fn next(&mut self, bar: &Bar, _ctx: &Ctx, out: &mut Out) {
        let f = self.fast.next(bar.close);
        let s = self.slow.next(bar.close);
        out.set(self.fast_line, f);
        out.set(self.slow_line, s);
        let up = self.up.next(f, s);
        let down = self.down.next(f, s);
        out.set(self.up_marker, if up { bar.low } else { NA });
        out.set(self.down_marker, if down { bar.high } else { NA });
    }
}

taji::export!(EmaCross);
```

![A daily SPY chart with a blue 9-bar EMA and an orange 21-bar EMA over the candles, a triangle under each bar where the blue crosses above the orange and over each bar where it crosses below](examples/ema-cross/shot.png)

1. **`use taji::*;`** takes everything from `taji`, the indicator SDK.
2. **`NAME` and `PANE: Pane::Price`** name the indicator and draw its plots over the bars, on the price scale, instead of in a pane of their own.
3. **`d.length`** declares the two lengths, 9 and 21 by default, each a whole number of bars from 1 up. They are named `fast_length` and `slow_length` because inputs and plots share one namespace, and the plots already use `fast` and `slow`.
4. **`d.plot`** declares two lines and two markers (`Kind::Marker`). A marker draws its shape on each bar where `out.set` writes a number, and nothing where it writes `NA`.
5. **`new`** returns the state once, before the first bar: an EMA (`ta::Ema`) per line and a cross detector (`ta::CrossOver`, `ta::CrossUnder`) per direction. They are fields of `EmaCross`, because the kernel commits the struct on each close and rolls it back on each tick of the forming bar.
6. **`next`** runs on every bar. It feeds the close to both EMAs, asks each detector whether `f` crossed `s` on this bar, and sets the bar's low for an up cross and its high for a down cross, so the triangle sits just outside the candle.

The kernel serves the indicator's rows, one per bar. These are ten of them, the last one the latest cross on SPY's daily bars (the example's `rows.jq` picks them):

```json file="examples/ema-cross/ema_cross.json"
[
  {
    "start_dt": "2026-07-20T00:00:00+00:00",
    "fast": 116.41174967460888,
    "slow": 117.40236660444927,
    "up": null,
    "down": null
  },
  {
    "start_dt": "2026-07-21T00:00:00+00:00",
    "fast": 116.7373997396871,
    "slow": 117.46033327677206,
    "up": null,
    "down": null
  },
  {
    "start_dt": "2026-07-22T00:00:00+00:00",
    "fast": 117.19791979174968,
    "slow": 117.60393934252005,
    "up": null,
    "down": null
  },
  {
    "start_dt": "2026-07-23T00:00:00+00:00",
    "fast": 117.17633583339975,
    "slow": 117.55721758410914,
    "up": null,
    "down": null
  },
  {
    "start_dt": "2026-07-24T00:00:00+00:00",
    "fast": 117.0510686667198,
    "slow": 117.46565234919012,
    "up": null,
    "down": null
  },
  {
    "start_dt": "2026-07-27T00:00:00+00:00",
    "fast": 116.99285493337584,
    "slow": 117.40150213562738,
    "up": null,
    "down": null
  },
  {
    "start_dt": "2026-07-28T00:00:00+00:00",
    "fast": 117.08828394670067,
    "slow": 117.40772921420671,
    "up": null,
    "down": null
  },
  {
    "start_dt": "2026-07-29T00:00:00+00:00",
    "fast": 117.18062715736053,
    "slow": 117.4206629220061,
    "up": null,
    "down": null
  },
  {
    "start_dt": "2026-07-30T00:00:00+00:00",
    "fast": 117.46250172588843,
    "slow": 117.52696629273282,
    "up": null,
    "down": null
  },
  {
    "start_dt": "2026-07-31T00:00:00+00:00",
    "fast": 117.71200138071075,
    "slow": 117.63451481157529,
    "up": 118.17,
    "down": null
  }
]
```

*Captured 2026-12-04 on a headless kernel reading a made-up daily series for SPY.*

- `fast` and `slow` are each EMA's value at the bar's close. In the first nine rows `fast` stays under `slow`, the gap narrowing.
- `up` and `down` are `null` on a bar with no cross. On a crossing bar, one of them holds the price where its triangle is drawn.
- The last row, 2026-07-31, is the cross: `fast` (117.71) is now above `slow` (117.63), having been under on the bar before, so `up` holds that bar's low, 118.17, and the triangle is drawn under the candle.

## Change it

Use simple moving averages instead of exponential ones:

```diff
-    fast: ta::Ema,
-    slow: ta::Ema,
+    fast: ta::Sma,
+    slow: ta::Sma,
@@
-            fast: ta::Ema::new(fast),
-            slow: ta::Ema::new(slow),
+            fast: ta::Sma::new(fast),
+            slow: ta::Sma::new(slow),
```

Mark the 50- and 200-bar crosses, which many traders call the golden cross and the death cross:

```diff
-        let fast = d.length("fast_length", 9);
-        let slow = d.length("slow_length", 21);
+        let fast = d.length("fast_length", 50);
+        let slow = d.length("slow_length", 200);
```

Mark where the close crosses the slow EMA, rather than the fast EMA:

```diff
-        let up = self.up.next(f, s);
-        let down = self.down.next(f, s);
+        let up = self.up.next(bar.close, s);
+        let down = self.down.next(bar.close, s);
```

## Next

- [Your first indicator](../indicators/first-indicator.md): write, check, bind and read an indicator step by step.
- [Outputs](../indicators/outputs.md): every plot kind, colour, fill and drawing an indicator can return.
- [Indicator reference](../../agent/skills/taji/references/indicators.md): every field, kind, default, limit and refusal.
