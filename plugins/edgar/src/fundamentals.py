# taji-edgar's edgartools calls for a filing's standardized statements, answered as plain dicts of str, float, list and
# None, each naming its accession. Line cites are edgartools 6.5.0, the lock's pin. Its environment is its worker's (filings.py says which).
import math
import numbers
import os
import re

# edgartools prompts on stdin for an identity it lacks (edgar/core.py ask_for_identity).
if not os.environ.get("EDGAR_IDENTITY"):
    raise RuntimeError("EDGAR_IDENTITY is not set")

from edgar import configure_http, get_by_accession_number
from edgar.exceptions import http_status
from edgar.xbrl.presentation import StatementView
from edgar.xbrl.standardization.reverse_index import get_reverse_index

# edgartools builds its own transport and reads no proxy variable (httpclient.py:473-478): its worker's proxy, where it
# has one.
configure_http(proxy=os.environ.get("HTTPS_PROXY"))

TYPES = (("IncomeStatement", "income"), ("BalanceSheet", "balance"), ("CashFlowStatement", "cash_flow"))
SHARES = "dei:EntityCommonStockSharesOutstanding"
ACCESSION = re.compile(r"\d{10}-\d{2}-\d{6}")


class RateLimited(Exception):
    pass


def number(v):
    # A value as decimal text: edgartools parses facts to float, and repr keeps every digit it holds.
    if isinstance(v, bool) or not isinstance(v, numbers.Real) or not math.isfinite(v):
        return None
    return str(int(v)) if float(v).is_integer() else repr(float(v))


def usd(unit):
    # Most file `usd`; MSFT `U_USD`, and `U_iso4217USD` through FY2022.
    u = (unit or "").lower().removeprefix("u_").removeprefix("iso4217")
    return u.lstrip(":_") == "usd"


def confidence(index, concept, industry):
    # The confidence of the gaap_mappings.json entry that chose the row's standard (reverse_index.py lookup).
    result = index.lookup(concept, industry=industry)
    c = result.confidence if result else None
    return float(c) if isinstance(c, (int, float)) else None


def statements(accession):
    # The three face statements' non-abstract, non-dimensional rows (xbrl/xbrl.py:2033 get_statement), each with the
    # standard edgartools maps it to (xbrl/standardization/core.py:1037), none where it maps none, and each period's raw
    # USD value keyed as edgartools keys periods; and the cover's share count; the acceptance is the SGML header's, New York time (sgml/sgml_header.py:453).
    # No items where the filing has no XBRL.
    if not ACCESSION.fullmatch(accession):
        raise LookupError(f"no filing {accession}")
    try:
        filing = get_by_accession_number(accession)
        if filing is None:
            raise LookupError(f"no filing {accession}")
        accepted = filing.header.acceptance_datetime
        accepted = accepted and str(accepted)
        x = filing.xbrl()
        if x is None:
            return {"accession": accession, "accepted_et": accepted, "items": []}
        items, index, industry = [], get_reverse_index(), x.standardization.industry
        for t, statement in TYPES:
            raw = x.get_statement(t, view=StatementView.SUMMARY)
            for r in x.standardization.standardize_statement_data(raw, t):
                if r.get("is_abstract") or r.get("is_dimension"):
                    continue
                units = r.get("units") or {}
                values = {k: number(v) for k, v in (r.get("values") or {}).items() if usd(units.get(k))}
                values = {k: v for k, v in values.items() if v is not None}
                standard = r.get("standard_concept") or None
                if values:
                    items.append({"statement": statement, "concept": r["concept"], "standard": standard,
                                  "confidence": confidence(index, r["concept"], industry) if standard else None,
                                  "values": values})
        shares = {}
        for f in x.facts.query().by_concept(SHARES, exact=True).by_dimension(None).execute():
            v = number(f.get("numeric_value"))
            if v is not None and f.get("period_key"):
                shares[f["period_key"]] = v
        if shares:
            items.append({"statement": "cover", "concept": SHARES, "standard": "SharesOutstanding",
                          "confidence": None, "values": shares})
        return {"accession": accession, "accepted_et": accepted, "items": items}
    except Exception as e:
        status = http_status(e)
        if status in (403, 429):
            raise RateLimited(f"SEC answered HTTP {status}") from None
        raise
