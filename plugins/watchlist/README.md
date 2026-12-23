# Watchlist

Watchlist provides three panes: **Watchlist** for your desk's symbol lists, sections, flags, quotes, and provider hotlists; **Details and news** for the picked symbol's quote, news, stats, fundamentals, and symbol notes; and **Notes** for the desk's agent and user notes feed.

## Use

1. Open **Watchlist**, **Details and news**, or **Notes** from the dock (or **Account › Watchlist** in the left bar), or add any of them to the canvas from the **Add pane** gallery. Size a placed pane with the sashes beside it.
2. Click the list menu in the header to switch among **Recently used** lists, **Rename**, **Make a copy…**, **Add section**, **Clear list**, **Create new list…**, **Upload list…** (a `.txt` file up to 250 KB and 1,000 items), **Download list**, or **Open list…** (`⇧ W`).
3. In the **Watchlists** dialog (`⇧ W`), search lists, click a **Created lists** row to open it, star a list (**Add to favorites** / **Remove from favorites**) to pin its initial in **Favorite lists** under the header, or **Rename**, **Make a copy**, or **Remove** a list. Switch to **Hotlists**, pick a market pill (or click the country selector for **Sources**), and pick one of the nine read-only lists (**Volume Gainers**, **Percent Change Gainers**, **Percent Change Losers**, **Percent Range Gainers**, **Percent Range Losers**, **Gap Gainers**, **Gap Losers**, **Percent Gap Gainers**, **Percent Gap Losers**); use **Make a copy…** in the list menu to save one to your desk.
4. Click **Add symbol** (`+`) to search and add or remove symbols. Click a row—or press `↓`/`Space` and `↑`/`⇧ Space`, wrapping at the ends—to pick and chart it on the focused chart. Widen a selection with `⇧ ↓`, `⇧ ↑`, or `⌘ A`, clear it with `Esc`, and remove selected rows with `Delete`, `Backspace`, or **Remove** (`✕`). Click **Symbol**, **Last**, **Chg**, **Chg%**, **Vol**, **Ext**, or an added column's head to sort ascending or descending, and **Return to custom watchlist order** (`↺`) to restore your list order.
5. Click a row's flag gutter, press `⌥ ↵`, or right-click a row for **Flag/Unflag**, the seven flag colors, **Unflag all symbols**, **Add to watchlist**, **Add to compare**, **Add note for**, **Add section**, and **Add symbol**. Click **Watchlist settings** (`⋯`) to toggle columns (**Last**, **Change**, **Change %**, **Volume**, **Extended hours**), **Remove** a column added from a table pane or by your agent, and set **Logo** and **Symbol** or **Name** display. An added column follows the figures under its label, empty where its product or table has no row; **Last** is the price **Chg** and **Chg%** are of, the session's close once it ended, and **Ext** the move since; hover a cell for its label, the table it reads, and who served it when.
6. Click **Advanced view** for the full-window view with **Overview** (**Price**, **Financials**, **Performance**, **Risk**, and **Technicals** column sets, **Download list**, and **Symbol types** and **Stock sectors** charts), **Earnings**, **Dividends** (**By ex-dividend date** / **By payment date**), and **News**; clicking a row charts it and closes the view.
7. The **Details and news** pane follows the watchlist's picked row (or the charted symbol) and shows its identity, last price and change (with **Pre-market**, **Post-market**, **Overnight**, or **Closed** outside regular hours), volume bar, news, **Key stats** (**Show more** / **Show less**), and equity fundamentals sections, a fund's ten largest **Holdings** among them. Click **Metrics** for **Financials**, **Documents**, **Insider trades**, **Fund holdings**, or **Ownership stakes**, **Details settings** (`⋯`) to toggle sections, or **Add note** to open **Symbol notes** (and **All notes**).
8. Open the **Notes** pane from the dock or gallery for active and fired watches under **Watching** above desk notes grouped by day.

## Reads

Watchlist draws the panels documented in five sections of [panels.md](../../docs/reference/coverage/panels.md):

- [Watchlist](../../docs/reference/coverage/panels.md#watchlist-watchlist)
- [Details](../../docs/reference/coverage/panels.md#details-details)
- [Financials volume](../../docs/reference/coverage/panels.md#financials-volume-financials-volume)
- [Advanced](../../docs/reference/coverage/panels.md#advanced-advanced)
- [Hotlists and screener](../../docs/reference/coverage/panels.md#hotlists-and-screener-hotlists-screener)

Its first-paint frames are the `watchlist`, `details`, `financials-volume`, `advanced`, and `notes` rows of [First paint](../../docs/reference/coverage/panels.md#first-paint).

## If it fails

- Without an active desk, Watchlist and Notes show `No desk`.
- When a watchlist read is refused, the header and column heads render with the kernel's refusal below them; refused edits appear beneath the list.
- Delayed, refused, or lapsed symbol quotes show `Delayed`, `Not live`, or `Disconnected` chips in the row and Details.
- When `get/details` is refused (other than `not_served`), Details shows a refusal notice and Advanced view prints the refusal in the symbol's name cell. A symbol with neither details nor a quote shows `No linked source has anything on <symbol>.`
- In Advanced view, unserved column sets (**Performance**, **Risk**, **Technicals**) or tabs whose reads fail across every symbol show the unserved state.
- An unserved hotlist reports why (`Link a provider in Connections to see this list`, `Every linked provider's data is off: turn one on in Connections to see this list`, `No linked provider ranks this list`, or `The provider listed no symbols`).
- **Upload list…** refuses files over 250 KB, invalid formats, or lists over 1,000 items, and lists skipped or ambiguous tickers after import.
- In **Notes**, a refused read without cached notes shows the refusal and an empty desk shows `No notes yet`; in **Symbol notes**, an empty symbol shows `Write your first note`, an empty **All notes** list shows `No notes yet`, and refused writes appear under the composer.
