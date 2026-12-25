# Ladder

The Ladder is the DOM: the order book of the focused chart's symbol as a price ladder, bids left of the price column and asks right, where a click on a row places or stages an order at that price. It runs as a pane.

## Use

1. Open **Ladder** (the DOM) from the dock or the **Add pane** gallery. It follows the focused chart's symbol; the symbol button in its head (**Change symbol**) opens the symbol search.
2. Read the rows: each bid and ask bar sized by its row's depth, the last price as a chip in its row, the row of your entry tinted (hover it for Average price). Where nothing you have linked streams depth for the symbol, the pane says so beside **Link a source**, which opens Connections, and the rows show the quote's best bid and ask sizes alone. A provider you picked that cannot stream the depth says why and draws no rows.
3. The rows follow the last and recentre once it leaves them, but never while the pointer is over the rows, so a click lands on the price you aimed at; they recentre when it leaves. Turn the wheel to scroll them and hold them there; **Hold the rows** and **Follow the last** in the foot toggle the same. ⌘ with the wheel, or **Zoom out** and **Zoom in**, set how many ticks a row holds (1, 2, 5, 10, 25, 50 or 100), its sizes summed; each DOM keeps its own zoom.
4. Set the quantity with **Less**, **More** or by typing it (Shares, Contracts or Units by the instrument); each symbol keeps its own. Pick the time in force in the foot: Day or Good till canceled, and for crypto Good till canceled or Immediate or cancel.
5. Click a bid bar to buy limit, an ask bar to sell limit, at that row's price; hold ⌘ to make it a stop. The price column names the order type and the exact price while you hover. **Buy Mkt** and **Sell Mkt** send a market order of the quantity. With One-click trading off, each of these opens the ticket on the order and places nothing; with it on, the order is placed at once.
6. Your working orders sit as chips in the rows of their prices, two at one price stacked until you hover their side. Click a chip's ✕ to cancel it, or drag the chip to another row to move its price. An order past the visible rows shows as an arrow at that edge; click it to scroll there.
7. The head shows the last, its change (since the session's close once it ended, else the day's), Open P&L and Day P&L, your position (quantity @ price, or No position) and your order count. **Cancel all** cancels every working order on the symbol; **Flatten** closes the position and **Reverse** turns it. With One-click trading off each asks first (Cancel order, Close position, Reverse position). The account chip in the head names where the DOM's orders go.

## Reads

The pane's products and who serves them are [DOM](../../docs/reference/coverage/panels.md#dom-dom); its first paint is the `dom` row of [First paint](../../docs/reference/coverage/panels.md#first-paint). The book is one venue's: the pane never reads a [composite book](../taji-orderflow/README.md#composite-book).

## If it fails

- With no chart focused, the pane says "No chart". While the chart's view is still being read it draws its empty book instead.
- When the chart's view read is refused, the pane shows the kernel's words.
- With no account of the current stage trading the symbol's class, the bars and **Buy Mkt** and **Sell Mkt** are disabled, saying so (for example "No paper account trades crypto"). **Flatten** and **Reverse** are disabled with "Nothing held".
- A refusal of an order, cancel or exit, including the venue's after the kernel took the order, is shown above the rows in the kernel's words.
- A cancel or a dragged chip whose order is no longer working says "The order is no longer working"; when the orders cannot be read again it says "Couldn't confirm the order is still working; nothing sent".
- A confirm closes unsent when the symbol, the account or the position changes under it.
- When the depth stream lapses, the rows fall back to the quote's best bid and ask and the line above them says "The book lapsed" with the reason.
- When the feed redials, a book not heard from for a while says "The book is stale: last update <n> s ago" and one lost past that "Feed lost: the book is as of <time>". Either dims the bars and sizes, disables the bid and ask bars ("The book is stale") and refuses a dragged order chip ("The book is stale; nothing sent"); the next live frame restores them. "The feed is behind" is only said; the bars still trade. So is "No book update for <n> s", once 5 s pass with no depth or trade row on a live feed: a quiet symbol's book may stand unchanged that long. **Buy Mkt** and **Sell Mkt** are not guarded.
- An Open P&L off a stale mark wears a ! chip; hover it for why.
