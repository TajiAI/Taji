# Drawing a view at once

Asked to show or compare figures, make this one call first, after one short sentence: read no data, search no tool and describe no route before it. The view reads its own data and says itself where a figure is missing. The user sees it part by part as you write it, so write the keys in this order: `route`, `body`; `kind`, `provisional`, `props`; in `props` `title`, `params`, `root`; in a node `type` first and `children` last, the figure that answers first.

```
call {route: "verb/desk/<id>/layout/add_pane", body: {kind: "taji.view", provisional: true, props: {title: "Against its high", params: {sym: {type: "symbol", default: "equity:NVDA"}}, root: {type: "stack", children: [
  {type: "symbol_input", param: "sym", label: "Symbol"},
  {type: "text", text: "$sym last traded at {last}. The day's change is {chg}.", figures: {last: {value: {product: "quotes", words: {symbols: "$sym"}, column: "last"}, format: "price"}, chg: {value: {product: "quotes", words: {symbols: "$sym"}, column: "change_pct"}, format: "percent"}}},
  {type: "candles", source: {product: "bars", words: {symbols: "$sym", timeframe: "D", limit: "120"}}, levels: [{label: "52-week high", tone: "accent", value: {product: "details", words: {symbols: "$sym"}, column: "high_52w"}}]}
]}}}}
```

`provisional` floats it until the user keeps it. In the same message, after that call, `read` the rows you will speak from. Then answer in at most two sentences: what stands out, each figure from a row you read. The user is looking at the view, so never list what it holds, repeat its figures in a table or explain its buttons. A refusal names what to fix: fix it and call again. The answer's `short` names each part with no data and why: change that part, or tell the user what is missing. Then look at what you drew once (`read/ui/capture`, `query: {pane}`) and fix what is cut off, empty or hard to read. A figure no column holds is a sum (below); one no sum reaches is a backend you write (`references/written.md`), its product drawn by the view; a click or state no node has is a written pane.

To change a view, write only what changes, here how many days are drawn; the rest keeps what the user moved by hand:

```
call {route: "verb/desk/<id>/layout/set_props", body: {pane: 12, edits: [{op: "replace", path: "/root/children/2/source/words/limit", value: "250"}]}}
```

`pane` is the id `add_pane` answered in `pane_ids`. `op` is `replace`, `add`, `remove`, `move`, `copy` (both `from` another path) or `test`; one that fails and none is made. A `path` runs from `props`, a `/` before each key and each list place, counted from 0; `/-` is a list's end, and a `/` inside a key is `~1`. A 409 `changed` is no fault: `now` has each path that is not as you left it, and its value. A value is the user's own hand: keep it and say so, or, where they asked you for that very change, send the same call again and it is taken. A list is its parts as they stand after an Undo, another chat or the user's hand: find your part there and write its place. A view whose `state` is `unread` was saved in a form this Taji cannot read: draw it again with `props` whole, since `edits` are refused.

- Layout: `stack {dir?, children}` (`dir` `row` or `column`), `grid {columns?, children}`, `card {title?, children, action?}`, `section {title, children}`. Side by side is a `grid` with a `card` each, titled with the name a trader says (`NVDA`).
- Words: `text {text, figures?}`, one paragraph: `{last}` prints the figure of that name, `$sym` that param. Write what stays true whatever they become (`the day's change is {chg}`, never `up {chg}`), and type no figure as digits: it goes stale. At most 500 characters, 8 figures.
- Figures: `stat {label, value, format?, delta?, delta_format?, action?}` (a price's `delta` is its day's change, so give that no figure of its own), `tick {value, format?, action?}`, `levels {price, levels: [{label, tone, value}]}` (`tone` `up`, `down`, `accent`, `blue` or `muted`).
- Sums: Taji works them out, never you. The word `calc` on any read, `name = formula` joined by `;`, adds a column each: `{type: "table", source: {product: "details", words: {symbols: "equity:NVDA,equity:AMD", calc: "off_high = quotes.last / high_52w - 1"}}, columns: [{column: "off_high", label: "Off high", format: "fraction"}]}`. On no product's rows, `calc` is the product, here a position size under two sliders: `{type: "stat", label: "Shares", value: {product: "calc", words: {calc: "risk = usd(50000) * $risk%; size = floor(risk / abs(quotes[symbols=equity:NVDA].last - $stop))"}, column: "size"}}`. A bare word is the row's column or an earlier name, `quotes.last` another product's for the row's symbol, `bars[symbols=equity:SPY&timeframe=D&limit=20].close` that read's latest. There are `+ - * / ^`, comparisons, `and or not`, `abs sqrt ln exp floor ceil round min max if`, and over a symbol's rows `sum avg stdev highest lowest first last count prev` (over the rows there are: a new listing's 200-day `avg` is of fewer, which `count` says). Adding or comparing two units, or a percent and a plain number, is refused: write `1%` or `ratio(1)`, and say what a plain number counts with `price() usd() shares() contracts() ratio() percent()`. A percent column multiplies as its hundredth, so nothing is divided by 100: `last * change_pct`, not `last * change_pct / 100`. It joins on the symbol alone, with no text, dates, loops or functions of yours: a data source you write does those.
- Rows: `table {source, columns: [{column, label?, format?}], sort?: {column, dir}}` (`dir` `asc` or `desc`), `candles {source, levels?}` (one symbol's `bars`, at most 4 `levels`), `paths {source, columns: [{column, label?, format?}]}` (one symbol's rows, a line a column), `histogram {source, column}`, `profile {source, columns: ["<name>"], marks?, line?}`, `repeat {source, template}` (a node a row, whose `value` is `{column}`).
- Options, each `{source}`: `payoff` draws `options/payoff` alone, its `symbols` one `spread:buy:1:<OCC>,sell:1:<OCC>` of 1 to 4 legs; `smile` and `surface` draw `options/surface`, its `symbols` the underlying and its `expiries` the dates, comma-separated (unset, the one nearest 30 days). Read either yourself at `read/<product>`, not `get/`.
- Controls: `slider`, `number_input`, `segmented`, `switch` and `symbol_input`, each `{param, label?}`, set one entry of `params`, which is written before `root` and which a word spells `$<name>`, digits after it its own (`TSLA270115C00$strike000` at `strike` 345 is `TSLA270115C00345000`): `params: {days: {type: "number", default: 20, min: 5, max: 60, step: 1}, side: {type: "select", default: "call", options: [{value: "call", label: "Calls"}]}, live: {type: "toggle", default: false}}`. A `symbol` param is any one item, which the user searches for: name no symbol in a title or label, and bound no slider by one symbol's price. `read/catalog/pane/taji.view`'s `schema` has `marks` and `line`.

A `value` is `{product, words, column}`, the latest row's column; a `source` is `{product, words}`, every row. `words` are strings. `format` is `price`, `percent` (`7.14` is 7.14%), `fraction` (`0.0714` is 7.14%), `ratio`, `int`, `date`, `time`, `dollars` or `text`. An `action` is `{type: "set_symbol", symbol: "equity:SPY"}`, which moves the chart, `set_param {param, value}`, `ask_draft {text}` or `stage_draft {symbol, side, qty?, price?}`, which the user sends, its `qty` and `price` strings (`"1"`).

A symbol is an item: `equity:AAPL`, `index:$SPX`, `future:ESZ26`, `crypto:BTC/USD`, `option:<OCC>`.

| Product | Words | Columns |
|---|---|---|
| `quotes` | `symbols` | `last`, `change`, `change_pct`, `bid`, `ask`, `prev_close` |
| `details` | `symbols` | `name`, `market_cap`, `pe`, `eps_ttm`, `beta`, `high_52w`, `low_52w`, `avg_volume_3m`, `next_earnings` |
| `bars` | `symbols`, `timeframe` (`1m` to `M`), `limit` | `start_dt`, `open`, `high`, `low`, `close`, `volume` |
| `statistics` | `symbols`, `from` (today), `after` (its report's date) | `price`, format `fraction`: the implied move |

Any other product is in `references/data.md` or `describe {under: "get"}`: read it once for its columns. Past earnings reactions are the `earnings-hold` playbook's, never `taji.sessions`' gaps, which are every day's.
