# Reference

Reference provides panes for a stock's **Financials**, **News**, and SEC **Filings** (filings, fund holdings, ownership stakes, and insider trades). It also draws the Details pane's **News** card and stock sections.

## Use

1. Open **Financials**, **News**, or **Filings** from the dock or gallery to follow the focused chart's symbol. You can also open **Financials**, **Documents**, **Insider trades**, **Fund holdings**, or **Ownership stakes** from the Details pane's **Metrics** menu, from Details section buttons (**More financials**, **More holdings**, **More seasonals**, **See forecast**, and the **News** card's **More events**), or from chart event popovers (**See all…**).
2. On **Financials**, switch tabs across **Overview**, **Statements**, **Statistics**, **Dividends**, **Earnings**, **Forecast**, **Segments**, and **Executives** (**Search metrics** and **Share** are disabled until supported; **Segments** shows an empty state). A fund's tabs are **Holdings** and **Dividends**.
3. On **Overview**, toggle **Annual** | **Quarterly** on **Performance** and **Revenue to profit conversion**, or click **Growth and Profitability** to jump to **Statements**.
4. On **Statements**, pick **Income statement**, **Balance sheet**, or **Cash flow**, toggle **Annual** | **Quarterly**, and switch **Latest** | **As first reported** (enabled when filing vintages are served). Expand chevron rows for child lines, hover a figure to see its provider (`From <provider>`), click a restated dot for **First reported** and **Restated** filings, or click a period's document icon to open that period's 10-K or 10-Q in a right drawer.
5. On **Statistics**, view ratios grouped under **Key stats**, **Valuation**, **Profitability**, **Liquidity**, and **Solvency**. On **Executives**, view summary compensation (**Executive**, **Salary**, **Bonus**, **Stock awards**, **Option awards**, **Non-equity**, **Other**, **Total**) grouped by fiscal year.
6. On **Forecast**, view what analysts expect of the stock: **Price target** (a track from the lowest target to the highest with the mean and the last price on it), **Analysts' views** (how many say **Buy**, **Hold**, or **Sell**), **Estimates** (toggle **Annual** | **Quarterly**, and expand a line for its **High**, **Low**, and **Analysts**), and **Rating changes** (each firm's action, with its rating and target before and after). A part nothing serves says so on its own.
7. On **Earnings**, view reported and estimated EPS by quarter, then **Reports**, five years of them with the next one first, marked **Upcoming** (**Report date**, **Fiscal period**, and EPS and revenue each reported, estimated, and surprise). Under **Calls**, click a call to read its transcript in a right drawer.
8. On **Dividends**, view five years of cash dividends by ex-date, as bars and as **Payments** (**Ex-date**, **Amount**, **Paid**, **Record**, **Declared**). On a fund's **Holdings**, view up to 100 holdings, the largest first (**Symbol**, **Weight**, **Name**, **Last**, **Change**, **Sector**), and click one to chart it.
9. On **News**, click any headline row to open the article dialog, step with **Previous story** and **Next story**, and close with **Close** or Escape.
10. On **Filings**, switch between **Events** (filter by **All**, **Earnings**, or **Corporate events** and the document dropdown) and **Filings** (filter by form family), search full text in **Search `<symbol>` filings**, or click **All companies** to search **SEC filings • Every company**. Click any event chip or row to open the filing viewer, pick a section in **Sections** (including Item 1A **Added** / **Removed** risk-factor changes), or click **Open on SEC**.
11. From **Fund holdings**, filter holders by **All**, **New**, **Added**, **Reduced**, or **Sold out**, click a holder to open its **13F portfolio**, or click **All funds** for the **Funds** directory. From **Ownership stakes**, review 13D/13G filers and amendment chains, or click **All companies** for **Activist stakes • Every company**. From **Insider trades**, filter Form 3/4/5 rows by transaction kind and role, click an insider for all their companies, or click **All companies** for **Insider buys • Every company** (**Any value**, **100 K+**, **1 M+**, **Open-market only**, and role).
12. In the Details pane for a stock, use the **Settings** (`…`) menu to show or hide **Latest news**, **Income statement**, **Seasonals**, **Analyst rating**, **Options** (**ATM IV term structure** and **Volatility curve**, noted `Indicative prices, not the market` when indicative), and placeholder sections. A fund has **Holdings**, its ten largest by weight with **More holdings**, in place of **Income statement** and **Analyst rating**.

## Reads

Reference draws six sections of the panel coverage table and nine rows of [First paint](../../docs/reference/coverage/panels.md#first-paint):

- [News](../../docs/reference/coverage/panels.md#news-news) (`news` in First paint)
- [Filings](../../docs/reference/coverage/panels.md#filings-filings) (`filings` in First paint)
- [Fund holdings](../../docs/reference/coverage/panels.md#fund-holdings-holdings) (`holdings` in First paint)
- [Ownership stakes](../../docs/reference/coverage/panels.md#ownership-stakes-stakes) (`stakes` and `stakes-feed` in First paint)
- [Insider trades](../../docs/reference/coverage/panels.md#insider-trades-insiders) (`insiders` in First paint)
- [Financials](../../docs/reference/coverage/panels.md#financials-financials) (`financials`, `financials-statistics`, and `financials-executives` in First paint)

## If it fails

- While reads are pending, **Overview** shows empty **Performance** and **Revenue to profit conversion** cards, **Statistics**, **Executives**, and **Holdings** show their table headers, **Forecast**, **Earnings**, and **Dividends** show their cards, and SEC tables show their column headers. On a new device, **Fund holdings** and **Funds** note that the first 13F read downloads SEC's data sets and takes a few minutes.
- When a read is refused or unserved, pages show `<label> is not served by your linked providers` or `<label> could not be read`, the kernel's reason if given, and `Served by:` with any unlinked providers that serve it; **News**, **SEC filings** and **Financials** on a chart of a class no provider serves them for show `<label> is not served on <class> by any provider` alone.
- When a served read returns no rows, **Earnings** shows `No earnings reported by <symbol> in the last five years.` and `No earnings calls held for <symbol>.`, and **Dividends** `No dividends from <symbol> in the last five years.` Where no provider serves calls, **Calls** alone says so.
- When a served read returns no matching rows, each SEC page states why (such as `No <symbol> filings of these forms.`, `No filing holds those words.`, `13F lines are keyed by CUSIP, and none is known for <symbol>.`, or `No 13D or 13G on <symbol>.`). A filing section without extracted text shows `This section could not be read here.` with an **Open on SEC** link.
- In Details, **Options** shows the kernel's refusal line on error or `No listed expiries` when empty; **Seasonals** shows the unserved state on refusal, `No daily bars` when empty, or the error message.
