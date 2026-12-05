# taji-edgar's edgartools call for Schedule 13D and 13G, answered as plain dicts of str, int, bool and None, each naming its accession. Line cites are
# edgartools 6.5.0, the lock's pin. Its environment (EDGAR_IDENTITY) is its worker's; this module never
# calls set_identity.
import os

if not os.environ.get("EDGAR_IDENTITY"):
    raise RuntimeError("EDGAR_IDENTITY is not set")

from datetime import datetime

from edgar import Filing, configure_http
from edgar.beneficial_ownership import Schedule13D, Schedule13G
from edgar.exceptions import http_status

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
    v = " ".join(str(v).split()) if v is not None else ""
    return v or None


def cik_of(v):
    v = (str(v) if v is not None else "").strip()
    return str(int(v)) if v.isdigit() else None


def day(v):
    # A schedule's dates are `MM/DD/YYYY` (the XML's dateOfEvent); anything else is no date.
    try:
        return datetime.strptime(str(v).strip(), "%m/%d/%Y").date().isoformat()
    except ValueError:
        return None


def schedule(accession, cik, company, form, filed):
    # One filing's reporting persons off its Schedule 13D or 13G (beneficial_ownership/schedule13.py:479 from_filing, which
    # reads the structured XML, else the SGML header's filers: no figures), and the header's acceptance, `YYYY-MM-DD
    # HH:MM:SS` New York time (sgml/sgml_header.py:453). A fetch fails loudly; a filing edgartools cannot parse has `error`.
    filing = Filing(int(cik), company or "", form, filed, accession)
    try:
        header = filing.header
    except Exception as e:
        limited(e)
        raise
    accepted = header.acceptance_datetime if header is not None else None
    out = {"accession": accession, "accepted": accepted.strftime("%Y-%m-%d %H:%M:%S") if accepted else None, "error": None}
    try:
        s = (Schedule13D if "13D" in form else Schedule13G).from_filing(filing)
    except Exception as e:
        limited(e)
        return {**out, "error": f"{type(e).__name__}: {e}"}
    issuer, structured = s.issuer_info, s.has_structured_data
    purpose = text(s.items.item4_purpose_of_transaction) if "13D" in form else None
    persons = [
        {
            "cik": None if p.no_cik else cik_of(p.cik),
            "name": text(p.name),
            "shares": p.reported("aggregate_amount"),
            "percent": None if p.reported("percent_of_class") is None else repr(float(p.reported("percent_of_class"))),
        }
        for p in s.reporting_persons
    ]
    return {
        **out,
        "structured": structured,
        "issuer_cik": cik_of(issuer.cik),
        "issuer_name": text(issuer.name),
        "cusip": text(issuer.cusip) or text(s.security_info.cusip),
        "event_date": day(s.date_of_event),
        "purpose": purpose,
        "amendment_number": s.amendment_number,
        "persons": persons,
    }
