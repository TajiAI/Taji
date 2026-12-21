# Drawing a view with Taji's parts

One set of parts draws both a `taji.view` and a pane you write. Take the lowest rung that shows the answer:

| Rung | When |
|---|---|
| A stock pane | One already shows it: `read/catalog?kind=pane` |
| `taji.view`, where `describe`'s `AgentPaneKind` lists it | Figures, tables, sliders and Taji's own charts laid out from data alone: no code, no expressions |
| A written pane (`references/written.md` § A pane) of these parts | It needs state, a layout or a click the view has no node for |
| The same pane with `Chart` from `@taji/plugin/chart` | Marks on axes: it brings the ticks, tooltip and arrow keys |
| Your own `<svg>` | A shape `Chart` has no mark for, up to about a thousand nodes. Label it: capture and a screen reader read its text |
| `<canvas>` | More marks than that, or one redrawn on each tick. It has no text, so state its figures beside it |
| An npm package | A hard layout or format (a graph, a map), never a control or a theme these parts have |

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

## The look

Colour, type and space are Taji's CSS variables, never literals, so a pane follows the user's accent and contrast settings:

- Words `--ink`, secondary `--ink-2`; hints alone `--ink-3`. Grounds `--surface-1`, a card `--surface-card`, rules `--hair-glass`.
- A rise `--up-list` in words and `--up` in marks, a fall `--down`: only for direction, beside a sign. `--accent` is focus and the picked thing. Other series `--series-1` to `--series-6`.
- Type `--fs-micro`, `--fs-dense`, `--fs-body`, `--fs-ui`, `--fs-title`, `--fs-figure`; space `--sp-4` to `--sp-48`; corners `--r-card`, `--r-control`.
- Put `className="num"` on a number of your own. A part inside a `Card` or `Grid` sizes to it: for a rule of your own use `@container`, not `@media`.
