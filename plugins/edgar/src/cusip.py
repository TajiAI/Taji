# taji-edgar's CUSIP lookup, off edgartools' bundled table (no request). Line cites are edgartools 6.5.0, the lock's pin.
import os

if not os.environ.get("EDGAR_IDENTITY"):
    raise RuntimeError("EDGAR_IDENTITY is not set")

from edgar.reference.tickers import get_ticker_from_cusip


def tickers(cusips):
    # The ticker of each CUSIP the table holds (reference/tickers.py:623), a class share's `-` as `.`.
    found = {c: get_ticker_from_cusip(c) for c in cusips}
    return {c: t.replace("-", ".") for c, t in found.items() if t}
