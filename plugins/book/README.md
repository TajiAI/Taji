# Positions and orders

The Positions and orders pane shows every account of the current stage, paper or live, in one place: what you hold, your orders, your fills and the money behind them. The book chip in the top bar shows each account at a glance and picks where your orders go.

## Use

1. Open it from the dock, or add it to the canvas from All panes; a new desk has it under the chart. Size it with the sashes beside it, or Maximize it from the pane's menu.
2. With a symbol on the chart, pick that symbol in the header to scope the pane to it: one line of the merged position across your accounts (Net, Blended, Unrealized, Realized today, Stop held), then Held, by account, Working and Today's fills, each row naming its account. **Flatten** closes every account's part at market, after you confirm; a row's ✕ closes that account's part alone.
3. Pick **Everything** for the money strip (Account balance, Equity, Realized PnL, Unrealized PnL, Available funds) and the tabs: Positions, Orders, Order history, Balance history, Activity log, Trade history and Analytics. On a narrow pane the tabs that do not fit move under ⋯.
4. On Orders and Order history, filter by status (All, Working, Filled, Cancelled, Rejected). Where the kernel cut the list, the row says "Latest N of M orders". Click a column head to sort ascending, again for descending, a third time for the read's own order.
5. On a position, click ✕ to close it; right-click it for Close position, Reverse position and Create new order…. On a working order, click the pencil or right-click and choose Modify order… to open the ticket on it; click ✕ or choose Cancel order to cancel it. Every close, reverse and cancel asks you to confirm first.
6. Open the pane's ⋯ for Trading settings… and Connections….
7. Click the book chip (Paper book or Live book) for each account's Equity, Today, Buying power and State, grouped Paper and Live. Pick an account to send your orders to it, or Intelligent routing, with two or more accounts bound, to let the router pick per order. Open Accounts › and Connections… lead to those pages.

Available funds and the chip's buying power are never summed across accounts: no one account can spend the total. An account that states no balance is named as excluded from the totals.

## Reads

The pane has no coverage section of its own. Its first paint is the `trading` row of [First paint](../../docs/reference/coverage/panels.md#first-paint).

## If it fails

- A confirm closes unsent, saying why, when the stage or the position changes under it, or its account leaves the stage.
- A close, reverse or cancel the kernel refuses is reported in the kernel's words.
- When a read is refused, the money strip shows the kernel's words.
- When an account's venue reads are older than two minutes, failing or paused, the strip says so: "As of", "Not refreshed since" or "Venue paused until", with the time.
- With nothing to show, a tab says "There is no trading data here yet".
