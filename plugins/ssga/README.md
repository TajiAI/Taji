# SSGA

State Street's free daily holdings file of its SPDR S&P 500 ETF (SPY), with no account: the members of the S&P 500 and each one's weight, as of the last business day.

## What you get

The S&P 500's members and weights with no account or key, through the `ssga` source (`constituents` of `index:$SPX`). What it serves, cell by cell: [SSGA coverage](../../docs/reference/coverage/ssga.md).

## Use

1. Nothing to link: the source needs no account or key.
2. Read an index's members with `GET /get/constituents?symbols=index:$SPX`. It takes no `at`, `from` or `to`: the file states the latest day only.
3. To stop Taji reading the file, turn the source off in Connections. Its `terms` line says why you may want to: SSGA's disclosure says the holdings content may not be reproduced, copied or transmitted without its written consent, and says nothing of automated reads. Taji fetches the public file once a day for your own screen and keeps no copy outside your device.

## Behaviour and limits

Measured 2026-12-03 (M), except where an entry names another day or a vendor's page (P).

`https://www.ssga.com/library-content/products/fund-data/etfs/us/holdings-daily-us-en-spy.xlsx`. **No auth. No rate limit was measured. Each request returns the whole file.** Fetched 2026-12-02 (P): `200`, an OOXML workbook, "As of 01-Dec-2026".

Taji reads `$SPX` as the keyless source `ssga`, product `constituents` (`plugins/ssga`): one GET of the whole workbook per read, a redirect refused unfollowed, the workbook kept as its pull.

The first sheet, top to bottom:

| Rows | Cells |
|---|---|
| Fund lines | `Fund Name:`, `Ticker Symbol:` and `Holdings:` beside `As of DD-Mon-YYYY` |
| Header, row 5 | `Name`, `Ticker`, `Identifier`, `SEDOL`, `Weight`, `Sector`, `Shares Held`, `Local Currency` |
| Members | one per holding: ticker a symbol, `Weight` a percent of the fund |
| Cash | ticker `-`: dropped, not a member |
| Contingent value right | ticker a code starting with digits (such as `2600001D`, a weight near zero): dropped, a fund holding and no index member |
| Footnotes | a sentence in the first cell alone, as the sheet ends: dropped |

A member is a row whose ticker starts with a letter; the sheet's 502 members, one cash row and one contingent value right made its 504 rows on 2026-12-03.

A class share is spelled with a dot, as Taji's `equity:` is: `BRK.B`, `BF.B`.

**When a row is knowable.** The source declares each row knowable 136,800 s (38 h) after its "As of" date's 00:00 UTC (`LAG_S`). The reading behind it is one `Last-Modified`: the file as of Wed 2026-12-02 was last modified Thu 2026-12-03 13:52 UTC, 37 h 52 m after that date's midnight. One observation, not a stated time.

**Live test.** `cargo test -p ssga --test live -- --ignored --test-threads=1` reads the real file (no key, no order) through `Ssga` and asserts: the parse has no error; 495 to 510 members; weights summing to 99.5 to 100.5; the "As of" day within the last 5 weekdays (US Eastern, holidays not counted); `BRK.B` among the members; no member whose ticker starts with a non-letter (cash, a note, a contingent value right). Without `www.ssga.com` it prints SKIP.

## Open

- `LAG_S` rests on that one `Last-Modified` reading of 2026-12-03: re-measure it over several days, across a weekend and a DST change.
- Rate limit and concurrency ceiling on `www.ssga.com` (none measured).
- Whether SSGA publishes on market holidays, and what the file says then.
- `index:$NDX` is `not_served`: no keyless member file was verified (iShares' CSV URL answered HTML and Invesco's QQQ API 406, both 2026-12-02); EDGAR N-PORT is the candidate second provider. A fund's holdings as an item, and membership as of a past instant, are not read.

## References

- [How it works](ARCHITECTURE.md): the vendor, the code and why it is built this way.
