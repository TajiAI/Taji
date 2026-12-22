# taji-edgar's edgartools calls for the filings index and its full-text search, answered as plain dicts of str, list and None. Line cites are
# edgartools 6.7.0, the lock's pin. Its environment (EDGAR_IDENTITY, EDGAR_RATE_LIMIT_PER_SEC) is its
# worker's, read at import, and its cache edgartools' default `~/.edgar`, under the worker's data; this module never calls
# set_identity.
import math
import os
import re

# edgartools prompts on stdin for an identity it lacks (edgar/core.py ask_for_identity).
if not os.environ.get("EDGAR_IDENTITY"):
    raise RuntimeError("EDGAR_IDENTITY is not set")

from datetime import date, datetime, timedelta
from html import unescape
from zoneinfo import ZoneInfo

import pandas as pd
import taji
from edgar import Company, configure_http, get_filings, search_filings
from edgar.config import SEC_ARCHIVE_URL
from edgar.current_filings import iter_current_filings_pages
from edgar.exceptions import CompanyNotFoundError, http_status
from edgar.httprequests import download_text
from edgar.reference.tickers import get_company_tickers

# edgartools builds its own transport and reads no proxy variable (httpclient.py:473-478): its worker's proxy, where it
# has one.
configure_http(proxy=os.environ.get("HTTPS_PROXY"))

# `latest` walks the quarterly index a week at a time; a form SEC files rarely is not chased past a year.
WEEKS = 52

# A text search reads its newest hits' documents for their snippets, this many, each side of the match this wide.
SNIPPETS, WIDE = 10, 120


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
    v = str(v)
    return v or None


def entry(accession, cik, company, form, filed, accepted, period, items, description, fiscal_year_end=None):
    # The filing's index page, edgartools' Filing.url (_filings.py:2457).
    folder = f"{SEC_ARCHIVE_URL}/data/{cik}/{accession.replace('-', '')}"
    return {
        "accession": accession,
        "cik": cik,
        "company": company,
        "form": form,
        "filed": filed.isoformat(),
        "accepted": None if accepted is None or accepted is pd.NaT or accepted is pd.NA or accepted != accepted else accepted.isoformat(),
        "period": period,
        "items": items,
        "primary_doc_description": description,
        "url": f"{folder}/{accession}-index.html",
        "fiscal_year_end": fiscal_year_end,
    }


def index(who):
    # Every filing of the filer `who` (a symbol, or a CIK), older submissions pages included, off SEC's submissions
    # (entity/core.py:405 get_filings, which loads them all); an unknown filer has none.
    try:
        company = Company(who)
        frame = company.get_filings().to_pandas()
    except CompanyNotFoundError:
        return []
    except Exception as e:
        limited(e)
        raise
    # The submissions' `fiscalYearEnd`, `MMDD` (entity/core.py:809).
    cik, name, year_end = str(company.cik), text(company.name), text(company.fiscal_year_end)
    return [
        # SEC's submissions label the acceptance UTC (edgar/dates.py:241, entity/data.py:98).
        entry(
            r.accession_number, cik, name, r.form, r.filing_date, r.acceptanceDateTime, text(r.reportDate),
            [i.strip() for i in (text(r.items) or "").split(",") if i.strip()], text(r.primaryDocDescription),
            year_end,
        )
        for r in frame.itertuples(index=False)
    ]


def latest(forms, limit, before):
    # The newest `limit` filings of `forms`, market-wide. Without `before`, SEC's current feed (it ignores its form
    # word, so rows are filtered here) then the quarterly index; with one (`YYYY-MM-DD`), the index for days before it.
    # An index row carries no acceptance instant.
    wanted, found = set(forms), {}

    def keep(rows):
        for r in rows:
            if r["form"] in wanted and r["accession_number"] not in found:
                found[r["accession_number"]] = entry(
                    r["accession_number"], str(r["cik"]), text(r["company"]), r["form"], r["filing_date"],
                    r.get("accepted"), None, [], None,
                )

    today = datetime.fromtimestamp(taji.now(), ZoneInfo("America/New_York")).date()
    try:
        if before is None:
            for form in forms:
                for page in iter_current_filings_pages(form=form, page_size=100):
                    keep(page.data.to_pylist())
                    if sum(r["form"] == form for r in found.values()) >= limit:
                        break
            end = min((date.fromisoformat(f["filed"]) for f in found.values()), default=today)
        else:
            end = date.fromisoformat(before) - timedelta(days=1)
        weeks = 0
        while len(found) < limit and weeks < WEEKS:
            start = end - timedelta(days=6)
            week = get_filings(form=forms, amendments=False, filing_date=f"{start}:{end}")
            if week is not None:
                keep(week.data.to_pylist())
            end, weeks = start - timedelta(days=1), weeks + 1
    except Exception as e:
        limited(e)
        raise
    rows = sorted(found.values(), key=lambda r: (r["filed"], r["accepted"] or "", r["accession"]), reverse=True)
    return rows[:limit]


_tickers = None


def tickers_of(cik):
    # The tickers SEC's company tickers file lists for `cik` (reference/tickers.py:159), a class share's `-` as `.`.
    global _tickers
    if _tickers is None:
        _tickers = {}
        for r in get_company_tickers(clean_name=False).itertuples(index=False):
            _tickers.setdefault(int(r.cik), []).append(str(r.ticker).replace("-", "."))
    return _tickers.get(int(cik), [])


def plain(html):
    # A document's words: scripts, styles and the inline XBRL header dropped, tags gone, entities decoded, one space.
    html = re.sub(r"(?is)<(script|style|ix:header)\b.*?</\1>", " ", html)
    return " ".join(unescape(re.sub(r"<[^>]+>", " ", html)).split())


def snippet(url, term):
    # The first case-insensitive match of `term` in the document at `url`, WIDE characters each side; None where the
    # document cannot be read or does not hold it.
    try:
        words = plain(download_text(url) or "")
    except Exception as e:
        limited(e)
        return None
    at = words.lower().find(term.lower())
    if at < 0:
        return None
    end = at + len(term)
    return {"before": words[max(0, at - WIDE):at], "hit": words[at:end], "after": words[end:end + WIDE]}


def search(query, forms, who, start, end, limit):
    # One EFTS page of `query` (search/efts.py:573) over `who` (a symbol, a CIK, or None for every company), filed
    # `start`..`end` (`YYYY-MM-DD` both: EFTS ignores an open end), newest filed first. EFTS answers no highlight, so
    # the SNIPPETS newest hits' snippets are read off each hit's document. An unknown filer has none.
    scope = {} if who is None else {"cik": who} if isinstance(who, int) else {"ticker": who}
    try:
        found = search_filings(query, forms=forms or None, start_date=start, end_date=end, limit=limit, **scope)
    except CompanyNotFoundError:
        return {"total": 0, "hits": []}
    except Exception as e:
        limited(e)
        raise
    hits = []
    for r in found.results:
        if not r.filed:
            continue
        cik =str(int(r.cik)) if r.cik else ""
        # EFTS names a filer "Apple Inc.  (AAPL)  (CIK 0000320193)" (search/efts.py:765).
        company = text(re.sub(r"\s{2,}\([^)]*\)", "", r.company or "").strip())
        row = entry(r.accession_number, cik, company, r.form, date.fromisoformat(r.filed), None, text(r.period),
                    list(r.items), text(r.file_description))
        hits.append({"filing": row, "symbols": tickers_of(cik) if cik else [], "snippet": None, "doc": r.document_id})
    hits.sort(key=lambda h: (h["filing"]["filed"], h["filing"]["accession"]), reverse=True)
    term = (query.replace('"', " ").split() or [""])[0]
    for h in hits[:SNIPPETS]:
        f = h["filing"]
        if term and h["doc"] and f["cik"]:
            h["snippet"] = snippet(f"{SEC_ARCHIVE_URL}/data/{f['cik']}/{f['accession'].replace('-', '')}/{h['doc']}", term)
    for h in hits:
        del h["doc"]
    return {"total": found.total, "hits": hits}
