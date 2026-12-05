# taji-edgar's edgartools calls for a 13F-HR's positions and SEC's Form 13F data sets, answered as plain dicts of str,
# int, bool and None, a report naming its accession. Line cites are edgartools 6.5.0, the lock's pin. Its environment is its
# worker's (filings.py says which); this module never calls set_identity.
import csv
import math
import numbers
import os
import re
import shutil
import warnings
import zipfile
from urllib.parse import urljoin

# edgartools prompts on stdin for an identity it lacks (edgar/core.py ask_for_identity).
if not os.environ.get("EDGAR_IDENTITY"):
    raise RuntimeError("EDGAR_IDENTITY is not set")

import pandas as pd
from edgar import Filing, configure_http, get_filings
from edgar.exceptions import http_status
from edgar.httpclient import uncached_http_client
from edgar.httprequests import stream_with_retry
from edgar.reference.tickers import cusip_ticker_mapping
from edgar.thirteenf.units import resolve_value_unit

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
    # A frame's empty string, NaN, missing category or nullable NA is no value.
    if v is None or (isinstance(v, float) and math.isnan(v)) or v is pd.NA:
        return None
    v = str(v).strip()
    return v or None


def number(v):
    return int(v) if isinstance(v, numbers.Real) and not isinstance(v, bool) and math.isfinite(v) else 0


def lines_of(thirteenf):
    # The positions aggregated by (CUSIP, put/call) (thirteenf/models.py:522 holdings), `Value` in dollars through
    # the resolved unit (thirteenf/units.py resolve_value_unit); a line with no CUSIP has no identity and is dropped.
    table = thirteenf.holdings
    if table is None:
        return []
    out = []
    for r in table.itertuples(index=False):
        cusip = text(r.Cusip)
        if cusip is None:
            continue
        put_call = text(getattr(r, "PutCall", None))
        out.append({
            "cusip": cusip,
            "put_call": put_call.upper() if put_call else None,
            "issuer": text(r.Issuer),
            "class_title": text(r.Class),
            "principal": text(r.Type) == "Principal",
            "shares": number(r.SharesPrnAmount),
            "value": number(r.Value),
        })
    return out


def report(cik, company, form, filed, accession):
    # One 13F-HR or 13F-HR/A: its filer's name, the amendment's type (`RESTATEMENT` replaces the report, `NEW HOLDINGS`
    # adds to it; null on an original), whether the unit of `Value` was a guess, the lines, the period of report and
    # the SGML header's acceptance (`YYYY-MM-DD HH:MM:SS`, New York; the parse has already read the header).
    try:
        filing = Filing(int(cik), company or "", form, filed, accession)
        thirteenf = filing.obj()
        with warnings.catch_warnings():
            # edgartools warns on an ambiguous unit; `ambiguous` says it.
            warnings.simplefilter("ignore")
            lines = lines_of(thirteenf)
        accepted = getattr(getattr(filing, "header", None), "acceptance_datetime", None)
        return {
            "accession": accession,
            "filer_name": text(thirteenf.management_company_name),
            "amendment": text(thirteenf.amendment_type),
            "ambiguous": bool(thirteenf.value_unit_resolution.ambiguous) and bool(lines),
            "lines": lines,
            "period": text(thirteenf.report_period),
            "accepted": accepted.strftime("%Y-%m-%d %H:%M:%S") if accepted else None,
        }
    except Exception as e:
        limited(e)
        raise


def filed(start, originals_until, until):
    # The 13F-HRs filed from `start` through `originals_until` and the 13F-HR/As through `until` (`YYYY-MM-DD`), off the
    # quarterly index (one request a quarter), oldest first; an index row carries no acceptance instant or period.
    try:
        found = get_filings(form=["13F-HR", "13F-HR/A"], amendments=True, filing_date=f"{start}:{until}")
    except Exception as e:
        limited(e)
        raise
    rows = [
        {"accession": r["accession_number"], "cik": str(r["cik"]), "company": text(r["company"]), "form": r["form"],
         "filed": str(r["filing_date"]), "accepted": None, "period": None, "items": [], "primary_doc_description": None,
         "url": None}
        for r in ([] if found is None else found.data.to_pylist())
        if r["form"] == "13F-HR/A" or str(r["filing_date"]) <= originals_until
    ]
    return sorted(rows, key=lambda r: (r["filed"], r["accession"]))


SETS_PAGE = "https://www.sec.gov/data-research/sec-markets-data/form-13f-data-sets"
# The tables the store loads; a set's zip holds others (signatures, other managers, the summary page).
TABLES = ("SUBMISSION.tsv", "COVERPAGE.tsv", "INFOTABLE.tsv")


def answered(response):
    status = response.status_code
    if status in (403, 429):
        raise RateLimited(f"SEC answered HTTP {status}")
    if status >= 400:
        raise RuntimeError(f"SEC answered HTTP {status} for {response.url}")


def sets():
    # The page's zip links, `<ddmonyyyy>-<ddmonyyyy>_form13f.zip` since 2024 and `<yyyy>q<n>_form13f.zip` before, through
    # edgartools' paced client uncached (its plain GET keeps the page in `_tcache`, which would hide a new set).
    try:
        for response in stream_with_retry(SETS_PAGE, bypass_cache=True):
            answered(response)
            page = response.read().decode()
    except Exception as e:
        limited(e)
        raise
    found = {}
    for href, name in re.findall(r'href="([^"]*?([0-9a-z-]+)_form13f\.zip)"', page, re.I):
        found.setdefault(name.lower(), urljoin(SETS_PAGE, href))
    return [{"name": name, "url": url} for name, url in found.items()]


def sizes(urls):
    # Each zip's Content-Length off a HEAD, None where SEC states none.
    out = []
    try:
        with uncached_http_client() as client:
            for url in urls:
                response = client.head(url, follow_redirects=True)
                answered(response)
                length = response.headers.get("content-length", "")
                out.append(int(length) if length.isdigit() else None)
    except Exception as e:
        limited(e)
        raise
    return out


def download(url, path):
    for response in stream_with_retry(url, bypass_cache=True):
        answered(response)
        with open(path, "wb") as f:
            for chunk in response.iter_bytes(1 << 20):
                f.write(chunk)


def read_tsv(path, columns, dtype=str):
    import pandas as pd
    # Tab-separated with no quoting: a quote is part of an issuer's name.
    return pd.read_csv(path, sep="\t", usecols=columns, dtype=dtype, quoting=csv.QUOTE_NONE, keep_default_na=False)


def units(directory):
    # The units job: each information table's `Value` unit as edgartools resolves a filing's (thirteenf/units.py:68),
    # off the cover page's report period and no schema version (the sets state none), into `units.tsv` (accession,
    # multiplier, ambiguous). Answers the accessions resolved.
    import pandas as pd
    info = read_tsv(os.path.join(directory, "INFOTABLE.tsv"),
                    ["ACCESSION_NUMBER", "VALUE", "SSHPRNAMT", "SSHPRNAMTTYPE", "PUTCALL"],
                    {"ACCESSION_NUMBER": "category", "VALUE": str, "SSHPRNAMT": str, "SSHPRNAMTTYPE": "category",
                     "PUTCALL": "category"})
    info = info.rename(columns={"VALUE": "Value", "SSHPRNAMT": "SharesPrnAmount", "SSHPRNAMTTYPE": "Type",
                                "PUTCALL": "PutCall"})
    info["Type"] = info["Type"].map({"SH": "Shares", "PRN": "Principal"})
    cover = read_tsv(os.path.join(directory, "COVERPAGE.tsv"), ["ACCESSION_NUMBER", "REPORTCALENDARORQUARTER"])
    period = dict(zip(cover["ACCESSION_NUMBER"],
                      pd.to_datetime(cover["REPORTCALENDARORQUARTER"], format="%d-%b-%Y", errors="coerce")))
    out = []
    with warnings.catch_warnings():
        warnings.simplefilter("ignore")
        for accession, lines in info.groupby("ACCESSION_NUMBER", observed=True, sort=False):
            p = period.get(accession)
            resolved = resolve_value_unit(lines, None, None if p is None or pd.isna(p) else p.to_pydatetime())
            out.append((accession, resolved.multiplier, "true" if resolved.ambiguous else "false"))
    with open(os.path.join(directory, "units.tsv"), "w", newline="") as f:
        writer = csv.writer(f, delimiter="\t", lineterminator="\n")
        writer.writerow(("accession", "multiplier", "ambiguous"))
        writer.writerows(out)
    return len(out)


def load(url, directory):
    # One set into `directory`: the zip streamed there, its three tables unzipped beside it, the zip deleted, then the
    # units job. Answers the accessions resolved.
    path = os.path.join(directory, "set.zip")
    try:
        download(url, path)
    except Exception as e:
        limited(e)
        raise
    with zipfile.ZipFile(path) as z:
        members = {os.path.basename(m).upper(): m for m in z.namelist()}
        for table in TABLES:
            if table.upper() not in members:
                raise RuntimeError(f"{url} holds no {table}")
            with z.open(members[table.upper()]) as src, open(os.path.join(directory, table), "wb") as dst:
                shutil.copyfileobj(src, dst, 1 << 20)
    os.remove(path)
    return units(directory)


def cusips(symbol):
    # Every CUSIP of edgartools' bundled table (reference/tickers.py:83) whose ticker, a class share's `-` as `.`, is
    # `symbol`.
    table = cusip_ticker_mapping().reset_index()
    tickers = table["Ticker"].astype(str).str.replace("-", ".", regex=False).str.upper()
    return sorted(set(table.loc[tickers == symbol.upper(), "Cusip"].astype(str)))
