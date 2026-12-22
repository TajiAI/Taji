# Cboe

Cboe's free daily history of its indexes, with no account: you read each day's close of SPX, VIX, VIX1D and VVIX since each began, and the open, high and low of VIX and VIX1D, a day's row known early the next morning.

## What you get

Daily history for SPX, VIX, VIX1D and VVIX with no account or key, through the `cboe-daily` source (`index_daily`). What it serves, cell by cell: [Cboe coverage](../../docs/reference/coverage/cboe-daily.md).

## Behaviour and limits

Measured 2026-08-01 to 2026-11-11; each entry carries its own date.

Volatility indices: `https://cdn-api.cboe.com/api/global/us_indices/daily_prices/<SYM>_History.csv`. **No auth. Cboe states no rate limit (its [VIX historical data](https://www.cboe.com/tradable-products/vix/vix-historical-data/) and [Terms](https://www.cboe.com/terms) pages, fetched 2026-12-02), and none was measured. Each request returns the entire history.**

Taji reads `$SPX`, `$VIX`, `$VIX1D` and `$VVIX` as the keyless source `cboe-daily`, product `index_daily` (`plugins/cboe-daily`): one GET of a symbol's whole CSV per released day, a redirect refused unfollowed, the page kept as its pull.

Measured 2026-11-11: `cdn.cboe.com` answers each file `307` with `location` on `cdn-api.cboe.com`, which answers `200` for VIX, SPX, VIX1D and VVIX in the same CSV shape.

Cboe's [Terms](https://www.cboe.com/terms) (dated 2022-11-16) allow one copy "for your personal non-commercial use", forbid storing it "in an electronic retrieval system" without Cboe's consent, and say the data "are not intended for trading purposes". Taji keeps each file it reads in your local store; the source can be turned off in Connections.

VIX history reaches 1990; VIX9D, VIX3M, VIX6M, VVIX, VXN, RVX and VIXEQ are shorter. **In the CSV, SPX, VVIX and VIXEQ are close-only;** the `delayed_quotes` JSON (`.../delayed_quotes/charts/historical/_<SYM>.json`) carries OHLC (measured 2026-08-01). Indices carry no volume.

Measured 2026-09-25 (03:25 UTC), `curl -sI` and one GET each: `200`, `text/csv`, `cache-control: max-age=60, s-maxage=900`, `last-modified` 2026-09-23 01:51 UTC (09/22's row posted 21:51 EDT, so `cboe-daily` declares a row knowable 100,800 s after its midnight stamp: 00:00 EDT / 23:00 EST), LF endings, dates `MM/DD/YYYY`.

| CSV | Header | First row | Rows | Newest row |
|---|---|---|---|---|
| `VIX1D` | `DATE,OPEN,HIGH,LOW,CLOSE` | 05/13/2022 | 1,093 | 09/22/2026 |
| `SPX` | `DATE,SPX` | 01/02/1975 | 13,039 | 09/22/2026 |
| `VIX` | `DATE,OPEN,HIGH,LOW,CLOSE` | 01/02/1990 | 9,278 | 09/22/2026 |
| `VVIX` (2026-10-08) | `DATE,VVIX` | 03/06/2006 | 5,120 | 10/07/2026 |

## Open

- Rate limit and concurrency ceiling on `cdn-api.cboe.com` (only one GET per symbol measured).
- Idle connection close timeout on `cdn-api.cboe.com`.
- Exact daily publish time across DST transitions (21:51 EDT measured once for 2026-09-22).
- CSV headers and row counts for `VIX9D`, `VIX3M`, `VIX6M`, `VXN`, `RVX` and `VIXEQ`.

## References

- [How it works](ARCHITECTURE.md): the vendor, the code and why it is built this way.
