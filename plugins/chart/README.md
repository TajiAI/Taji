# Chart

The chart pane draws a symbol's bars at an interval, with your drawings, indicators, alerts, orders and positions over them, and lets you trade from the plot. Each pane has its own head tools and bottom bar, and the focused chart draws the drawing strip under its legend.

## Use

1. **Change the symbol.** Click the symbol pill in the top bar (Change symbol, ⌘⇧T), or type a letter on the chart, and pick a result in the search. **Compare symbol** (+ in the head) draws a second symbol over the chart; its legend row's eye hides it and Remove drops it.
2. **Change the interval.** Open **Change interval** in the head for the Minutes, Hours and Days lists; star a row to keep it in the head, or pick **Add custom interval…**. Typing a digit or a comma on the chart opens the Change interval box: a number is minutes, a number and H, D, W or M is hours, days, weeks or months (2H, 3D). **Bar's style** picks Candles, Bars, Line, Heikin Ashi, Renko and the rest. The bottom bar holds the date-range presets, go to date, the clock in your display zone and, on a stock, the session and ADJ.
3. **Draw.** Pick a tool on the focused chart's drawing strip (cursor, Trendline, Horizontal line, Rectangle, Fib retracement, Text, Measure, the last tool picked from **All tools**, or **All tools**) and draw; Escape drops the tool. A row's star adds it to the favourite drawing tools toolbar. **More drawing options** holds Magnets, Keep drawing, Lock, Hide, Sync (in the layout) and Remove. Click a drawing for its floating toolbar: Templates, colours, width, line style, Settings, Add alert, Lock, Remove and More. Escape or a click off it deselects it.
4. **Add indicators** ([Indicators](../indicators/README.md)). Click **Indicators** (or press `/`), search or browse Favorites, My scripts and Technicals, and pick one: it binds at its defaults and the dialog stays open. The caret beside Indicators lists your starred scripts and holds Templates (Save indicator template…, Open template…). Hover an indicator's legend row for Hide, Settings, Remove and More; Settings opens its Inputs, Style and Visibility, each edit previewing on the chart, Ok keeping it as one undo step and Cancel taking it back.
5. **Trade from the chart.** With an account that trades the symbol on the stage:
   - The legend's **Sell** and **Buy** show the bid, the ask and the spread between them. A click is a market order of the ticket's size: the ticket opens on it, or with One-click trading on, it places. ⇧S and ⇧B do the same.
   - The price axis's **+**, or a right-click on the plot, offers an order at that price. The row stages a draft: its take and stop chips and the ticket appear, and the ticket's Submit places it (on a live account, after its Confirm). **Add order on … at …** stages a limit there; ⇧T opens the ticket on a Market buy.
   - A staged line's Buy or Sell chip places it, behind a confirm unless One-click trading is on; tap its Market or Limit word to switch between the two. Drag a line to reprice it; with One-click trading off, a sent order dragged holds its new price behind Discard | Confirm. A working order takes TP and SL chips, Modify order and Cancel order; a position's pill takes Reverse position and the chip its protection lacks.
   - Draw a **Long position** or **Short position** (Forecasting and measurement tools), set its Risk in dollars or percent of the account's equity, and click **Stage**: the ticket takes a limit at its entry with its target and stop as one bracket pair, sized by that risk.

   [Place and cancel orders](../../docs/guide/trading.md) covers the ticket, live confirms and your agent's orders.
6. **Set an alert.** Click **Alert** (⌥A), or Add alert on a drawing or the plot's right-click menu, set the Condition, Trigger, Expiration, Message and Notifications, and click **Create**. The **Alerts** pane (dock, gallery or Account › Alerts) lists your alerts and, under Log, what fired.
7. **Tune the chart.** The head's gear opens Settings: the draft previews on the chart, Ok keeps it as one undo step. Its Trading tab turns on One-click trading. The plot's right-click menu holds Reset chart view, Table view (the bars and plots as a `Data table` pane) and Chart template.
8. **See who serves the chart.** The legend's chip names the provider answering the chart and how much of its tightest rate limit the chart spends; click it for who served each stretch of the chart, and pick one source or Auto.

The head's link dot joins the chart to a group of charts that change symbol and interval together ([Desks and panes](../../docs/guide/desks.md)).

## Reads

- [Chart bars and quotes](../../docs/reference/coverage/panels.md#chart-bars-and-quotes-chart)
- [Chart events](../../docs/reference/coverage/panels.md#chart-events-chart-events)
- [Symbol search](../../docs/reference/coverage/panels.md#symbol-search-symbol-search)
- [Symbol info](../../docs/reference/coverage/panels.md#symbol-info-symbol-info)

Its first paints are the `chart`, `chart-events`, `bottombar`, `alerts`, `symbol-search` and `symbol-info` rows of [First paint](../../docs/reference/coverage/panels.md#first-paint).

## If it fails

- An interval or an indicator the kernel refuses is said in a line under the pane's head.
- A chart Taji cannot read says "Taji could not read this chart" and the kernel's words; a feed that answers no bars says why in the pane.
- The legend's status pill carries `D` for a delayed feed and `!` for one stale or down; click it for the feed and when it last ticked.
- With no live quote, Buy or Sell reads a dash and is disabled. An order row that cannot place yet is disabled, its tooltip saying why.
- An order, a stage or a reprice the kernel refuses is reported in the kernel's words.
- An indicator that faults wears a red ! before its legend name; click it for the fault's kind, message and line.
