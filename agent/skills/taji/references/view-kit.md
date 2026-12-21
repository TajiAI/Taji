# Drawing a view with Taji's parts

One set of parts draws both a `taji.view` and a pane you write. Take the lowest rung that shows the answer:

| Rung | When |
|---|---|
| A stock pane | One already shows it: `read/catalog?kind=pane` |
| `taji.view` (§ A view) | Figures, tables, sliders and Taji's own charts laid out from data alone: one call, no code |
| A written pane (`references/written.md` § A pane) of these parts | It needs state, a layout or a click the view has no node for |
| The same pane with `Chart` from `@taji/plugin/chart` | Marks on axes: it brings the ticks, tooltip and arrow keys |
| Your own `<svg>` | A shape `Chart` has no mark for, up to about a thousand nodes. Label it: capture and a screen reader read its text |
| `<canvas>` | More marks than that, or one redrawn on each tick. It has no text, so state its figures beside it |
| An npm package | A hard layout or format (a graph, a map), never a control or a theme these parts have |

## A view

```
call {route: "verb/desk/<id>/layout/add_pane", body: {kind: "taji.view", provisional: true, props: {
  title: "SPY",
  root: {type: "stack", children: [
    {type: "stat", label: "Close", format: "price", value: {product: "bars", words: {symbols: "equity:SPY", timeframe: "D", limit: "20"}, column: "close"}},
    {type: "table", source: {product: "bars", words: {symbols: "equity:SPY", timeframe: "D", limit: "20"}}, columns: [{column: "start_dt", format: "date"}, {column: "close", format: "price"}], sort: {column: "start_dt", dir: "desc"}}
  ]}
}}}
```

`provisional` floats it until the user keeps it. A binding is `get/<product>` with `words` as its query, all strings: a `stat` reads the latest row's `column`, a table every row; the columns are what that read answers. `format: "percent"` prints a value in percent, `"fraction"` a part of one (`implied_move`) as its percent. `read/catalog/pane/taji.view`'s `schema` has each node, action and `params` (a slider's value fills `$<name>` in a word). Change it with `layout/set_props`; a click or state no node has is a written pane.

## The parts

`import { Card, Grid, Section, Stack, Stat, Slider, NumberInput, Tick, TakeawayRow } from "@taji/plugin/kit"`. The layout parts, `Stat`, `Slider` and `NumberInput` stand with no props: start bare, and add a prop only to say something.

| Part | Props | Note |
|---|---|---|
| `Stack` | `row`, `gap` (`s`, `m`, `l`) | A column; `row` sets it side by side, wrapping |
| `Grid` | `min` (160 px), `columns`, `gap` | As many equal columns as fit, at most `columns`: no breakpoints to write |
| `Card` | `title`, `aside` | One subject. Do not nest cards: use `Section` inside |
| `Section` | `title`, `aside` | A titled group with no box |
| `Stat` | `label`, `value`, `unit`, `delta`, `source`, `asOf` | `delta` is the served, signed change: `-` or `−` is down, zero neutral. `source` and `asOf` name the row's provider and time |
| `Tick` | `value`, children | Around a streaming figure's words, a `Stat`'s `value` too |
| `Slider` | `label`, `value`, `min`, `max`, `step`, `unit`, `format`, `onCommit` | A guess the user sweeps |
| `NumberInput` | the same but `format` | An exact figure: a size, a strike. One out of range is refused in place |
| `TakeawayRow` | `row` | Names a row for a takeaway's `{pane, row}` |

`Segmented` picks one of two to five words, `Dropdown` one of more, `Switch` turns one thing on, `Table` draws records.

```tsx
<Section title="If it moves" aside={asOf}>
  <Slider label="Days held" unit="days" value={days} max={90} onCommit={setDays} />
  <Grid columns={3}>
    <Card><Stat label="P&L" value={row.pnl} delta={row.change_pct} source={provider} asOf={asOf} /></Card>
  </Grid>
</Section>
```

- **`onCommit`** hears the value the user let go at (pointer or key up, Enter, leaving), once. Put the read or the draft there; the part shows the value on the way itself.
- **Figures are served.** P&L, a greek, a sum with trading meaning is a product's column, never worked out in the pane. Name each figure's source and time, and say delayed where the row does.
- **`TakeawayRow`** sets the row's name alone, one to a pane, at most 40 characters. A price level is a chart's to anchor. A written pane draws in its own frame, where a takeaway finds no row: point its fact at `{pane}`.

## The trading parts

Same import. Each reads its product itself (`of={{ product, words }}`, or a `value` binding with a `column`) and says so where nothing serves it: grant the product in `[grants] reads`. A `taji.view` ejected to TSX is these parts.

| Part | Reads |
|---|---|
| `Figure`, `Live` | One column of a product's latest row, or of a `row`; `quotes` streams. `Live` flashes its moves |
| `Listing` | Any product's rows, as a table that sorts; a row's click moves the linked chart |
| `Each` | Any product's rows, its child drawn once a row |
| `Lines` | A row a point, a number column a line: a path fan's percentiles |
| `Histogram` | One number column over the rows |
| `Profile` | The latest row's lists: `price`, then one or two of sizes, as long as it |
| `Levels` | A price column and one per level; `LevelTable` takes figures already read |
| `Payoff` | `options/payoff` |
| `Smile` | `options/surface`; `tenors` adds the expiries |

`Choice` picks a word and `Do` is a button with a note. `Show` moves the linked chart. `AskAgent` drafts a question and `DraftOrder` fills the ticket (it needs `[ui] trades` and `quotes`): the user sends both. `printed(value, format, zone)` prints a figure as the parts do; `axisTicks(lo, hi, count)` gives an axis its round values.

## The look

Colour, type and space are Taji's CSS variables, never literals, so a pane follows the user's accent and contrast settings:

- Words `--ink`, secondary `--ink-2`; hints alone `--ink-3`. Grounds `--surface-1`, a card `--surface-card`, rules `--hair-glass`.
- A rise `--up-list` in words and `--up` in marks, a fall `--down`: only for direction, beside a sign. `--accent` is focus and the picked thing. Other series `--series-1` to `--series-6`.
- Type `--fs-micro`, `--fs-dense`, `--fs-body`, `--fs-ui`, `--fs-title`, `--fs-figure`; space `--sp-4` to `--sp-48`; corners `--r-card`, `--r-control`.
- Put `className="num"` on a number of your own. A part inside a `Card` or `Grid` sizes to it: for a rule of your own use `@container`, not `@media`.
