# Writing an indicator

One Rust file, `no_std`, starting `use taji::*;`. Taji compiles it on this machine with the `rustc` it ships, to wasm32, and runs it under wasmtime for every client. You get `core`, `alloc` and the `taji` SDK alone: no cargo, no crates, no `std`, no clock, file or randomness.

The loop is `call verb/desk/<id>/indicators/write {name, source, note?, expected?}` (`source` is the file's text; `note` is an optional one-line note up to 1 KiB; `expected`, answers it must give, § What a write checks), then `call verb/desk/<id>/chart/<pane>/add_indicator {definition: "<name>", params: {}}` (`params` is required; `{}` takes the defaults), then read it back (`read get/indicators`). Each route's body is `describe {route}`'s `schema`, its codes `refusals`. `indicators/check` runs the same compile and checks and stores nothing (`name` holds it to that indicator's expected answers).

Those checks hold a tool to itself, not to what the user meant (an `expected` answer the user gave does): one that passes them all can still misread the user's words, and a second build from the same words, compared, shows the days the two differ. To compare two builds, two versions (`name@2`, `name@3`), or a tool and the user's own readings, `call verb/desk/<id>/indicators/compare`: it counts the bars that agree and lists the newest that differ. Send readings that all end in a zero as strings (`"31.40"`), start `from` well before the days that matter so averages warm up, and say "agree", never "right": two builds can share one mistake.

- `name` is the indicator's id: `[a-z][a-z0-9_]*`, at most 64 characters, no built-in's. `NAME` in the source is what the legend shows, 1 to 64 characters of any kind.
- A 422 `compile` answers `errors`, rustc's first 20, each `{line, column, message}` in `indicator.rs`, your file as written. Fix at that line and write again.
- Accepted, it answers `{definition: "<name>@<N>", report}`: per plot `na` (na bars), `first` (the time of its first value), `min`, `max`, `last`; `logs`; `invariants`; `drawings`. Check the report against what you meant before you stop: `first` is your warm-up, a plot all na is a bug.

## The shape of every source

```rust
use taji::*;

#[derive(Clone)] // required: Taji rolls a forming bar back by cloning
pub struct Channel {
    // the whole state: ta primitives, previous values, counters, plot handles
    hi: ta::Extreme,
    prev_hi: ta::Hist,
    basis: ta::Sma,
    upper: Plot,
    mid: Plot,
}

impl Indicator for Channel {
    const NAME: &'static str = "Prior high channel";
    const PANE: Pane = Pane::Price; // Pane::Price over the candles, Pane::Own below

    // Runs once: declare inputs and plots, build the primitives, return the start state.
    fn new(d: &mut Declare) -> Self {
        let length = d.length("length", 20); // an input returns its bound value
        let upper = d.plot("upper", Kind::Line); // a plot returns a handle
        d.color(upper, Color::GREEN);
        let mid = d.plot("mid", Kind::Line);
        Channel {
            hi: ta::Extreme::highest(length),
            prev_hi: ta::Hist::new(1),
            basis: ta::Sma::new(length),
            upper,
            mid,
        }
    }

    // Runs once per bar, oldest first.
    fn next(&mut self, bar: &Bar, _ctx: &Ctx, out: &mut Out) {
        // The highest of the previous `length` bars, this one left out: Hist(1) over Extreme.
        let u = self.prev_hi.next(self.hi.next(bar.high));
        out.set(self.upper, u); // na (NaN) while it warms up
        out.set(self.mid, self.basis.next(bar.close));
    }
}

taji::export!(Channel); // required, once, after the impl
```

- `use taji::*;` brings `Indicator`, `Declare`, `Out`, `Bar`, `Ctx`, every handle and option type below, `NA`, `na`, `nz`, `fixnan`, the `Float` trait, the modules `ta`, `math`, `near` and `text`, and `Vec`, `vec!`, `String`, `ToString`, `Box`, `format!`. `VecDeque` and `BTreeMap` are not among them: import them, `use alloc::collections::{VecDeque, BTreeMap};`. `core::cmp` is reached by its path.
- No `std`: `std::…` and `extern crate std;` are errors; there is no `HashMap`, `println!` or `dbg!` (write a value to a plot, or `out.log`). No other crate: `libm::…` is an error, use the `Float` methods or `math::`. `unsafe` is refused.
- The struct need not be `pub`. Every field must be `Clone`: numbers, `bool`, `Option`, `Vec`, `VecDeque`, `String`, every `ta` primitive and every handle are.
- `Indicator` also takes `const CAPS: Caps` (below).

## Declaring (in `new`)

Names are `[a-z_][a-z0-9_]*`, at most 64 characters, one namespace across inputs, plots, fills and data entries. `calc`, `calc_closes`, `offset`, `origin` and `style` are reserved input names, `colors` a reserved plot name. At most 32 inputs, 32 plot columns (a candle is 4), 16 fills, 8 data entries. A bad declaration panics at your line, and the write answers it.

**Inputs** return the value bound, else the default:

| Call | Returns |
|---|---|
| `d.length("length", 14)` | `usize`, a whole number of bars, at least 1: pass it straight to a `ta` primitive |
| `d.int("lookback", 0)` | `i64` |
| `d.float("mult", 2.0)` | `f64` |
| `d.bool("show", true)` | `bool` |
| `d.choice("ma", "sma", &["sma", "ema", "rma"])` | `&'static str`, one of the options |
| `d.text(name, def)`, `d.session(name, "0930-1600")`, `d.interval(name, "1h")`, `d.symbol(name, "equity:SPY")` | `String` |
| `d.color_input("up", Color::GREEN)` | `Color` |
| `d.time("start", None)`, `d.price("level", None)` | `Option<i64>` (UTC seconds, as `bar.time` is, the default too; `params` bind it as UTC ms), `Option<f64>`; `None` while unset |
| `d.source("src", "close")` | `Source`, read per bar with `ctx.source(s)`; words `open high low close volume hl2 hlc3 ohlc4 hlcc4`, or another indicator's plot when bound |
| `d.anchor("anchor", "session")` | `Anchor`: `ctx.starts(a)` is true on the bar a period opens, `ctx.period_start(a)` its date `yyyymmdd`; words `session week month quarter year decade century` (an event restart is `ctx.event_changed`), or `time` followed by `d.at("<time input>")` |

Each setter acts on the input declared last and chains: `d.min(1)`, `d.max(100)`, `d.input_title("Length")`, `d.group("Bands")`, `d.inline("row")`, `d.tooltip("…")`, `d.active("<bool input>")`, `d.confirm()` (time and price only: the window asks the user to pick it on the chart).

**Plots** return a `Copy` handle; keep it in a field. `d.plot(name, Kind::…)`:

| `Kind` | draws |
|---|---|
| `Line`, `LineBreaks` | a line; `LineBreaks` gaps where a value is na |
| `Step`, `StepBreaks`, `StepDiamonds` | a step line; `StepDiamonds` a diamond at each value |
| `Area`, `AreaBreaks` | a line with the area under it filled |
| `Histogram`, `Columns` | thin bars from zero; wide bars (MACD's histogram) |
| `Circles`, `Cross` | a dot, a cross per value (Parabolic SAR) |
| `Arrow` | up for positive, down for negative, scaled by size; off the price scale |
| `Marker(Shape, At)` | `Shape::{TriangleUp, TriangleDown, Circle}` at `At::{Above, Below}` its bar, on each bar whose value is not na |
| `Char(char, Glyph)` | one character at `Glyph::{Above, Below, Value}` |
| `Bgcolor`, `Barcolor` | the pane's background, or the chart's candles, coloured on each bar with a number; off the price scale |

`d.ohlc(name, Ohlc::Candle)` (or `Ohlc::Bar`) returns an `OhlcPlot`, four values a bar written with `out.ohlc(p, o, h, l, c)`, served as `<name>.open` … `<name>.close`. `d.levels("bands", &[30.0, 70.0])` draws fixed horizontal lines: no per-bar value and no look; its handle need not be kept.

**The look**, on a `Plot`, `OhlcPlot` or `Fill` (the `Painted` ones; `width` and `unit` on the `Styled` ones, a plot or candle):
- `d.title(p, "Basis")` (1–64 characters), `d.color(p, Color::BLUE)`, `d.width(p, 2)` (1–4), `d.unit(p, Unit::Percent)` (`Unit::{Price, Usd, Shares, Contracts, Ratio, Percent, Count}`).
- Colour per bar, one of two ways: `d.palette(p, &[a, b, c])` (1–8 colours), then `out.paint(p, slot)` in `next`; or `d.bar_colors(p)`, then `out.color(p, c)`. `out.color` without `d.bar_colors` panics at your line. A marker and levels take no look.
- `d.fill("band", a, b)` shades between two plots, `d.fill_to("zone", a, 70.0)` between a plot and a value; each returns a `Fill`, styled as above (`d.palette`, `d.bar_colors`) and with `d.alpha(f, 0.2)` (0–1).

`Color`: `Color::rgb(r, g, b)`, `Color::rgba(r, g, b, a)` (`a` 255 opaque), `Color::hex(0x26a69a)`, the constants `GREEN RED BLUE ORANGE YELLOW PURPLE TEAL GRAY WHITE BLACK`; `c.with_transp(50.0)` (0 opaque to 100 clear, Pine's `color.new`); `Color::gradient(value, bottom, top, Some(lo), Some(hi)) -> Option<Color>` (Pine's `color.from_gradient`; `None` is clear); `c.r()`, `c.g()`, `c.b()` (0–255), `c.t()` (0–100). The user's `params.style` may override any of it.

## Each bar (in `next`)

- `bar`: `time: i64` (UTC seconds of the open, not ms), `open`, `high`, `low`, `close`, `volume: f64`, `date: f64` (the session date `yyyymmdd`, na when unknown), `phase: i32` (0 premarket, 1 regular, 2 postmarket, -1 when unknown); `bar.hl2()`, `bar.hlc3()`, `bar.ohlc4()`.
- `ctx`: `index: usize` (0 on the first bar), `first`, `closed` (false on a forming bar's tick), `live` (a bar that arrived after the history), `last` (the history's last bar and every live one: fill tables and cards there); `ctx.syminfo()` (`Syminfo`: `tickerid`, `kind` (Pine's `type`), `currency`, `timezone`, `session` as `Option<String>`, `mintick`, `pointvalue` as `f64`, na where unknown).
- `out.set(p, v)` writes this bar's value: `f64`, `f32`, `i32`, `u32`, `bool` and smaller; `usize` and `i64` take `as f64`. **A plot not set on a bar is na there.** Every plot must be set on some bar, even to `NA`, or the write is refused (`declared`).
- `out.log("…")` keeps a line on closed bars only, the newest 200.
- A panic (an index out of bounds, `unwrap` on `None`, an integer divided by zero or overflowing) faults the indicator at your line and column.

## na

- na is `f64::NAN`; `NA` is the same. Test with `na(x)` or `x.is_nan()`, never `x == NA` (always false). `nz(x, 0.0)` replaces it; `fixnan(x, self.last)` carries the last value.
- Arithmetic with na gives na, and every comparison with na is false: `NA > 1.0` and `NA <= 1.0` both. `a.max(b)` and `a.min(b)` ignore an na side: test first where an input may be na.
- Rust's `<` and `==` are exact. Pine compares within 1e-10: a port of its `a < b` is `near::lt(a, b)` (`near::{eq, ne, gt, ge, lt, le}`; na is false but for `ne`).
- **The same value everywhere:** Taji's kernel on any system and a native build of the same source give the same value for every output, na where na, unless the code observes a NaN's sign or payload (`copysign`, `is_sign_negative`, `is_sign_positive`, `signum`, `to_bits`, `total_cmp` on a NaN), depends on the target (`cfg!(target_arch)`, `usize::BITS`, `core::arch`) or reads a pointer's address (`as usize`, `.addr()`).

## Numbers and maths

- Rust never converts implicitly: `n as f64`, `x as usize`. Float literals need a point (`x / 4.0`). Integer `/` truncates; integer `/` or `%` by zero panics.
- `f64`'s `sqrt`, `cbrt`, `exp`, `ln`, `log10`, `log2`, `log(base)`, `powf`, `powi`, `floor`, `ceil`, `round` (halves away from zero), `trunc`, `fract`, `hypot`, `sin`, `cos`, `tan`, `asin`, `acos`, `atan`, `atan2`, `tanh`, `mul_add`, `rem_euclid` come from the `Float` trait (`use taji::*;`); a missing method is rustc's E0599 naming the import. `abs`, `max`, `min`, `clamp`, `signum`, `is_nan`, `is_finite` are `core`'s.
- `math::` holds the same as free functions (`math::sqrt`, `math::cbrt`, `math::exp`, `math::ln`, `math::log10`, `math::log2`, `math::pow`, `math::powi`, `math::floor`, `math::ceil`, `math::round`, `math::trunc`, `math::hypot`, `math::sin`, `math::cos`, `math::tan`, `math::asin`, `math::acos`, `math::atan`, `math::atan2`, `math::tanh`) and `math::round_to(x, 2)` (Pine's `math.round(x, precision)`, 0–20).

## `ta` primitives

Each is a struct: build it in `new`, keep it in a field, call `next` **once on every bar, never inside an `if`** (a skipped bar skips its state). Each returns na while it warms up. An na input is *skipped* by some (their state is left alone) and *taken* by others (it fills a slot, so the window reads na until it passes); each row says which.

| Type | Build; step; warm-up and na |
|---|---|
| `ta::Sma`, `Ema`, `Rma` | `::new(length)`; `next(x)`. na until `length` finite values (`Ema` and `Rma` seed with their SMA). An na `x` is skipped: `Sma` returns its last value, `Ema` and `Rma` na on that bar |
| `ta::Wma`, `Hma` | `::new(n)`; `next(x)`. na until the window is full; an na `x` reads na on its bar |
| `ta::Swma` | `::new()` (`[1,2,2,1]/6` over 4 bars); `next(x)`. na until 4 bars; an na `x` is taken: na while it is in the 4-bar window, its bar and the three after |
| `ta::Vwma` | `::new(length)`; `next(src, volume)`; a bar with an na side is skipped |
| `ta::Alma` | `::new(window, offset, sigma)` (e.g. 9, 0.85, 6.0); `next(x)` |
| `ta::Ma` | `::new("sma" \| "ema" \| "rma" \| "wma" \| "vwma", length)`; `next(src, volume)` (volume read by `vwma` alone); another word is always na: pairs with `d.choice` |
| `ta::Ewma` | `::new(ta::Seed::Sma(n))` or `::new(ta::Seed::Zero)`; `next(x, alpha)`, `alpha` per bar; an na `x` is skipped and reads na |
| `ta::Rsi` | `::new(length)`; `next(x)`, 0–100; first value on bar `length`; 100 on a flat series |
| `ta::Hist` | `::new(n)`; `next(x)` returns the value `n` bars back (Pine `x[n]`); every bar takes a slot |
| `ta::Change`, `Mom`, `Roc` | `::new(length)`; `next(x)`: `x − x[length]`; `Roc` `100·(x − base)/base`, na on a zero base |
| `ta::CrossOver`, `CrossUnder` | `::new()`; `next(a, b) -> bool`, exact; na on either side is false |
| `ta::Extreme` | `Extreme::highest(n)`, `Extreme::lowest(n)`; `next(x)`, this bar included; na for the first `n − 1` bars; an na `x` is skipped and returns the last value. **The previous `n` bars, this one left out:** wrap it, `prev.next(hi.next(x))` with `prev: ta::Hist::new(1)` |
| `ta::ExtremeBars` | `::highest(n)`, `::lowest(n)`; `next(x)`, the offset (≤ 0) to the extreme, a tie to the newest; na while any value in the window is |
| `ta::Variance`, `Stdev` | `::new(n)`; `next(x)`, population (divisor `n`); an na `x` is skipped and returns the last value |
| `ta::Tr` | `::new(handle_na)`; `next(high, low, close)`; bar 0 is `high − low` with `handle_na`, else na |
| `ta::Atr` | `::new(length)`; `next(high, low, close)`, Wilder's average of the true range |
| `ta::Mad`, `Sum`, `Cog` | `::new(n)`; `next(x)`; an na `x` is taken: na while it is in the window (`Sum` is Pine's `math.sum`) |
| `ta::Cum` | `::new()`; `next(x)`, the running total; na adds nothing |
| `ta::Linreg` | `::new(n, offset)`; `next(x)` |
| `ta::Percentrank`, `Correlation`, `PercentileNearestRank` | `Percentrank::new(n)`, `next(x)`; `Correlation::new(n)`, `next(a, b)` (na on a flat window); `PercentileNearestRank::new(n, pct)`, `next(x)` |
| `ta::Session` | `Session::default()`; `next(bar.date, f64::from(bar.phase)) -> Option<bool>`: `Some(true)` on a session's first bar, `None` with no date; fields `count`, `clean` |

Pine's `ta.ema` reference code seeds with the first value; Taji's `Ema` and `Rma`, like its built-ins, seed with the SMA.

## State and rollback

- The struct is the indicator's whole state. On a forming bar `next` runs on every tick; before the next tick and the close Taji restores the struct with `clone_from` from the last close, so each tick starts clean. Only a close commits.
- Keep everything that carries from bar to bar in fields: previous values (`prev: f64`, `NA` in `new`, set at the end of `next`), counters, sums, `ta` primitives, `Mark` and `TableId` handles. A window you compute yourself is a `VecDeque<f64>` (`use alloc::collections::VecDeque;`): `push_back`, then `pop_front` past its length.
- No `static`, atomics, `Cell`, `RefCell` or `Rc`: they compile, carry state past a rollback or into a fresh run, and the write's `ticks_then_close` or `determinism` refuses them.

## Drawings, tables and cards

Made on `out` in `next`. They are state: committed on a close, rolled back with a tick. Keep the handle (`Mark`, `TableId`) in a field. Lines, labels, boxes and polylines need `d.drawings();` in `new` (without it the first one panics at its line); tables, cards and the bars panel do not.

- `out.line(Line { x1, y1, x2, y2, ..Line::default() }) -> Mark`; `Line` also has `xloc`, `extend` (`Extend::{None, Left, Right, Both}`), `color` (blue), `width` (1–4), `style` (`LineStyle::{Solid, Dashed, Dotted, ArrowLeft, ArrowRight, ArrowBoth}`).
- `out.label(Label { x, y, text: "hi".into(), ..Label::default() })`; also `xloc`, `yloc` (`YLoc::{Price, AboveBar, BelowBar}`), `color`, `style` (`LabelStyle::LabelDown` by default, every Pine `label.style_*`), `textcolor`, `size` (`Size::{Auto, Tiny, Small, Normal, Large, Huge}`), `textalign` (`Align::{Left, Center, Right}`), `tooltip: Option<String>` (stored and served, not drawn).
- `out.boxed(Boxed { left, top, right, bottom, ..Boxed::default() })`; also `xloc`, `extend`, `border_color`, `border_width`, `border_style` (`Dash::{Solid, Dashed, Dotted}`), `bg` (`Option<Color>`), `text`, `text_color`, `text_size`, `text_halign`, `text_valign` (`VAlign::{Top, Center, Bottom}`).
- `out.polyline(Polyline { points: vec![Point { x, y }, …], ..Polyline::default() })`, up to 10,000 points; also `curved`, `closed`, `line_color`, `fill_color`, `line_style`, `line_width`.
- An x is read by `xloc`: `XLoc::BarIndex` (default: `ctx.index as f64`, 10,000 bars back to 500 ahead) or `XLoc::BarTime` (`bar.time as f64`). A y is a price; na draws nothing.
- `out.edit_line(m)` (`edit_label`, `edit_boxed`, `edit_polyline`) answers `Option<&mut …>` to change in place, `None` once deleted; `out.delete(m)`.
- Caps: `const CAPS: Caps = Caps { max_lines: 100, ..Caps::DEFAULT };` (`max_lines`, `max_labels`, `max_boxes` 1–500, `max_polylines` 1–100, 50 each by default). Past a cap by 5, the oldest of that kind go down to the cap.
- `out.table(Position::TopRight, columns, rows, TableOpts::default()) -> TableId` (1–20 columns, 1–100 rows; `Position::{TopLeft, TopCenter, TopRight, MiddleLeft, MiddleCenter, MiddleRight, BottomLeft, BottomCenter, BottomRight}`; `TableOpts { bg, frame, frame_width, border }`); `out.cell(t, col, row, Cell { text, ..Cell::default() })` (`color`, `bg`, `halign`, `size`); `out.clear(t)`; `out.delete_table(t)`. One table or card per position.
- `out.card(Position::TopRight, Some(Card { values, ..Card::default() }))`: 1–12 `CardValue { label, value, unit, signed }`, `pill: Option<Pill { text, tone }>` (`Tone::{Positive, Negative, Neutral}`), `caption`, `estimate`; `None` removes it.
- `out.bars_panel(Some(BarsPanel { caption, unit, signed, estimate, categories }))`: 1–50 `BarsCategory { label, value, sub }`, in a `Pane::Own` indicator with no plots; `None` removes it.
- Text, in the `text` module (not the prelude): `text::to_string(x, text::Fmt::Mintick, ctx.syminfo().mintick)` (`Fmt::{Shortest, Grouped, Mintick, Percent, Volume, Pattern("0.00")}`, Pine's `str.tostring`); `text::format("{0} at {1,number,0.00}", &[text::Arg::from("RSI"), text::Arg::from(r)])` (Pine's `str.format`; `{n,date}`, `{n,time}` over UTC seconds, so `bar.time` as it is). A label's `text` is a `String`: `s.into()` or `format!`.

## Inputs from the kernel

Declared in `new`, read through `ctx` in `next`:
- `let h = d.bars("h").interval("1h").done();` (a `BarsSpec`: also `.interval_input("<input>")`, `.symbol("equity:QQQ")`, `.symbol_input("<input>")`, `.depth(1..=500)`, `.asof(Asof::Open)`), a `Series`: `ctx.last(h)` (an `Ohlcv`: `time`, `open`, `high`, `low`, `close`, `volume`, na where none), `ctx.changed(h)`, `ctx.at(h, k)` (`k` below the depth), `ctx.forming(h)` (repaints), `ctx.intrabars(h)` (a finer interval's bars inside this one, oldest first).
- `let e = d.events("div", Event::Dividends);` (`Event::{Dividends, Splits, Earnings}`), an `Events`, and `let amt = d.event_number(e, "amount");` (`ratio_from`, `ratio_to`; `eps_estimate`, `eps_actual`, `eps_surprise`, `eps_surprise_pct`), an `EventNumber`: `ctx.event(amt)`, `ctx.event_date(e)`, `ctx.event_changed(e)`.
- `let p = d.product("gex", "taji-gex.levels").word("lens", "all").done();` (a `ProductSpec`: `.word(key, v)` takes a `WordValue`, a `&str`, `bool`, `i32`, `i64` or `f64`; `.word_input(key, "<input>")`, `.symbol(…)`, `.symbol_input(…)`, `.asof(…)`), a `Product`; then `d.number(p, "net")` (`NumberColumn`), `d.boolean(p, col)` (`BoolColumn`), `d.list(p, col)` (`ListColumn`). Read `ctx.number(c)`, `ctx.boolean(c)`, `ctx.list(c)` (the newest row), `ctx.number_at(c, i)` and siblings (`i` from 0, the oldest of `ctx.rows(p)`), `ctx.none(c)`, `ctx.none_at(c, i)` (any `Column`), `ctx.product_changed(p)`. A column the product does not serve panics in `new`, naming it.
- Every indicator also takes `calc`, `calc_closes` and `origin` in `add_indicator`'s `params`.
- What an indicator reads is a bar field word (`close`, `hl2`…) or `{binding, plot}`, a plot of another indicator bound on the same pane, `binding` its id (an RSI of an EMA): in `add_indicator`'s `params`, a built-in that reads a source takes it as `source`, a script's `d.source` input as its input's name.

## Reading it back, and the look

`GET /get/indicators` serves numeric outputs in output order, then `<plot>:color` and `fill:<k>` columns, plus `fields` metadata and `meta.drawings` (`{lines, labels, boxes, polylines, tables}`, `cards`, `bars`). A script with no plots serves `start_dt` alone.

`params.style` changes the look without recomputing (`update_indicator {id, params: {...inputs, style: ...}}`), replacing `params` wholesale: `plots.<output>` (`visible`, `color`, `colors`, `width`, `kind`, `price_line`, `line`), `fills[k]` (`visible`, `colors`, `alpha`), `levels[k]` (`visible`, `color`, `line`, `value`), `show` (`values`, `inputs`, `scale_labels`, `lines`, `boxes`, `labels`, `tables`), `precision` (0–8), `visibility` (`minutes`, `hours`, `days`, `weeks`, `months`).

## What a write checks

An answer of `no Rust compiler at …` is not your source: this Taji install is incomplete. Stop and tell the user; do not edit and retry.

In order; the first that fails refuses the write and stores nothing:
1. Names that read a file at compile time are refused before rustc runs, wherever they stand, at their line: `include_str`, `include_bytes`, `include`, `env`, `option_env`, `path`, `debugger_visualizer`. Rename a variable called `path`. So is a character outside ASCII anywhere but a comment or a literal, and a `---` block opening the source.
2. rustc compiles the file (422 `compile`). A source with no `taji::export!` answers ``add `taji::export!(YourType);` after your `impl Indicator` ``.
3. It runs over a fixed fixture of 15-minute bars at the defaults; a panic or a fault refuses it (422 `check`, its `fix`).
4. The invariants: `determinism` (a second fresh run gives the same bits), `prefix` (the first half alone gives the same values), `ticks_then_close` (forming ticks then the close equal the close alone), `declared` (every plot set on some bar).
5. `expected`: each case the version keeps, run on its own bars; a mismatch is 422 `check` naming the bar, what was expected and what it got.

```json
{"expected": [{"name": "two-bar-mean", "params": {"length": 2}, "symbol": "equity:TOY", "timeframe": "15m",
  "bars": [[1767623400,10,10,10,10,100],[1767624300,12,12,12,12,100],[1767625200,14,14,14,14,100]],
  "plot": "v", "by": "hand", "said": "(10+12)/2, (12+14)/2",
  "values": [{"at": 1767623400, "value": null}, {"at": 1767624300, "value": 11}, {"at": 1767625200, "value": 13}]}]}
```

- Before the first write, tell the user the guess about their words that would change the most answers, ask for one answer they know, and keep it as `by: "trader"`: it alone shows the indicator does what they meant, and it changes on their word alone. `hand` is your own working, in `said`; `last` is what the last version answered, never proof.
- A bar is `[open time in UTC seconds, open, high, low, close, volume]`; `value: null` is na. A value is text (`"1.50"`) or a whole number; a JSON number with a fraction loses its last 0 and is refused. It is held to half a unit of the finest digit given, whole ones exactly (0 to 1e-9), or to `tol`. `plot` may be left out where there is one.
- A write without `expected` keeps the newest version's cases; a list replaces them all, `[]` drops them. At most 16, 256 KiB.
- `expected_changed`, on the answer and in `versions`, says each case the write changed or dropped, and on a `seat` of an older version each it changes of the newest's: relay every sentence to the user. Taji shows them the same.
- A case covers its own bars: an indicator that reads another plot, a `data` product or another timeframe takes none.

Passing the fixture is not the user's chart: bind it and read it back.

## Faults and budgets

- Fuel: 134,000,000 per live step, `new` or declaration (`ran past its budget (134,000,000 fuel on one bar)`), 25,000 a bar in a history (`ran past its budget (25,000 fuel a bar over <N> bars). Heavier per-bar work is a Python plugin with a layer`). The write refuses a source past either on the fixture.
- Memory: 4 MiB per symbol's instance (`memory past 4 MiB`).
- A `threw`, `budget`, `memory` or `compile` fault clears that indicator's rows alone (sibling indicators keep theirs), shows `!` in the legend and sets `meta.fault` `{kind, message, at, line, column}` (`line` and `column` in your file for a panic). The next history rebuilds it; fix the source.

## Limits and versions

- `source` 256 KiB at most.
- `strategy` is not for indicators: it holds the message format a strategy module speaks (`Batch` in, `Turn` out), and Taji runs no strategy yet.
- `note` is optional (1 KiB at most). Every distinct write creates immutable `<name>@1`, `@2`, … and seats the newest; a bare `<name>` follows the seated version (the newest unless `seat` moved it back; the next write seats the newest again), while `<name>@N` pins one. A `source` identical to the newest, with the same expected answers, stores nothing and seats the newest.
- List versions with `read read/desk/<id>/indicators/<name>/versions` (`{head, seated, expected_changed, versions: [{version, note, at_utc, expected_changed}]}`), read one version's source and its `expected` with `read read/desk/<id>/catalog/indicator/<name>@<N>`, and revert/seat with `call verb/desk/<id>/indicators/<name>/seat {version}`.

## Worked example: MACD in four colours

```rust
use taji::*;

#[derive(Clone)]
pub struct MacdColors {
    fast: ta::Ema,
    slow: ta::Ema,
    signal: ta::Ema,
    prev: f64,
    hist: Plot,
    macd_line: Plot,
    signal_line: Plot,
}

impl Indicator for MacdColors {
    const NAME: &'static str = "MACD colors";
    const PANE: Pane = Pane::Own;

    fn new(d: &mut Declare) -> Self {
        let fast = d.length("fast_length", 12);
        let slow = d.length("slow_length", 26);
        let signal = d.length("signal_length", 9);
        let hist = d.plot("hist", Kind::Columns);
        d.title(hist, "Histogram");
        d.palette(
            hist,
            &[Color::hex(0x26a69a), Color::hex(0xb2dfdb), Color::hex(0xffcdd2), Color::hex(0xff5252)],
        );
        let macd_line = d.plot("macd", Kind::Line);
        let signal_line = d.plot("signal", Kind::Line);
        d.title(signal_line, "Signal line");
        d.levels("zero", &[0.0]);
        MacdColors {
            fast: ta::Ema::new(fast),
            slow: ta::Ema::new(slow),
            signal: ta::Ema::new(signal),
            prev: NA,
            hist,
            macd_line,
            signal_line,
        }
    }

    fn next(&mut self, bar: &Bar, _ctx: &Ctx, out: &mut Out) {
        let macd = self.fast.next(bar.close) - self.slow.next(bar.close);
        let sig = self.signal.next(macd); // an na macd is skipped, so the signal starts at its first value
        let h = macd - sig;
        let rising = near::lt(self.prev, h); // false on the first value: na compares false
        self.prev = h;
        out.set(self.macd_line, macd);
        out.set(self.signal_line, sig);
        out.set(self.hist, h);
        if !na(h) {
            let side = if near::ge(h, 0.0) { 0 } else { 2 };
            out.paint(self.hist, side + if rising { 0 } else { 1 });
        }
    }
}

taji::export!(MacdColors);
```

## Worked example: a zig-zag of lines

```rust
use taji::*;

// Zig Zag: a leg turns once price moves `deviation` percent against its extreme.
#[derive(Clone)]
pub struct ZigZag {
    deviation: f64,
    dir: i32,
    hi: f64,
    hi_time: f64,
    lo: f64,
    lo_time: f64,
    leg: Option<Mark>,
}

impl ZigZag {
    fn high(&mut self, bar: &Bar) {
        self.hi = bar.high;
        self.hi_time = bar.time as f64;
    }

    fn low(&mut self, bar: &Bar) {
        self.lo = bar.low;
        self.lo_time = bar.time as f64;
    }

    fn leg(&mut self, out: &mut Out<'_>, x1: f64, y1: f64, bar: &Bar, y2: f64) {
        self.leg = Some(out.line(Line {
            x1,
            y1,
            x2: bar.time as f64,
            y2,
            xloc: XLoc::BarTime,
            ..Line::default()
        }));
    }

    // A new leg from the extreme it turned at to this bar.
    fn down(&mut self, bar: &Bar, out: &mut Out<'_>) {
        self.leg(out, self.hi_time, self.hi, bar, bar.low);
        self.dir = -1;
        self.low(bar);
    }

    fn up(&mut self, bar: &Bar, out: &mut Out<'_>) {
        self.leg(out, self.lo_time, self.lo, bar, bar.high);
        self.dir = 1;
        self.high(bar);
    }

    // Moves the leg's end to this bar at `y`.
    fn extend(&self, bar: &Bar, out: &mut Out<'_>, y: f64) {
        if let Some(leg) = self.leg
            && let Some(l) = out.edit_line(leg)
        {
            l.x2 = bar.time as f64;
            l.y2 = y;
        }
    }
}

impl Indicator for ZigZag {
    const NAME: &'static str = "Zig Zag";
    const PANE: Pane = Pane::Price;

    fn new(d: &mut Declare) -> Self {
        d.drawings();
        let deviation = d.float("deviation", 5.0);
        d.min(0.01);
        ZigZag {
            deviation,
            dir: 0,
            hi: NA,
            hi_time: NA,
            lo: NA,
            lo_time: NA,
            leg: None,
        }
    }

    fn next(&mut self, bar: &Bar, _ctx: &Ctx, out: &mut Out<'_>) {
        let d = self.deviation / 100.0;
        if self.dir == 0 {
            if bar.low <= self.hi * (1.0 - d) {
                self.down(bar, out);
            } else if bar.high >= self.lo * (1.0 + d) {
                self.up(bar, out);
            } else {
                // NaN before the first bar.
                if !(bar.high <= self.hi) {
                    self.high(bar);
                }
                if !(bar.low >= self.lo) {
                    self.low(bar);
                }
            }
        } else if self.dir == 1 {
            if bar.high > self.hi {
                self.high(bar);
                self.extend(bar, out, bar.high);
            } else if bar.low <= self.hi * (1.0 - d) {
                self.down(bar, out);
            }
        } else if bar.low < self.lo {
            self.low(bar);
            self.extend(bar, out, bar.low);
        } else if bar.high >= self.lo * (1.0 + d) {
            self.up(bar, out);
        }
    }
}

taji::export!(ZigZag);
```
