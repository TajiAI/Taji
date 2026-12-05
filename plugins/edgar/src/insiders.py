# taji-edgar's edgartools calls for Forms 3, 4 and 5, answered as JSON text of str, bool, list and None. Line cites are
# edgartools 6.5.0, the lock's pin; its environment is its worker's (filings.py says which).
import json
import math
import numbers
import os
import re

if not os.environ.get("EDGAR_IDENTITY"):
    raise RuntimeError("EDGAR_IDENTITY is not set")

from decimal import Decimal, InvalidOperation

import pandas as pd
from edgar import Filing, configure_http
from edgar.exceptions import DataObjectError, ParsingError, http_status

# edgartools builds its own transport and reads no proxy variable (httpclient.py:473-478): its worker's proxy, where it
# has one.
configure_http(proxy=os.environ.get("HTTPS_PROXY"))

# A table cell's footnote marks, `Common Stock [F1]` or a price of `[F3]`.
FOOTNOTE = re.compile(r"\s*\[F[\d,\sF]*\]")


class RateLimited(Exception):
    pass


def limited(e):
    status = http_status(e)
    if status in (403, 429):
        raise RateLimited(f"SEC answered HTTP {status}") from None


def text(v):
    if v is None or (isinstance(v, float) and math.isnan(v)) or v is pd.NA:
        return None
    v = FOOTNOTE.sub("", str(v)).strip()
    return v or None


def number(v):
    # A number as its decimal text; a footnote, a blank, NaN or nullable NA is none.
    if isinstance(v, bool):
        return None
    if isinstance(v, numbers.Real):
        return str(v) if math.isfinite(v) else None
    v = text(v)
    if v is None:
        return None
    try:
        return str(Decimal(v.replace(",", "")))
    except InvalidOperation:
        return None


def frame(table, name):
    data = getattr(getattr(table, name, None), "data", None)
    return [] if data is None or data.empty else data.to_dict("records")


def cik(v):
    v = text(v)
    return str(int(v)) if v and v.isdigit() else v


def direct(v):
    # Table cells say `D`/`I`; a Form 3 holding says `Yes`/`No` (ownership/tables.py NonDerivativeHoldings).
    return {"D": True, "Yes": True, "I": False, "No": False}.get(text(v))


def parse(filer, company, form, filed, accession):
    # One ownership filing off its full submission text (one request; the header comes with it): the header's
    # acceptance (`YYYY-MM-DD HH:MM:SS`, New York), the issuer, the first reporting owner, and every Table I and II
    # line, transactions then holdings. A filing edgartools does not read as Forms 3, 4 or 5 has no lines.
    filing = Filing(cik=int(filer), company=company or "", form=form, filing_date=filed, accession_no=accession)
    try:
        try:
            ownership = filing.obj()
        except (DataObjectError, ParsingError):
            ownership = None
        header = filing.header
    except Exception as e:
        limited(e)
        raise
    accepted = getattr(header, "acceptance_datetime", None)
    out = {
        "accession": accession, "form": form, "filed": filed, "url": filing.url,
        "accepted": accepted.strftime("%Y-%m-%d %H:%M:%S") if accepted else None,
        "issuer_cik": None, "issuer_name": None, "symbol": None, "plan_10b5_1": None, "owner": None, "lines": [],
    }
    if ownership is None or not hasattr(ownership, "reporting_owners"):
        return json.dumps(out)
    period = text(ownership.reporting_period)
    owners = ownership.reporting_owners.owners
    first = owners[0] if owners else None
    out.update({
        "issuer_cik": cik(ownership.issuer.cik),
        "issuer_name": text(ownership.issuer.name),
        "symbol": text(ownership.issuer.ticker),
        "plan_10b5_1": ownership.aff10b5_one,
        "owner": None if first is None else {
            "cik": cik(first.cik), "name": text(first.name),
            "director": bool(first.is_director), "officer": bool(first.is_officer),
            "ten_percent": bool(first.is_ten_pct_owner), "title": text(first.officer_title),
        },
    })
    lines = out["lines"]
    for derivative, table in ((False, ownership.non_derivative_table), (True, ownership.derivative_table)):
        for r in frame(table, "transactions"):
            lines.append({
                "derivative": derivative, "security": text(r.get("Security")), "date": text(r.get("Date")),
                "code": text(r.get("Code")), "shares": number(r.get("Shares")), "acquired_disposed": text(r.get("AcquiredDisposed")),
                "price": number(r.get("Price")), "owned_after": number(r.get("Remaining")),
                "direct": direct(r.get("DirectIndirect")),
            })
    for derivative, table in ((False, ownership.non_derivative_table), (True, ownership.derivative_table)):
        for r in frame(table, "holdings"):
            held = r.get("UnderlyingShares") if derivative else r.get("Shares")
            lines.append({
                "derivative": derivative, "security": text(r.get("Security")), "date": period, "code": "holding",
                "shares": None, "acquired_disposed": None, "price": None, "owned_after": number(held),
                "direct": direct(r.get("DirectIndirect", r.get("Direct"))),
            })
    return json.dumps(out)
