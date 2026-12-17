# Porting a Pine script

Only when the user asks. The result is a Rust indicator in the desk, written as `references/indicators.md` says; this file is the Pine-to-Taji mapping and the order of work.

## The steps

1. Read the Pine whole, including its `indicator(...)` call and every `input.*`. List each construct it uses.
2. Check the list against § Not ported. A script that needs one cannot be ported: say which construct and why before you write anything, and write nothing.
3. To change a custom already stored, `read read/desk/<id>/catalog/indicator/<name>` first: its row carries `source`. Edit that, never a rewrite from memory.
4. Write one Rust file, `use taji::*;`: one struct holding every piece of state, `#[derive(Clone)]`; `new` declares the inputs, plots and data and builds the `ta` primitives; `next` runs each bar; `taji::export!(YourType);` last.
5. `call verb/desk/<id>/indicators/write`. A 422 `compile` is rustc's line and column in `indicator.rs`; an invariant failure names the first differing row. Fix, write again. Do not stop at the first green write; the fixture is not the user's chart.
6. `call verb/desk/<id>/chart/<pane>/add_indicator`, then read it back (the user's chart and `read get/indicators`). A `fault` in the meta is fixed in the source.
7. Report what you did not port, then the last few rows (`GET /get/indicators`; with no shell, the bars to read off the chart) with their times, for the user to set beside their TradingView chart (you read none of TradingView's values). Equal from the first shared bar is a port. A gap at the first bars only is the origin (TradingView starts a series at its loaded history, Taji at the chart's first bar or the binding's `origin`); a gap on every bar is a different formula or different bars, and the values alone do not say which.

## Mapping

| Pine | Taji (`use taji::*;`) |
|---|---|
| `indicator(title, overlay=true)` | `const NAME: &'static str = "<title>";` and `const PANE: Pane = Pane::Price;` (`Pane::Own` for no overlay) |
| `max_lines_count`, `max_labels_count`, `max_boxes_count`, `max_polylines_count` | `const CAPS: Caps = Caps { max_lines: 100, ..Caps::DEFAULT };` |
| `input.int(14, "Length")` for a length, `input.int` for any other whole number, `input.float`, `input.bool` | `d.length("length", 14)` (`usize`, at least 1), `d.int`, `d.float`, `d.bool` in `new`: each returns its value; keep what `next` needs in a field |
| `minval`, `maxval`, `title`, `tooltip`, `group`, `inline`, `active` on any `input.*` | `d.min(1)`, `d.max(…)`, `d.input_title(…)`, `d.tooltip(…)`, `d.group(…)`, `d.inline(…)`, `d.active("<bool input>")` right after the input |
| `input.string` with `options` | `d.choice(name, "sma", &["sma", "ema"])` |
| `input.string` without `options`, `input.timeframe`, `input.color`, `input.session`, `input.symbol` | `d.text`, `d.interval`, `d.color_input`, `d.session`, `d.symbol` |
| `input.source(close)` | `let src = d.source("src", "close");`, then `ctx.source(self.src)` in `next` |
| `input.time(defval, confirm=…)`, `input.price(defval, confirm=…)` | `d.time(name, None)`, `d.price(name, None)` then `d.confirm()`; `time` is UTC ms (compare `bar.time * 1000`); a `time` and `price` sharing `inline` are picked as one point |
| `confirm=true` on any other `input.*` | refused: Taji asks on the chart for `time` and `price` only |
| anchoring at an `input.time` (`time >= t`, Anchored VWAP) | `d.anchor("anchor", "time")` then `d.at("<time input>")`: `ctx.starts(a)` is true on the first bar opening at or after it |
| `timeframe.change("D")`, a session or period start | `d.anchor("anchor", "session")` (`week`, `month`, …) and `ctx.starts(a)` |
| `close[1]`, any `x[k]` | a `prev` field set at the end of `next`, or `ta::Hist::new(k)` stepped every bar |
| `var x = 0`, `x := …` | a field of the struct |
| `ta.sma/ema/rma/wma/vwma/rsi/stdev/atr/tr/change/mom/roc/highest/lowest/…` | the `ta::` primitive of the same name (`references/indicators.md` § `ta` primitives): a field built in `new`, `.next(x)` once on every bar. `Sma`, `Ema`, `Rma` and `Rsi` are the built-ins' own numbers |
| `ta.highest(high, n)[1]`, the previous `n` bars | `ta::Hist::new(1)` over `ta::Extreme::highest(n)`: `self.prev.next(self.hi.next(bar.high))` |
| `ta.crossover(a, b)`, `ta.crossunder` | `ta::CrossOver::new()`, `ta::CrossUnder::new()`; `.next(a, b)` returns `bool` |
| `ta.valuewhen`, `ta.barssince`, `ta.pivothigh(l, r)`, `ta.pivotlow` | by hand in fields, from the formula in TradingView's public `ta` library; the pivot is strictly above (below) the `r` bars after it and at least level with the `l` bars before it |
| `ta.pivot_point_levels(type, anchor, developing)`, a Pivot Points script | not written in a script: bind the built-in `pivot_point_levels` (`add_indicator`; `type` is its `kind`, `anchor` its `anchor`; params in `read/catalog/indicator/pivot_point_levels`) |
| `request.security(syminfo.tickerid, tf, close)`, lookahead off | `let h = d.bars("h").interval(tf).done();` in `new`, `ctx.last(self.h).close` in `next` (live, Pine shows the forming higher bar, Taji the last closed). With `barmerge.gaps_on`, `if ctx.changed(self.h) { … } else { NA }`; `close[1]` is `ctx.at(self.h, 1).close` with `.depth(2)` |
| `request.security` with `lookahead_on` and `expr[1]` | `.asof(Asof::Open)`: the higher bar's last close before this bar's open, no future |
| `request.security` with `lookahead_on` and no `[1]` | not ported: it reads the future |
| `request.security_lower_tf(syminfo.tickerid, tf, expr)` | `d.bars` with a finer interval, then `for b in ctx.intrabars(self.l)` in `next` (oldest first); history is capped at 200,000 intrabars |
| `request.dividends`, `request.splits`, `request.earnings` | `let e = d.events("ev", Event::Dividends);` (`Splits`, `Earnings`) and `d.event_number(e, "amount")` (`ratio_to`, `ratio_from`, `eps_actual`, `eps_estimate`), then `ctx.event(n)` and `ctx.event_changed(e)` |
| `plot(x)`; `style=plot.style_<s>` | `d.plot(name, Kind::…)` in `new`, `out.set(self.p, x)` in `next`; `style_line` is `Line`, `style_linebr` `LineBreaks`, `style_stepline` `Step`, `style_steplinebr` `StepBreaks`, `style_stepline_diamond` `StepDiamonds`, `style_area` `Area`, `style_areabr` `AreaBreaks`, `style_histogram` `Histogram`, `style_columns` `Columns`, `style_circles` `Circles`, `style_cross` `Cross` |
| `plot(x, "name", color.green, linewidth=2)` | `d.color(p, Color::hex(0x4caf50))`, `d.title(p, "name")`, `d.width(p, 2)` |
| `plot(x, color=cond ? a : b)` | `d.palette(p, &[a, b])`, then `out.paint(self.p, if cond { 0 } else { 1 })`; or `d.bar_colors(p)` and `out.color(self.p, …)` |
| `plotshape(cond ? x : na, style=shape.triangleup, location=location.belowbar)` | `Kind::Marker(Shape::TriangleUp, At::Below)` and `out.set(self.p, if cond { x } else { NA })` |
| `plotchar`, `plotarrow`, `plotcandle`, `plotbar`, `bgcolor`, `barcolor`, `hline` | `Kind::Char('▲', Glyph::Below)`, `Kind::Arrow`, `d.ohlc(name, Ohlc::Candle)` (`out.ohlc(p, o, h, l, c)`), `Ohlc::Bar`, `Kind::Bgcolor`, `Kind::Barcolor`, `d.levels(name, &[v, …])` |
| `fill(p1, p2, color=cond ? a : b)`, `fill(h1, h2)` | `d.fill("f", p1, p2)` or `d.fill_to("f", p1, level)`, with `d.palette(f, …)` and `out.paint(self.f, slot)`; `color.new(c, t)` on a fill is `d.alpha(f, 1.0 - t / 100.0)` |
| `xloc.bar_index`, `xloc.bar_time` | `ctx.index as f64` with `XLoc::BarIndex` (default); `bar.time as f64` with `xloc: XLoc::BarTime` (seconds) |
| `line.new`, `label.new`, `box.new`, `polyline.new` | `d.drawings();` in `new`, then `out.line(Line { …, ..Line::default() })`, `out.label`, `out.boxed`, `out.polyline` (each returns a `Mark`); `line.set_x2(l, …)` is `if let Some(l) = out.edit_line(m) { l.x2 = …; }`; `line.delete(l)` is `out.delete(m)` |
| `line.all`, `label.all`, `box.all`, `polyline.all` | a `Vec<Mark>` field |
| `table.new`, `table.cell`, `table.clear`, `table.delete` | `out.table(Position::TopRight, cols, rows, TableOpts::default())`, `out.cell(t, col, row, Cell { text, ..Cell::default() })`, `out.clear(t)`, `out.delete_table(t)`; fill on `ctx.last`; `text_size` is `size` (`Size::Tiny` to `Size::Huge`); `frame_width` defaults to 0 |
| `color.new(c, t)`, `color.rgb(r, g, b, t)`, `color.red` | `c.with_transp(t)`, `Color::rgb(r, g, b).with_transp(t)`, `Color::hex(0x……)`; Taji's `Color::RED`, `ORANGE`, `PURPLE`, `GRAY` and `WHITE` are Pine's, its `GREEN`, `BLUE`, `YELLOW`, `TEAL` and `BLACK` are not, so a ported Pine colour is its hex (aqua `0x00bcd4`, black `0x363a45`, blue `0x2196f3`, fuchsia `0xe040fb`, gray `0x787b86`, green `0x4caf50`, lime `0x00e676`, maroon `0x880e4f`, navy `0x311b92`, olive `0x808000`, orange `0xff9800`, purple `0x9c27b0`, red `0xf23645`, silver `0xb2b5be`, teal `0x089981`, white `0xffffff`, yellow `0xfdd835`) |
| `color.from_gradient(...)` | `Color::gradient(value, bottom, top, Some(a), Some(b))`, an `Option<Color>`: with `d.bar_colors(p)`, `if let Some(c) = … { out.color(self.p, c) }` |
| `color.r/g/b/t(c)` | `c.r()`, `c.g()`, `c.b()`, `c.t()` |
| `a == b`, `a < b` on floats | `near::eq`, `near::ne`, `near::lt` (`gt`, `ge`, `le`): within 1e-10 is equal, na compares false; Rust's `==` and `<` are exact |
| `na(x)`, `x == na`, `nz(x, y)`, `fixnan(x)` | `na(x)`, `nz(x, y)`, `fixnan(x, self.last)` with `self.last` a field; `na` is `NA` |
| `math.round(x, p)`, `str.tostring(x, fmt)`, `str.format(…)` | `math::round_to(x, p)`, `text::to_string(x, text::Fmt::…, mintick)`, `text::format(template, &[text::Arg::from(x), …])` |
| `math.abs/max/min/sqrt/log/pow/…` | `x.abs()`, `a.max(b)`, `x.sqrt()`, `x.ln()`, `x.powf(y)` (the `Float` trait) or `math::` |
| `a / b`, `a % b` on `int` | `a / b` truncates on integers and panics on zero; for a fraction `a as f64 / b as f64`; Pine's floored `%` on floats is `a - b * (a / b).floor()` |
| `array.*`, `map.*` | `Vec<f64>`, `alloc::collections::{VecDeque, BTreeMap}` fields |
| `bar_index` | `ctx.index` (`usize`; `ctx.index as f64` for a float) |
| `syminfo.tickerid`, `type`, `currency`, `mintick`, `pointvalue`, `timezone`, `session` | `ctx.syminfo().tickerid` (`kind` for `type`, …): `Option<String>` or `f64`, `None` or na where Taji holds none |
| `time` (milliseconds) | `bar.time` (seconds, `i64`): divide a ported constant by 1000 |
| `barstate.isfirst/isconfirmed/isrealtime/islast` | `ctx.first`, `ctx.closed`, `ctx.live`, `ctx.last` |
| `open high low close volume hl2 hlc3 ohlc4` | `bar.open` … `bar.volume`, `bar.hl2()`, `bar.hlc3()`, `bar.ohlc4()` (`hlcc4` through `d.source` only) |
| `alertcondition(cond)` | no equivalent in the script: bind it, then `watches/add` with `of` its plot (`SKILL.md` § Alerts) |
| `log.info(…)` | `out.log(&format!(…))`, closed bars only |

A `ta` primitive takes every bar, never inside an `if`: a skipped bar skips its state. Pine's `na` source into `ta.sma/ema/rma` is skipped whole, as here. Pine's `ta.ema` reference code seeds with the first value; Taji's `Ema` and `Rma` seed with the SMA, as Taji's built-ins do.

## Not ported

Say so and stop; do not approximate.

- Importing a library: the file is one source and uses only `taji`. Pine's `type`, `method` and `enum` become a Rust struct, `impl` and `enum` in the same file; `input.enum` is `d.choice`.
- `varip`, and any logic that depends on the same bar's earlier ticks: a tick restarts from the last close.
- `strategy.*`: a Pine strategy is not ported.
- `request.financial`, `request.economic`, `request.seed`.
- The rest of `syminfo.*` (`ticker`, `prefix`, `basecurrency`, the analyst and share fields).
- Heikin Ashi and other non-standard bars (`ticker.heikinashi`) as the bars a script computes on.

## Worked port

```pine
//@version=6
indicator("MACD cross")
macd = ta.ema(close, 12) - ta.ema(close, 26)
signal = ta.ema(macd, 9)
plot(macd, "MACD"); plot(signal, "Signal")
plotshape(ta.crossover(macd, signal), style=shape.triangleup, location=location.belowbar)
plotshape(ta.crossunder(macd, signal), style=shape.triangledown, location=location.abovebar)
```

```rust
use taji::*;

#[derive(Clone)]
pub struct MacdCross {
    fast: ta::Ema,
    slow: ta::Ema,
    smooth: ta::Ema,
    up: ta::CrossOver,
    down: ta::CrossUnder,
    macd_plot: Plot,
    signal_plot: Plot,
    up_plot: Plot,
    down_plot: Plot,
}

impl Indicator for MacdCross {
    const NAME: &'static str = "MACD cross";
    const PANE: Pane = Pane::Own;

    fn new(d: &mut Declare) -> Self {
        let fast = d.length("fast", 12);
        let slow = d.length("slow", 26);
        let smooth = d.length("smooth", 9);
        let macd_plot = d.plot("macd", Kind::Line);
        d.title(macd_plot, "MACD");
        let signal_plot = d.plot("signal", Kind::Line);
        d.title(signal_plot, "Signal");
        MacdCross {
            fast: ta::Ema::new(fast),
            slow: ta::Ema::new(slow),
            smooth: ta::Ema::new(smooth),
            up: ta::CrossOver::new(),
            down: ta::CrossUnder::new(),
            macd_plot,
            signal_plot,
            up_plot: d.plot("up", Kind::Marker(Shape::TriangleUp, At::Below)),
            down_plot: d.plot("down", Kind::Marker(Shape::TriangleDown, At::Above)),
        }
    }

    fn next(&mut self, bar: &Bar, _ctx: &Ctx, out: &mut Out) {
        let m = self.fast.next(bar.close) - self.slow.next(bar.close);
        let s = self.smooth.next(m);
        // Both crosses step every bar, before either is read.
        let (up, down) = (self.up.next(m, s), self.down.next(m, s));
        out.set(self.macd_plot, m);
        out.set(self.signal_plot, s);
        out.set(self.up_plot, if up { m } else { NA });
        out.set(self.down_plot, if down { m } else { NA });
    }
}

taji::export!(MacdCross);
```

An input never shares a plot's name (`smooth`, not `signal`), and every primitive is a field stepped on every bar.
