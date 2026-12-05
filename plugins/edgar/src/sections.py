# taji-edgar's edgartools call for a filing's sections, answered as plain dicts of str, list and None. Line cites are
# edgartools 6.5.0, the lock's pin. Its environment is its worker's, read at import; see filings.py.
import os
import re

if not os.environ.get("EDGAR_IDENTITY"):
    raise RuntimeError("EDGAR_IDENTITY is not set")

from edgar import configure_http, get_by_accession_number
from edgar.company_reports import CurrentReport, TenK, TenQ
from edgar.exceptions import DataObjectError, ParsingError, TransportError, http_status

# edgartools builds its own transport and reads no proxy variable (httpclient.py:473-478): its worker's proxy, where it
# has one.
configure_http(proxy=os.environ.get("HTTPS_PROXY"))

ACCESSION = re.compile(r"\d{10}-\d{2}-\d{6}")
DOCUMENT = "document"
TITLE_MAX = 200


class RateLimited(Exception):
    pass


def limited(e):
    status = http_status(e)
    if status in (403, 429):
        raise RateLimited(f"SEC answered HTTP {status}") from None


def item_id(item):
    # `Item 1A` is `item1a`, `Item 5.02` `item5.02`; a 10-Q's `Part II, Item 1A` is `partii-item1a`.
    return re.sub(r"\s+", "", item).lower().replace(",", "-")


def extract(report, item):
    # The filing's own text of the item; None where edgartools finds none (6.x raises SectionNotFoundError on []).
    try:
        text = report[item]
    except TransportError as e:
        limited(e)
        raise
    except Exception as e:
        limited(e)
        return None
    return text if text and text.strip() else None


def title_of(item, text):
    # The item's heading as the filing states it: the text's first line when it opens with "Item", else the item's name.
    first = next((line for line in (text or "").splitlines() if line.strip()), "")
    first = " ".join(first.split())
    return first[:TITLE_MAX] if re.match(r"item\b", first, re.IGNORECASE) else item


def sections(accession, section):
    # The sections of `accession`'s form (a 10-K's or 10-Q's `items`, an 8-K's), else one "document" of the filing's whole
    # text; `text` only on `section`'s row, else null. None where EDGAR holds no such filing.
    if not ACCESSION.fullmatch(accession):
        return None
    try:
        filing = get_by_accession_number(accession)
        if filing is None:
            return None
        header = filing.header
        accepted = header.acceptance_datetime if header else None
        try:
            report = filing.obj()
            items = report.items if isinstance(report, (TenK, TenQ, CurrentReport)) else []
        except (DataObjectError, ParsingError):
            report, items = None, []
        rows = []
        for item in items:
            text = extract(report, item)
            row = {"id": item_id(item), "title": title_of(item, text), "text": None, "failed": text is None}
            if row["id"] == section:
                row["text"] = text
            rows.append(row)
        if not rows:
            text = filing.text() if section == DOCUMENT else None
            rows.append({"id": DOCUMENT, "title": filing.form, "text": text or None, "failed": section == DOCUMENT and not text})
        if section is not None:
            rows = [r for r in rows if r["id"] == section]
    except Exception as e:
        limited(e)
        raise
    return {
        "accession": accession,
        "cik": str(filing.cik),
        "form": filing.form,
        "filed": str(filing.filing_date),
        # The SGML header's acceptance, New York time (sgml/sgml_header.py:453); pre-2001 filings state none.
        "accepted": accepted.strftime("%Y-%m-%d %H:%M:%S") if accepted else None,
        "sections": rows,
    }
