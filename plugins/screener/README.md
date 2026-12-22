# Stock Screener

The Screener pane lists equity rows from the kernel's screener read, which the kernel filters and sorts as you ask, and loads any picked row into the focused chart.

## Use

1. Open **Screener** as a popup from the dock or add it to the canvas from the **Add pane** gallery. Size a placed pane with the sashes beside it, or click **✕** (or press `Esc` on the popup) to close it.
2. Choose **Maximize** in the pane head's **⋮** menu to fill the canvas with the pane, and **Restore** to return to the split layout.
3. Filter rows from the filter bar:
   - Click a pill (`Index`, `Price`, `Chg %`, `Mkt cap`, `P/E`, `EPS dil growth`, `Div yield %`, `Sector`, `Analyst rating`, `Perf %`, `Revenue growth`, `PEG`, `ROE`, `Beta`, `Recent earnings date`, `Upcoming earnings date`) to set a rule. Numeric pills take **Above** or **Below** with a number (including `K`, `M`, `B`, or `T` suffixes) and **Apply**; date pills take **After** or **Before**; text pills list values present in the loaded rows. **Apply** works on `Price`, `Chg %` and `Vol`, the figures the read serves; on any other pill it is disabled with `Comes with live screener data`.
   - Click **Clear** (`✕`) on an active pill to clear it, or open **More** (`⋯`) and choose **Reset all filters**.
   - Click **Add filter** (`+`) or press `Shift+F` with the screener focused to open **Filters**, search by name, or browse the eight groups (`Security info`, `Market data`, `Technicals`, `Financials`, `Valuation`, `Growth`, `Margins`, `Dividends`) to add a pill.
4. Switch columns with **Column sets**: in a narrow pane, pick one of the 13 sets (`Custom`, `Overview`, `Performance`, `Technicals`, `Extended hours`, `Forecasts`, `Valuation`, `Dividends`, `Profitability`, `Income statement`, `Balance sheet`, `Cash flow`, `Per share`) from the **Column sets** dropdown; in a wide pane, click a set button in the strip or pick the remaining sets under **More**. The **View type** dropdown stays on **Table**, and **Refresh** re-reads the screener.
5. Click any column header (including **Symbol**, which shows the current row count) to sort descending, and click it again to toggle ascending; a new screen sorts by `Chg %`, descending. Rows missing a value for the sorted column stay at the bottom. A column the read serves no figure for shows `—` and does not sort (`Comes with live screener data`); `Custom`, the set a new screen shows, holds only `Price`, `Chg %` and `Vol`, which it serves.
6. Click a row (or press `Enter` or `Space` on a focused row) to chart its symbol. With the screener focused, press `↓` or `Space` to chart the next row and `↑` or `Shift+Space` to chart the previous row.
7. Click **Screener settings** to open the **Table** tab, toggle **Name**, **Logo**, **Symbol type**, and **Currency** units (**Symbol** stays on), and click **Ok**.
8. The **General** settings (**Auto-refresh**, **Convert financials**) are disabled.

## Reads

The pane draws [Hotlists and screener](../../docs/reference/coverage/panels.md#hotlists-and-screener-hotlists-screener) using `get/screener` for `equity` rows on the `percent_change_gainers` list, its applied pills the read's `where` word and its sort its `sort_by`. Its first paint is the `hotlists-screener` row of [First paint](../../docs/reference/coverage/panels.md#first-paint).

## If it fails

- When nothing linked serves `screener` or the read returns no rows with no pill applied, the pane shows `The screener is not served by your linked providers`, any reason the kernel gives, and `Served by:` with unlinked providers that serve `screener`.
- When the read fails with another refusal or error, the pane shows `The screener could not be read` with the kernel's reason or error message.
- When the kernel's filters exclude every row of the list (including rows that lack a value for a filtered field), the table shows `No symbols match these filters`.
