# Financial Modeling Prep

Stock data from Financial Modeling Prep (FMP) on your own API key, on any of its plans: daily bars as traded, adjusted for splits and spin-offs, or for dividends too, and last-price quotes. What your plan lacks passes to your next provider.

## Before you link

You need a Financial Modeling Prep account and its API key; the free plan, Basic, will do. FMP is data only: the key places no orders and reads no account.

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

Two reads of US stocks: daily bars and quotes. What it serves, cell by cell: [Financial Modeling Prep coverage](../../docs/reference/coverage/fmp.md).

- Bars are daily, regular session, each at its date's UTC midnight, on three price bases: adjusted for splits and spin-offs (the one answered when none is asked), as traded, and adjusted for dividends as well. FMP has no basis adjusted for splits alone, so that ask goes to the next provider.
- A quote is FMP's last regular price with the day's volume, previous close, change and percent change. FMP states no bid or ask, and not whether the price is delayed.
- One symbol is asked alone; two or more are asked as one list, 100 at most, which Basic lacks. There a list goes to the next provider whole: asked symbol by symbol, a watchlist would spend Basic's day in minutes.
- Today's forming daily bar is read off the quote.

## Behaviour and limits

Measured 2026-12-22 with a key on Basic. An entry marked `U` is inferred.

### Transport and limits

- Base `https://financialmodelingprep.com`, every route under `/stable/`; an answer is a JSON array, empty where FMP holds none.
- No answer names the plan's cap or what is left of it, so Taji counts the key's requests without a limit until FMP answers 429. It then sends nothing for 60 s, or for the `Retry-After` FMP names, and never resends the refused request. On Basic with its day spent, that is at most one refused request a minute.
- A 5xx, a timeout, a failed connect or a broken body is resent up to five times.

### Errors

- 401 is a key FMP does not know: `{"Error Message": "Invalid API KEY. …"}`. The link check refuses it in those words.
- 402 is what the plan lacks, in plain text. `Restricted Endpoint: …` is a route off the plan: Taji does not ask it again until the key is next seated, as by a relink or a restart. `Premium Query Parameter: …` is a symbol, a period or a limit off the plan: that one ask goes to the next provider, and the route is still asked for others.

### Data

- `historical-price-eod/full` is adjusted for splits and spin-offs, `/non-split-adjusted` is as traded, and `/dividend-adjusted` adds dividends: read off GE across its spin-off of 2024-04-02 and its reverse split of 2021-08-02.
- A daily answer is newest first, `from` and `to` inclusive, and holds at most 5,000 rows with nothing said of the cut. Taji follows a full page with one ending the day before its oldest date.
- FMP's `vwap` is `(open + high + low + close) / 4` on every row checked (eight), not a volume-weighted price, so a bar carries no VWAP.
- As-traded volume can hold a fraction of a share, scaled back from the adjusted figure (`U`); Taji rounds it to whole shares.
- A class of stock is spelled with a dash: `BRK.B` is `BRK-B`.

### Not read

What else FMP offers is in [Offered, not read](ARCHITECTURE.md#offered-not-read).

## Open

- A 429's body and headers: none has been seen.
- `batch-quote`'s rows and its most symbols: Basic lacks it, so its rows are taken to be `quote`'s and its lists are held to 100.
- How late a quote is in session.
- Whether `historical-price-eod/full` carries today's row before the close.
- How far back each plan's daily bars reach.

## References

- API docs: https://site.financialmodelingprep.com/developer/docs/stable (read 2026-12-22)
- Plans: https://site.financialmodelingprep.com/developer/docs/pricing
- How the plugin works and why: [Financial Modeling Prep: how it works](ARCHITECTURE.md)
