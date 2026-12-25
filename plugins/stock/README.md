# Stock panes

Three panes the kernel's own `taji` plugin declares, which draw whatever an answer, a kept tool or you point them at: **Table** draws a product's rows or a stored table, **Card** draws a study, in counts beside its base rate, and **View** draws sentences, figures, tables, sliders and charts your agent laid out as data, with no code. Your agent opens them when it answers with figures; they float over the desk until you keep one.

## Use

1. **Table**: a header button sorts its column (ascending, descending, then as served); the sort is kept with the pane. Click a row's symbol to set the followed chart to it. Focus a figure to see which provider served it, when, and when it became knowable.
2. **Card**: the lead says how often the move happened against how often it happens on any bar, in counts. The bands are the 10th to 90th and 25th to 75th percentiles of the paths after like events, with the median as a line; the distribution counts the returns at the horizon in 1% bins beside the base's. Under 30 separate periods there are no bands: each case is drawn and listed.
3. **View**: let go of a slider and its figures are read again at the new value; pick another symbol and the sentence, the candles and their levels are that one's. Hover or focus a figure Taji worked out to see its formula. A button on it moves the followed chart, drafts a question to your agent or fills your ticket; you send both. **Eject to TSX** opens the same view as a pane whose code is yours to change.
4. An answer floats over the desk; press **⌘ S** to keep it as a docked pane, or close it.

## Reads

Each pane reads what its props name: Table a product (`GET /get/<product>`) or a stored table (`GET /read/desk/<id>/tables/<table>`), Card a study (`GET /read/desk/<id>/studies/<study>`) or a product's latest row, View each part's own product, never your account's. The first paint of Table and Card is the `stock-table` and `stock-card` rows of [First paint](../../docs/reference/coverage/panels.md#first-paint).

## If it fails

- With nothing chosen yet, Table shows `No table yet: ask your agent for one` Card `No study or product chosen for this card.`
- A read the kernel refuses shows its reason; a figure no provider served is left empty, never zero, and the gap names the providers tried.
- A study still running shows how many symbols it has read.
