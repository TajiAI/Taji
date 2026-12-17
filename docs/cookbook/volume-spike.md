# Colour the volume bars that spike

This indicator draws each bar's volume as a column in its own pane, in orange where the volume is more than a set multiple of its 20-bar average and in grey elsewhere.

You need a running Taji and a way to add an indicator to a chart: ask your [connected agent](../guide/agent.md) to write and bind this source, or make the write and bind calls yourself as [Your first indicator](../indicators/first-indicator.md) does.

```rust file="examples/volume-spike/volume_spike.rs" title="volume_spike.rs"
use taji::*;

#[derive(Clone)]
pub struct VolumeSpike {
    average: ta::Sma,
    multiple: f64,
    volume: Plot,
}

impl Indicator for VolumeSpike {
    const NAME: &'static str = "Volume spike";
    const PANE: Pane = Pane::Own;

    fn new(d: &mut Declare) -> Self {
        let multiple = d.float("multiple", 2.0);
        d.min(0.1);
        let volume = d.plot("volume", Kind::Columns);
        d.title(volume, "Volume");
        d.unit(volume, Unit::Shares);
        d.palette(volume, &[Color::GRAY, Color::ORANGE]);
        VolumeSpike {
            average: ta::Sma::new(20),
            multiple,
            volume,
        }
    }

    fn next(&mut self, bar: &Bar, _ctx: &Ctx, out: &mut Out) {
        let average = self.average.next(bar.volume);
        out.set(self.volume, bar.volume);
        out.paint(self.volume, if bar.volume > self.multiple * average { 1 } else { 0 });
    }
}

taji::export!(VolumeSpike);
```

![A daily SPY chart with candles with the chart's own volume bars at their foot, and below them a pane titled Volume spike 2, whose grey columns follow volume and where a few columns, the last in late November, are taller and orange](examples/volume-spike/shot.png)

1. **`use taji::*;`** takes everything from `taji`, the indicator SDK.
2. **`NAME` and `PANE: Pane::Own`** name the indicator and give the plot a pane of its own, with its own scale, since volume is in shares and the price scale is in dollars.
3. **`d.float`** declares `multiple`, a number from 0.1 up (`d.min(0.1)`), 2 by default: how many times its average a bar's volume must pass to count as a spike. The legend prints it after the name, `Volume spike 2`.
4. **`d.plot("volume", Kind::Columns)`** declares one columns plot, bars from zero. `d.palette` gives it two colours: slot 0, grey, and slot 1, orange. Its unit is `Unit::Shares`, so the pane's axis and legend print volume as `+5.00M`, not `5000000.00`. The script decides which slot each bar takes; the palette only says how the slots look.
5. **`new`** builds the 20-bar simple moving average (`ta::Sma`) once, before the first bar, as a field of `VolumeSpike`, because the kernel commits the struct on each close and rolls it back on each tick of the forming bar.
6. **`next`** feeds the bar's volume to the average, sets the column to `bar.volume` and calls `out.paint` with slot 1 where the volume is above `multiple` times the average and slot 0 elsewhere. Until the average has 20 bars it is `NA`, no volume is above it, and the column is grey.

The kernel serves the indicator's rows, one per bar. These are the latest ten, with the bar's palette slot beside its value as `volume:color`:

```json file="examples/volume-spike/volume_spike.json"
[
  {
    "start_dt": "2026-11-20T00:00:00+00:00",
    "volume": 3800000.0,
    "volume:color": 0
  },
  {
    "start_dt": "2026-11-23T00:00:00+00:00",
    "volume": 4800000.0,
    "volume:color": 0
  },
  {
    "start_dt": "2026-11-24T00:00:00+00:00",
    "volume": 5500000.0,
    "volume:color": 0
  },
  {
    "start_dt": "2026-11-25T00:00:00+00:00",
    "volume": 2000000.0,
    "volume:color": 0
  },
  {
    "start_dt": "2026-11-27T00:00:00+00:00",
    "volume": 2400000.0,
    "volume:color": 0
  },
  {
    "start_dt": "2026-11-30T00:00:00+00:00",
    "volume": 4000000.0,
    "volume:color": 0
  },
  {
    "start_dt": "2026-12-01T00:00:00+00:00",
    "volume": 4400000.0,
    "volume:color": 0
  },
  {
    "start_dt": "2026-12-02T00:00:00+00:00",
    "volume": 4500000.0,
    "volume:color": 0
  },
  {
    "start_dt": "2026-12-03T00:00:00+00:00",
    "volume": 5000000.0,
    "volume:color": 0
  },
  {
    "start_dt": "2026-12-04T00:00:00+00:00",
    "volume": 2531000.0,
    "volume:color": 0
  }
]
```

*Captured 2026-12-04 on a headless kernel reading a made-up daily series for SPY.*

- `volume` is the bar's volume in shares, the number the column is drawn at.
- `volume:color` is the palette slot the script painted for the bar: 0 grey, 1 orange.
- Every row here takes slot 0. The last spike, the tall orange column in late November, is the bar before the first of them; the day after it, 3.8 million, is below twice the average.
- The last row, 2026-12-04, is the newest bar the series holds, 2,531,000 shares, the legend's `2.53 M`. On a live chart the last row is the forming bar, its volume what has traded so far, growing until the close.

## Change it

Mark only the heavier spikes by raising the default threshold:

```diff
-        let multiple = d.float("multiple", 2.0);
+        let multiple = d.float("multiple", 3.0);
```

Compare with a 50-bar average, which reacts more slowly to a run of busy days:

```diff
-            average: ta::Sma::new(20),
+            average: ta::Sma::new(50),
```

Draw thin bars instead of wide ones:

```diff
-        let volume = d.plot("volume", Kind::Columns);
+        let volume = d.plot("volume", Kind::Histogram);
```

## Next

- [Your first indicator](../indicators/first-indicator.md): write, check, bind and read an indicator step by step.
- [Outputs](../indicators/outputs.md): every plot kind, colour, fill and drawing an indicator can return.
- [Indicator reference](../../agent/skills/taji/references/indicators.md): every field, kind, default, limit and refusal.
