# Calendar

The Calendar pane shows the week's economic releases, earnings, dividends, splits and IPOs, grouped by day. Clicking any earnings, dividend, split or IPO row sets the focused chart to that symbol.

## Use

1. Open **Calendar** as a popup from the dock or add it to the canvas from the **Add pane** gallery. Size a placed pane with the sashes beside it, or click **✕** (or press `Esc` on the popup) to close it.
2. Step through weeks with **Previous week** and **Next week**, click **Today** to jump to today, or click **Pick a date** to choose a day from the month view (**Previous month** and **Next month** change months; the shown week is highlighted and today is underlined).
3. Click **Hide the days** or **Show the days** to collapse or expand the seven-day strip. Each day card shows non-zero counts for **Earnings**, **Dividends** and **IPOs**; click a day card to scroll the list to that day.
4. Open **Calendar settings** to toggle **Primary listing** (hides **Earnings** and **Dividends** rows that are not primary listings) or check **Timezone** (the display zone's UTC offset, changed from the bottom bar's clock).
5. On **Economic**, switch **Countries** between **US** and **All countries**. Rows show release time in your display zone, country flag, title, **Actual**, **Estimate** and **Prior** (with `from` where a prior value was revised). The next upcoming release highlights its time and shows **Coming soon** under **Actual**. Without a FRED key linked, a banner above the list offers **Link FRED** for US history and point-in-time values.
6. On **Earnings**, view the market's week regardless of the chart's symbol: **AM** (before the open) or **PM** (after the close), logo, symbol, company name, **Estimate EPS**, **Actual EPS**, **EPS surprise**, **Estimate revenue**, **Actual revenue** and **Revenue surprise**. Scroll sideways when the table is wider than the pane.
7. On **Dividends**, view cash dividends for the focused chart's symbol (when it is an equity) alongside market-wide splits (`Split <to>-for-<from>`), with **Amount**, **Ex-dividend date**, **Payment date** and **Dividend yield**.
8. On **IPO**, view the week's offerings by listing day with **Exchange**, **Price** (offer price or range), **Shares** and **Status**.

## Reads

Calendar draws the `calendar` panel in [Calendar (dividends, splits, earnings, economic, IPOs)](../../docs/reference/coverage/panels.md#calendar-dividends-splits-earnings-economic-ipos-calendar), reading `earnings`, `corporate_actions`, `economic` and `ipos`. Its first paint is the `calendar` row of [First paint](../../docs/reference/coverage/panels.md#first-paint).

## If it fails

- When a tab's read is unserved, the list shows `<Label> is not served by your linked providers`; on **Earnings**, **Dividends** and **IPO** it also lists unlinked providers under `Served by:` when any exist.
- When a read fails otherwise (such as a rate limit), the list shows `<Label> could not be read` with the kernel's reason when one is given.
- Days with no events in the selected week show `No events`.
