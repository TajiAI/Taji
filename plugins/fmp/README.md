# Financial Modeling Prep

Company and market data from Financial Modeling Prep (FMP) on your own API key, on any of its plans: financial statements, analyst targets, earnings, dividends, news, insider and congressional trades, the economic calendar, and the prices of stocks, indexes, crypto and forex. What your plan lacks passes to your next provider.

## Before you link

You need a Financial Modeling Prep account and its API key; the free plan, Basic, serves [part of it](#what-you-get). FMP is data only: the key places no orders and reads no account.

### Access

- One static key, sent in the `apikey` header; no OAuth, expiry or refresh. It is on your dashboard at https://site.financialmodelingprep.com/developer/docs/dashboard.
- Plans are at https://site.financialmodelingprep.com/developer/docs/pricing. Basic answers 250 requests a day; the paid plans count by the minute.

## Link

Start `fmp` from Connections in the window, or run `taji link fmp`. It takes the API key, which Taji seals in the vault.

### Linking

| Step | URL | Needs (`yours`?) |
|---|---|---|
| `plan` | https://site.financialmodelingprep.com/developer/docs/pricing | `yours` (account, and payment for a paid plan) |
| `key` | https://site.financialmodelingprep.com/developer/docs/dashboard | none once signed in (copy the key) |

The form's step words are not sourced from the vendor: the dashboard was not walked signed in.

## What you get

What it serves, cell by cell: [Financial Modeling Prep coverage](../../docs/reference/coverage/fmp.md). Your plan decides how much of it answers. Of the symbols FMP opens to it, Basic answers daily bars, one symbol's quote, company details and pay, statements five periods back, yearly estimates, earnings, dividends and splits, and the market's movers and latest insider and congressional trades. Minute bars, live prices, news, IPOs, the economic calendar, screens, quarterly estimates, rating changes, earnings calls, members and holdings, and one stock's or person's insider and congressional trades need a paid plan (measured 2026-12-22).

- **Prices.** Daily bars of stocks, indexes, crypto and forex, and regular-session minutes of stocks and indexes, from 1m up. A stock's daily bars come on three price bases: adjusted for splits and spin-offs (the one answered when none is asked), as traded, and adjusted for dividends as well; its minutes on the first two. FMP has no basis adjusted for splits alone, so that ask goes to the next provider. A quote is the last price and the day's figures, with no bid or ask.
- **Live prices.** On a plan with FMP's WebSocket, the quotes, with bid and ask, and the trades of stocks, crypto and forex as they happen.
- **Companies.** Search, listing and company details; income, balance and cash flow statements, annual and quarterly, up to 30 years; share float; analysts' price targets and buy, hold and sell counts; their estimates by period, and each firm's rating changes.
- **Earnings calls.** The list of a stock's calls, and one call's text by speaker.
- **Events.** Earnings with estimates, dividends, splits and spin-offs, of one stock or of the whole market; coming and priced IPOs; every country's economic releases with their estimates.
- **News and screens.** Stories and press releases; the day's gainers, losers and most active; a stock screen on FMP's own filters.
- **Disclosures.** Insiders' trades, senators' and representatives' trades, executives' pay, the members of the S&P 500, Nasdaq-100 and Dow, and a fund's US-listed holdings by weight.

## Behaviour and limits

Measured 2026-12-22 with a key on Basic. An entry marked `U` is inferred.

### Transport and limits

- Base `https://financialmodelingprep.com`, every route under `/stable/`; an answer is a JSON array, empty where FMP holds none.
- No answer names the plan's cap or what is left of it, so Taji counts the key's requests without a limit until FMP answers 429. It then sends nothing for 60 s, or for the `Retry-After` FMP names, and never resends the refused request. On Basic with its day spent, that is at most one refused request a minute.
- A 5xx, a timeout, a failed connect or a broken body is resent up to five times.

### Errors

- 401 is a key FMP does not know: `{"Error Message": "Invalid API KEY. …"}`. The link check refuses it in those words.
- 429 is a key out of requests: `{"Error Message": "Limit Reach . …"}`, with no `Retry-After` and no word of which limit or when it resets. An unknown key gets a 401 even then, so a key out of requests still links.
- 402 is what the plan lacks, in plain text. `Restricted Endpoint: …` is a route off the plan: Taji does not ask it again until the key is next seated, as by a relink or a restart. `Premium Query Parameter: …` is a symbol, a period or a limit off the plan: that one ask goes to the next provider, and the route is still asked for others.

### Limits

- A 402 that names the most rows a plan allows (`'limit' must be between 0 and 5`) is learned per route: the ask is resent once at that number, and every later ask of that route goes out at it. The answer then holds that many of the newest rows, and a span older than all of them passes to the next provider.
- Fundamentals and news are served without the part of them a plan lacks. Dividends with splits, and the Senate with the House, are each one answer: a plan that lacks either half passes that ask to the next provider.

### Bars and quotes

- `historical-price-eod/full` is adjusted for splits and spin-offs, `/non-split-adjusted` is as traded, and `/dividend-adjusted` adds dividends: read off GE across its spin-off of 2024-04-02 and its reverse split of 2021-08-02.
- A daily answer is newest first, `from` and `to` inclusive, and holds at most 5,000 rows with nothing said of the cut. Taji follows a full page with one ending the day before its oldest date.
- FMP's `vwap` is `(open + high + low + close) / 4` on every row checked (eight), not a volume-weighted price, so a bar carries no VWAP.
- As-traded volume can hold a fraction of a share, scaled back from the adjusted figure (`U`); Taji rounds it to whole shares. An index and a currency pair carry no volume.
- Minute bars are stamped on New York's clock, regular session alone. Crypto and forex minutes are not read: their clock is unmeasured.
- One symbol's quote is asked alone; two or more are asked as one list, 100 at most, which Basic lacks. There a list goes to the next provider whole: asked symbol by symbol, a watchlist would spend Basic's day in minutes.
- Today's forming daily bar is read off the quote; a currency pair has none, since FMP's day for it is not UTC's.
- A class of stock is spelled with a dash: `BRK.B` is `BRK-B`. Another market's symbol, with a `.` suffix, is dropped from every market-wide answer.

### Live prices

FMP's shapes here are off its docs, for Basic has no WebSocket.

- Each class has a socket of its own, opened for the first symbol watched and closed after the last. An index does not stream.
- FMP refuses the login of a plan without it in the words it has for an unknown key. The key was accepted when it was linked, so Taji reads the refusal as the plan's and the next provider streams; an ask pinned to FMP is refused `your plan does not stream equity quotes`, by its class and product.
- After a drop Taji dials again in 5 s, then at doubling waits up to 60 s. What was missed is not sent again.
- A frame's time names no unit, so Taji reads the unit off its size. A price or size of 0 is left empty. FMP does not say whether its stream is delayed.
- A notice that breaks an earlier trade is counted in Taji's log, not served.

### Fundamentals

- A statement is known when its filing was accepted: `acceptedDate`, New York time.
- FMP writes 0 for a figure it does not hold, so a line of 0 is left out.
- Net income is stated before the noncontrolling interest's share, as EDGAR's is; debt includes leases; prepaids are part of other current assets. FMP names no filing, so `accession` is null.
- Float, targets and analyst counts are as they stand, known when fetched.

### Calendars

- A market calendar answers only the 90 days before `to`, and says nothing of the rest. Taji asks a longer span 90 days at a time.
- `earnings-calendar` holds at most 4,000 rows and drops the oldest without a word, so a full answer is asked again from its oldest day.
- Basic's calendars list only the symbols Basic serves.
- An earnings row is known at its date's end, or when fetched if sooner, and `verified` where FMP calls the date confirmed. FMP states no surprise; the kernel computes it.
- A dividend's `amount` is as paid, not adjusted, and carries no currency. A spin-off carries no ratio: FMP's figures there are a price factor.
- An IPO row states a price range, one price once priced, and no filing date or currency.

### Economic

Measured 2026-12-22 on 89 days, 7,159 rows.

- `economic-calendar` needs a paid plan. Times are UTC. A figure's `unit` is `%`, `K`, `M`, `B` or `T`, or none on an index; FMP does not say whether a scaled figure is a count or money, so Taji states it in ones with no unit, and a headline US event's in that event's own unit (payrolls in `thousands`).
- A name ends in its period: `Unemployment Rate (Feb)`. The one US row without one that shares a dated row's name and time is U-6, which Taji drops.
- FMP writes `UK`; Taji's `country` is ISO's `GB`.
- **A zero print comes as a blank**, and so does a figure not out yet. Taji cannot tell them apart and leaves both empty. With a FRED key, the headline US figures come from FRED, zeros included.
- FMP says only the figure before, never what it was revised from.

### News and screens

- Taji asks one route for at most 250 stories; a stock's answer is its news and its press releases together. A time is New York's. FMP states no body, author or category.
- FMP repeats a story for each symbol it names; Taji makes them one row.
- A screen's `filter` takes FMP's own tags, `tag=value` joined by `;`: `marketCapMoreThan`, `priceLowerThan`, `sector`, `exchange` and the rest of `TAGS` in `src/market.rs`. FMP ignores a tag it does not know, so Taji refuses one. A screen holds at most 1,000 rows, actively traded ones alone.

### Disclosures

- An insider or congressional row states its filing day, not its time, so it is known at that day's end in New York, or when fetched if sooner. Pay is known at its proxy's acceptance.
- FMP writes 0 for a price or a pay figure it does not hold: both are left empty.
- A stock's or an insider's trades are read back a year unless you give `from`, five pages of 1,000 at most. The market's latest insiders are one page, 100 rows unless you give `limit`; Congress's latest go back to `from`, five pages at most. Where the pages stop short of your `from`, the answer says how far back they go; a span older than all of them passes to the next provider.
- A member of Congress is found by last name (`politician=`), the kernel keeping the full name. FMP states no party.
- An index's members come as they stand, with no weight; only `$SPX`, `$NDX` and `$DJI`. A fund's holdings carry their weight; cash, bonds and other markets' listings are left out.

### Analysts and earnings calls

FMP's shapes here are off its docs and clients, for Basic lacks all but one of the routes.

- An estimate is the consensus as it stands, known when fetched: revenue, EPS, EBITDA, EBIT and net income, each with its low, mean and high. FMP counts analysts for revenue and EPS alone, and states no currency, so `unit` is null.
- A rating joins a firm's grade and its price target where the firm has exactly one of each that day in New York. A grade on a stock states its day alone, so it is known when that day ends, or when fetched if sooner.
- FMP's words for an action are free text. One that is not surely an upgrade, downgrade, initiation, maintenance or reiteration is left null.
- A target is the split-adjusted one where FMP states it. `price_then` is the price as it was posted, left out where the target was adjusted since: the two would be on different sides of the split. The target before it is never stated.
- The market's latest ratings are read off its newest 250 grades and 250 targets, fewer with a smaller `limit`. A stock's targets are the newest 250; with `from`, Taji pages back to it, five pages at most.
- A call (`call=2025Q3`) is FMP's fiscal quarter, a row per speaker's turn. Its text names speakers and not their roles; a line is a new turn where it opens with a capitalised name and a colon.

### Not read

What else FMP offers is in [Offered, not read](ARCHITECTURE.md#offered-not-read).

## Open

- When Basic's day resets, and whether a paid plan's 429 names a wait.
- `batch-quote`'s rows and its most symbols: Basic lacks it, so its rows are taken to be `quote`'s and its lists are held to 100.
- The clock of crypto and forex minutes.
- Whether any answer tells a zero economic print from a blank.
- How late a quote is in session.
- What the sockets answer on a plan that has them: the words of an accepted login, each class's frames, a time's unit, the most symbols one socket takes, and whether FMP pings.
- Whether `historical-price-eod/full` carries today's row before the close.
- How far back each plan's bars reach.
- Whether the rating routes' stamps are New York time, as every other FMP stamp measured is.

## References

- API docs: https://site.financialmodelingprep.com/developer/docs/stable (read 2026-12-22)
- Plans: https://site.financialmodelingprep.com/developer/docs/pricing
- How the plugin works and why: [Financial Modeling Prep: how it works](ARCHITECTURE.md)
