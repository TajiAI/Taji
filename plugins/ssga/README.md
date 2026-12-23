# SSGA

State Street's free daily holdings files of its SPDR funds, with no account: the US-listed stocks a fund such as XLK holds and each one's weight, and off SPY's the members of the S&P 500, as of the last business day.

## What you get

A fund's members and weights (`constituents` of `equity:XLK`) and the S&P 500's (`index:$SPX`) with no account or key, through the `ssga` source. What it serves, cell by cell: [SSGA coverage](../../docs/reference/coverage/ssga.md).

## Use

1. Nothing to link: the source needs no account or key.
2. Read a fund's members with `GET /get/constituents?symbols=equity:XLK`, the S&P 500's with `symbols=index:$SPX`; `limit=10` is the ten largest. It takes no `at`, `from` or `to`: a file states the latest day only.
3. To stop Taji reading the file, turn the source off in Connections. Its `terms` line says why you may want to: SSGA's disclosure says the holdings content may not be reproduced, copied or transmitted without its written consent, and says nothing of automated reads. Taji fetches a fund's public file once a day for your own screen and keeps no copy outside your device.

## Behaviour and limits

Measured 2026-12-03 (M) on SPY's file, except where an entry names another fund or day, or a vendor's page (P).

`https://www.ssga.com/library-content/products/fund-data/etfs/us/holdings-daily-us-en-<ticker>.xlsx`, the fund's ticker in lower case. **No auth. No rate limit was measured. Each request returns the whole file.** SPY's, fetched 2026-12-02 (P): `200`, an OOXML workbook, "As of 01-Dec-2026". XLK, DIA and MDY answer the same columns (2026-12-22); a fund SSGA does not file, QQQ and GLD among them, answers `404` with an HTML page (2026-12-22).

Taji reads a fund, and `$SPX` off SPY's file, as the keyless source `ssga`, product `constituents` (`plugins/ssga`): one GET of the whole workbook per read, a redirect refused unfollowed, the workbook kept as its pull. A fund SSGA does not file, and a file that names no US ticker, pass the read to the next source, saying so.

The first sheet, top to bottom:

| Rows | Cells |
|---|---|
| Fund lines | `Fund Name:`, `Ticker Symbol:` and `Holdings:` beside `As of DD-Mon-YYYY` |
| Header, row 5 | `Name`, `Ticker`, `Identifier`, `SEDOL`, `Weight`, `Sector`, `Shares Held`, `Local Currency` |
| Members | one per US-listed stock: ticker letters with at most a one-letter class, `Local Currency` `USD`, `Weight` a percent of the fund |
| Listing abroad | another `Local Currency`: dropped, its ticker may be another company's in the US |
| Cash | ticker `-`, or `CASH_USD` in MDY's (2026-12-22): dropped, not a member |
| Future | ticker such as `IXTH7` in XLK's (2026-12-22): dropped |
| Contingent value right | ticker a code starting with digits (such as `2600001D`, a weight near zero): dropped |
| Footnotes | a sentence in the first cell alone, as the sheet ends: dropped |

A bond fund's file has no `Ticker` column (JNK's, 2026-12-22: `Name`, `Identifier`, `SEDOL`, `Weight`, `Coupon`), so no member. SPY's 502 members, one cash row and one contingent value right made its sheet's 504 rows on 2026-12-03.

A class share is spelled with a dot, as Taji's `equity:` is: `BRK.B`, `BF.B`.

**When a row is knowable.** The source declares each row knowable 136,800 s (38 h) after its "As of" date's 00:00 UTC (`LAG_S`). The reading behind it is one `Last-Modified`: SPY's file as of Wed 2026-12-02 was last modified Thu 2026-12-03 13:52 UTC, 37 h 52 m after that date's midnight. One observation, not a stated time.

**Live test.** `cargo test -p ssga --test live -- --ignored --test-threads=1` reads SPY's real file (no key, no order) through `Ssga` and asserts: the parse has no error; 495 to 510 members; weights summing to 99.5 to 100.5; the "As of" day within the last 5 weekdays (US Eastern, holidays not counted); `BRK.B` among the members; no member whose ticker starts with a non-letter (cash, a note, a contingent value right). Without `www.ssga.com` it prints SKIP.

## Open

- `LAG_S` rests on that one `Last-Modified` reading of 2026-12-03, of SPY's file: re-measure it over several days, across a weekend and a DST change, and on another fund's.
- Rate limit and concurrency ceiling on `www.ssga.com` (none measured).
- Whether SSGA publishes on market holidays, and what the file says then.
- No keyless file of `index:$NDX`, nor of another issuer's fund, was verified (iShares' CSV URL answered HTML and Invesco's QQQ API 406, both 2026-12-02); EDGAR N-PORT is the candidate. Membership as of a past instant is not read.

## References

- [How it works](ARCHITECTURE.md): the vendor, the code and why it is built this way.
