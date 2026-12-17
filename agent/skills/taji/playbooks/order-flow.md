---
id: order-flow
question: What is the tape and the book doing at this price?
params: {"symbol": {"about": "The item whose book and prints are read", "fills": "symbol", "default": "crypto:BTC/USD"},
  "product": {"about": "The values product read for today's delta, one row a second", "default": "taji-orderflow.delta"},
  "column": {"about": "The column of its latest row", "default": "delta"}}
steps:
  - {"read": {"as": "delta", "product": "$product", "symbols": ["$symbol"], "column": "$column"}}
---
## When

The user scalps off the book and the prints and asks what they show at a price: where size rests, who is hitting it, whether it holds. Taji draws and reads what a provider's book and tape state; it predicts nothing from them. Ask once for a fact only the user holds (the span, the price in question), stating the default you will take.

## Say

Draw it: `call verb/desk/<id>/chart/add_indicator {definition: <id>}` for each of `taji-orderflow.liquidity` (the heatmap: the peak resting size at every price, both sides), `taji-orderflow.footprint` (size by price inside each bar, sold left, bought right) with `taji-orderflow.stats` (each bar's delta and volume at its foot), `cvd` (cumulative delta), `taji-orderflow.prints` (bubbles by size and side) and `taji-orderflow.largest` (the largest single order resting at each price). Say which the symbol's provider serves: `read read/data/coverage`; a class or provider with no book or no tape draws nothing, and the pane says so. The delta from `delta`, the latest second's buy minus sell, and that a print's side is the kernel's: the venue's where it states one, else the quote standing at it, else the tick rule, so every figure drawn from it is an estimate.

Keep the book and prints with no pane open: `commit verb/ui/settings/set {key: "recorder_tape", value: [<the whole list, this item added>]}`; a pane holding an order-flow layer records its symbol on its own. `read read/recorder` says what is held and `recorder_tape_days` and `recorder_tape_gb` how much; Taji records from the moment it is told, no earlier.

Read history off the store, never a vendor: `read get/depth?symbols=<item>&from=<s>&to=<s>&tape=5s&ticks=100` for the book (a frame per bucket from `100ms` to `1d`, a `peak` per level, `spans` naming each recorded run and every gap between), `get/trades?…&tape=ticks` for each print and `tape=1s` for a second's volumes by side. A span with a gap is told as a gap: the heatmap hatches it.

A study over the tape: `call verb/desk/<id>/studies/run` with a product column `{name: "trades", column: "buy_volume", words: {tape: "1s"}}` (also `sell_volume`, `volume`, `close`), as `references/data.md` says. Quote the card's sentence as it states it, `Recorded history starts on <day>.`, and count nothing before that day. Under the floor, no rate; each case singly. Every gap with the providers tried, what was assumed, and the card's fixed line, word for word.

## Never

That a wall holds, is pulled or will be hit, which side wins, or a price to buy, sell or stop at. Replaying a book Taji never recorded: nothing before the recorder began holds it, a vendor's older book is not read through, and Taji has no replay of the recorded book yet. A figure that did not come from a read or a study, a delta or a side stated as the venue's where the kernel estimated it, or an order placed from any of it.

## Keep

The symbol on `recorder_tape`, on the user's yes: its book and tape are the only history a later study can use. A price alert at the level the user watches.
