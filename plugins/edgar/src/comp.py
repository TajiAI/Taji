# taji-edgar's edgartools call for a DEF 14A's summary compensation table, answered as plain dicts of str, int and None, each naming its accession. Line
# cites are edgartools 6.5.0, the lock's pin. Its environment (EDGAR_IDENTITY) is its worker's; this module never calls
# set_identity.
import math
import numbers
import os

import pandas as pd

if not os.environ.get("EDGAR_IDENTITY"):
    raise RuntimeError("EDGAR_IDENTITY is not set")

from edgar import Filing, configure_http
from edgar.exceptions import http_status
from edgar.proxy import ProxyStatement

# edgartools builds its own transport and reads no proxy variable (httpclient.py:473-478): its worker's proxy, where it
# has one.
configure_http(proxy=os.environ.get("HTTPS_PROXY"))


class RateLimited(Exception):
    pass


def limited(e):
    status = http_status(e)
    if status in (403, 429):
        raise RateLimited(f"SEC answered HTTP {status}") from None


def text(v):
    # A frame's empty string, NaN or nullable NA is no value.
    if v is None or (isinstance(v, float) and math.isnan(v)) or v is pd.NA:
        return None
    v = " ".join(str(v).split())
    return v or None


def dollars(v):
    # A cell the table leaves blank reaches here as None, NaN or pd.NA.
    return int(v) if isinstance(v, numbers.Real) and not isinstance(v, bool) and math.isfinite(v) else None


def comp(accession, cik, company, form, filed):
    # One DEF 14A's summary compensation table (proxy/core.py:560), a row per executive and fiscal year as filed, and the
    # header's acceptance, `YYYY-MM-DD HH:MM:SS` New York time (sgml/sgml_header.py:453). A fetch fails loudly; a table
    # edgartools cannot read has no rows, and `error` says so.
    filing = Filing(int(cik), company or "", form, filed, accession)
    try:
        header = filing.header
    except Exception as e:
        limited(e)
        raise
    accepted = header.acceptance_datetime if header is not None else None
    out = {"accession": accession, "accepted": accepted.strftime("%Y-%m-%d %H:%M:%S") if accepted else None, "rows": [], "error": None}
    try:
        frame = ProxyStatement(filing).summary_compensation_table
    except Exception as e:
        limited(e)
        return {**out, "error": f"{type(e).__name__}: {e}"}
    if frame.empty:
        return {**out, "error": "no summary compensation table"}
    out["rows"] = [
        {
            "name": text(r.name), "title": text(r.title), "year": int(r.year),
            "salary": dollars(r.salary), "bonus": dollars(r.bonus), "stock_awards": dollars(r.stock_awards),
            "option_awards": dollars(r.option_awards), "non_equity": dollars(r.non_equity_incentive),
            "pension_change": dollars(r.pension_change), "other": dollars(r.other_compensation), "total": dollars(r.total),
        }
        for r in frame.itertuples(index=False)
    ]
    return out
