#!/usr/bin/env python3
"""The EDGAR walk: SEC's filings through edgartools on the kernel's Python.

Usage: plugins/edgar/scripts/edgar_walk.py <port> <step>. Prints numbered PASS/FAIL checkpoints and
exits with the FAIL count. The operator owns the kernel (see
AGENTS.md), launched keyless on empty state and store dirs; this script never
boots one. Each step reads sec.gov a few times, edgartools pacing them under
SEC's 10 a second.

Steps:
  filings         AAPL's index (timed: the first call starts edgartools on the
                  one python thread every provider shares), a 10-K among its
                  rows with an accession and `knowable_utc`, the second ask
                  reused, and an unknown symbol no rows.
  filings-events  AAPL's 8-Ks, 100 by default, each with items, flags and an
                  event; a 10-Q shares its earnings title with an 8-K.
  filings-search  `tariff` in 10-Ks across companies, newest filed first, with
                  `summary.total` and snippets; with `symbols=equity:AAPL` only AAPL's.
  sections        AAPL's latest 10-K lists its items with `item1a-changes`
                  after `item1a`, `item1a` answers text, `item1a-changes` both
                  lists against the prior 10-K, a 10-Q lists its parts' items,
                  an 8-K its items, a proxy statement one `document`, an
                  unknown accession is 404, and `at` before the acceptance
                  answers no rows.
  insiders        AAPL's last 365 days of Forms 3, 4 and 5 (timed: one request
                  per filing), their kinds, values and summary, the second ask
                  reused, Tim Cook's CIK across Apple and Nike, and the
                  market's newest Form 4s, filed today or the last weekday
                  before it (one request per filing, 100 of them).
  holdings-fund   Berkshire Hathaway's 13F-HR (CIK 1067983) through the
                  kernel's figures: the latest quarter with a status on every
                  line, a sold-out line as shares 0 and the summary's figures
                  against the rows; a 2022 report (values filed in thousands)
                  in dollars; a read at a past instant; a second ask reused;
                  Vanguard (102909), which files 13F-NT, a notice and no rows;
                  an unknown filer no rows.
  holdings        SEC's Form 13F data sets (timed: the first read downloads
                  the newest two, about 200 MB): AAPL's holders in the newest
                  held quarter with a status, `pct_of_shares_out` and the
                  summary's CUSIP and two quarters; SPY's off edgartools'
                  CUSIP; the directory's funds, most bought and most sold; a
                  read before every held quarter no rows; a `/fetch` of four
                  quarters quoted in bytes (a dry run: nothing downloads).
  stakes          AAPL's 13G history (both form eras, amendments linked to their
                  originals, reused on a second ask), CVR Energy's Icahn 13D
                  chain, the market's newest 13Ds, and a `from` that leaves an
                  amendment's original out.
  comp            AAPL's last five years of proxies: its named executives with
                  blank cells null, a `from` that keeps the newest proxy only,
                  an unknown symbol no rows and no symbol a 400.
  all             every step above, in order.

A run's output is also written to <state dir>/edgar-walk-<step>-<UTC instant>.txt (walklog.py).

Env: TAJI_STATE_DIR, required (the kernel's, for its wire token).
"""
import datetime, json, os, re, sys, time, urllib.error, urllib.parse, urllib.request
from decimal import Decimal
from zoneinfo import ZoneInfo
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "..", "engine", "crates", "taji", "scripts"))
import walklog, wirearrow

STEPS = ("filings", "filings-events", "filings-search", "sections", "insiders", "holdings-fund", "holdings", "stakes",
         "comp")
if len(sys.argv) != 3 or sys.argv[2] not in STEPS + ("all",):
    print(f"usage: edgar_walk.py <port> {'|'.join(STEPS)}|all"); sys.exit(2)
base = f"http://127.0.0.1:{int(sys.argv[1])}"
state_dir = walklog.state_dir()
walklog.tee(state_dir, f"edgar-walk-{sys.argv[2]}")


def get(path, payload=None):
    with open(os.path.join(state_dir, "wire-token")) as f:
        headers = {"x-taji-token": f.read().strip(), "content-type": "application/json"}
    data = None if payload is None else json.dumps(payload).encode()
    try:
        with urllib.request.urlopen(urllib.request.Request(base + path, data, headers), timeout=900) as r:
            return r.status, wirearrow.body(r.headers.get("content-type"), r.read())
    except urllib.error.HTTPError as e:
        return e.code, e.read().decode()


def read(product, **words):
    started = time.monotonic()
    st, body = get(f"/get/{product}?{urllib.parse.urlencode({**({} if 'symbols' in words else {'class': 'equity'}), **words})}")
    return st, body, time.monotonic() - started


def filings(**words):
    return read("filings", **words)


n, fails = 0, []
def check(what, ok, *lines):
    global n; n += 1
    print(f"\nSTEP {n} · {what}\n    {'PASS' if ok else 'FAIL'}", flush=True)
    for line in lines: print("   ", line, flush=True)
    if not ok: fails.append(what)


def rows(body):
    return body.rows if isinstance(body, wirearrow.Arrow) else []


def summary(body):
    return json.loads(body.meta.get("summary", "{}")) if isinstance(body, wirearrow.Arrow) else {}


def step_filings():
    st, aapl, took = filings(symbols="equity:AAPL")
    check("AAPL's filings answer", st == 200 and rows(aapl), f"status {st} · {len(rows(aapl))} rows · {took:.2f} s · {str(aapl)[:200]}")
    tenk = next((r for r in rows(aapl) if r["form"] == "10-K"), None)
    check("a 10-K with an accession and knowable_utc", tenk is not None and tenk["accession"] and tenk["knowable_utc"] > 0,
          json.dumps(tenk, default=str)[:400])
    check("each row names AAPL's CIK and the symbol", rows(aapl) and all(r["cik"] == "320193" and r["symbols"] == ["AAPL"] for r in rows(aapl)),
          f"{len({r['cik'] for r in rows(aapl)})} CIK(s)")
    st, again, took_again = filings(symbols="equity:AAPL")
    check("the second ask is reused", st == 200 and len(rows(again)) == len(rows(aapl)) and took_again < 1, f"status {st} · {took_again:.2f} s")
    st, unknown, _ = filings(symbols="equity:ZZZZQQ")
    check("an unknown symbol answers no rows", st == 200 and isinstance(unknown, wirearrow.Arrow) and not rows(unknown),
          f"status {st} · {str(unknown)[:200]}")


def section_rows(accession, **words):
    st, body = get(f"/get/filing_sections?{urllib.parse.urlencode({'accession': accession, **words})}")
    return st, body, rows(body)


def step_sections():
    # One read per form: AAPL's hundred newest filings hold a single 10-K.
    by_form = lambda form: rows(filings(symbols="equity:AAPL", forms=form)[1])
    tenk, prior = by_form("10-K")[:2]
    tenq, eight = by_form("10-Q")[0], next(r for r in by_form("8-K") if "2.02" in r["items"])
    proxy = by_form("DEF 14A")[0]

    started = time.monotonic()
    st, _, toc = section_rows(tenk["accession"])
    ids = [r["id"] for r in toc]
    check("the latest 10-K lists its items, item1a-changes after item1a, no text",
          st == 200 and {"item1", "item1a", "item7", "item8"} <= set(ids) and ids[ids.index("item1a") + 1] == "item1a-changes"
          and all(r["text"] is None and r["knowable_utc"] == tenk["knowable_utc"] for r in toc),
          f"status {st} · {time.monotonic() - started:.1f} s · {ids}")

    st, _, risk = section_rows(tenk["accession"], section="item1a")
    chars = len(risk[0]["text"] or "") if risk else 0
    check("section=item1a answers the filing's text", st == 200 and len(risk) == 1 and chars > 10000 and risk[0]["title"].startswith("Item 1A"),
          f"status {st} · {risk[0]['title'] if risk else None!r} · {chars} chars")

    st, _, diff = section_rows(tenk["accession"], section="item1a-changes")
    d = diff[0] if diff else {}
    check("item1a-changes answers both lists against the prior 10-K",
          st == 200 and d.get("prior_accession") == prior["accession"] and str(d.get("prior_filed")) == prior["filed"].isoformat()
          and bool(d["added"] or d["removed"]),
          f"status {st} · prior {d.get('prior_accession')} · {len(d.get('added') or [])} added · {len(d.get('removed') or [])} removed",
          f"added[0]: {((d.get('added') or [''])[0])[:160]!r}")

    st, _, q = section_rows(tenq["accession"])
    qids = [r["id"] for r in q]
    check("a 10-Q lists its parts' items", st == 200 and {"parti-item1", "partii-item1a"} <= set(qids), f"status {st} · {qids}")

    st, _, k8 = section_rows(eight["accession"])
    check("an 8-K lists its items", st == 200 and {"item2.02", "item9.01"} <= {r["id"] for r in k8}, f"status {st} · {[r['id'] for r in k8]}")

    st, _, doc = section_rows(proxy["accession"])
    st_text, _, doc_text = section_rows(proxy["accession"], section="document")
    chars = len(doc_text[0]["text"] or "") if doc_text else 0
    check("a proxy statement is one document, its text on ask",
          st == 200 and [r["id"] for r in doc] == ["document"] and doc[0]["text"] is None and st_text == 200 and chars > 10000,
          f"status {st}/{st_text} · {chars} chars")

    st, body, _ = section_rows("0000320193-99-999999")
    check("an unknown accession is 404 naming it", st == 404 and "0000320193-99-999999" in str(body), f"status {st} · {str(body)[:200]}")

    st, _, early = section_rows(tenk["accession"], at=str(tenk["knowable_utc"] - 1))
    check("at before the acceptance answers no rows", st == 200 and not early, f"status {st} · {len(early)} rows")


EARNINGS = re.compile(r"^Earnings, Q[1-4] FY\d{4}$")


def step_events():
    st, eights, took = filings(symbols="equity:AAPL", forms="8-K")
    got = rows(eights)
    check("AAPL's 8-Ks answer, 100 by default", st == 200 and len(got) == 100 and all(r["form"] == "8-K" for r in got),
          f"status {st} · {len(got)} rows · {took:.2f} s")
    check("each carries items, flags and an event",
          got and all(r["items"] is not None and r["flags"] is not None and r["event_kind"] in ("earnings", "corporate") for r in got),
          f"kinds {sorted({r['event_kind'] for r in got if r['event_kind']})}")
    earnings = [r for r in got if "2.02" in r["items"]]
    check("each 2.02 8-K is earnings, titled by its fiscal quarter",
          earnings and all(r["event_kind"] == "earnings" and EARNINGS.match(r["event_title"] or "") for r in earnings),
          f"{len(earnings)} rows · newest {earnings[0]['filed'] if earnings else None} {earnings[0]['event_title'] if earnings else None}")
    flagged = [r for r in got if "5.02" in r["items"]]
    check("a 5.02 8-K is flagged and corporate", flagged and all("5.02" in r["flags"] and r["event_kind"] == "corporate" for r in flagged),
          json.dumps(flagged[0] if flagged else None, default=str)[:300])
    st, both, _ = filings(symbols="equity:AAPL", forms="10-Q,8-K")
    titles = {r["event_title"] for r in rows(both) if r["form"] == "8-K" and r["event_kind"] == "earnings"}
    tenq = next((r for r in rows(both) if r["form"] == "10-Q"), None)
    check("a 10-Q shares its earnings title with an 8-K", st == 200 and tenq is not None and tenq["event_title"] in titles,
          f"10-Q {tenq['period'] if tenq else None} · {tenq['event_title'] if tenq else None}")


def step_search():
    st, found, took = filings(text="tariff", forms="10-K")
    got, total = rows(found), summary(found).get("", {}).get("total")
    check("tariff in 10-Ks answers across companies", st == 200 and len({r["cik"] for r in got}) > 1 and all(r["form"] == "10-K" for r in got),
          f"status {st} · {len(got)} rows · {len({r['cik'] for r in got})} CIKs · {took:.2f} s · {str(found)[:200]}")
    check("summary.total is EFTS's count of every hit", isinstance(total, int) and total >= len(got), f"total {total}")
    filed = [r["filed"] for r in got]
    check("newest filed first", filed == sorted(filed, reverse=True), f"{filed[:1]} .. {filed[-1:]}")
    snipped = [r for r in got[:10] if r["snippet_hit"]]
    check("the newest hits carry the term in a snippet", snipped and all(r["snippet_hit"].lower() == "tariff" for r in snipped)
          and all(r["snippet_hit"] is None for r in got[10:]),
          f"{len(snipped)} of 10 · {json.dumps({k: snipped[0][k] for k in ('snippet_before', 'snippet_hit', 'snippet_after')}) if snipped else None}")
    check("a hit names SEC's tickers for its CIK", any(r["symbols"] for r in got), f"{[r['symbols'] for r in got[:5]]}")
    st, aapl, took = filings(text="tariff", forms="10-K", symbols="equity:AAPL")
    check("with symbols=equity:AAPL only AAPL's", st == 200 and rows(aapl) and all(r["cik"] == "320193" for r in rows(aapl)),
          f"status {st} · {len(rows(aapl))} rows · total {summary(aapl).get('equity:AAPL', {}).get('total')} · {took:.2f} s")


KINDS = {"buy", "sell", "award", "exercise", "tax", "gift", "other"}
COOK = "1214156"


def step_insiders():
    st, aapl, took = read("insider_trades", symbols="equity:AAPL")
    got = rows(aapl)
    check("AAPL's insider trades answer", st == 200 and got, f"status {st} · {len(got)} rows · "
          f"{len({r['accession'] for r in got})} filings · {took:.2f} s · {str(aapl)[:200]}")
    year_ago = datetime.date.today() - datetime.timedelta(days=366)
    check("every row is AAPL's, of the last 365 days, known at its acceptance", got and all(
        r["issuer_cik"] == "320193" and r["symbol"] == "AAPL" and r["filed"] >= year_ago and r["knowable_utc"] > 0
        and r["form"] in ("3", "4", "5", "3/A", "4/A", "5/A") for r in got),
        f"forms {sorted({r['form'] for r in got})} · filed {min((r['filed'] for r in got), default=None)}..{max((r['filed'] for r in got), default=None)}")
    priced = [r for r in got if r["shares"] is not None and r["price"] is not None]
    check("kinds are words and a value is shares × price", got and all(r["kind"] in KINDS for r in got) and priced
          and all(r["value"] == r["shares"] * r["price"] for r in priced),
          f"kinds {sorted({r['kind'] for r in got})} · {len(priced)} priced · e.g. {json.dumps(priced[0] if priced else None, default=str)[:400]}")
    since = [r for r in priced if r["return_since"] is not None]
    check("priced rows carry return_since, rows their holdings change and cluster", since and all(r["cluster"] is not None for r in got)
          and any(r["pct_holdings_change"] is not None for r in got),
          f"{len(since)} of {len(priced)} with return_since · {sum(bool(r['cluster']) for r in got)} cluster")
    summary = json.loads(aapl.meta.get("summary", "{}")).get("AAPL", {}) if isinstance(aapl, wirearrow.Arrow) else {}
    check("the summary states the nets, buyers and 8 quarters", len(summary.get("quarters", [])) == 8
          and all(k in summary for k in ("net_value_3m", "net_value_6m", "net_value_12m", "buyers_12m", "sellers_12m", "cluster_buyers")),
          json.dumps({k: v for k, v in summary.items() if k != "quarters"}), json.dumps(summary.get("quarters", [])[-2:]))

    st, again, took_again = read("insider_trades", symbols="equity:AAPL")
    check("the second ask is reused", st == 200 and len(rows(again)) == len(got) and took_again < 2, f"status {st} · {took_again:.2f} s")

    st, sells, _ = read("insider_trades", symbols="equity:AAPL", kinds="sell", min_value="100000")
    check("kinds and min_value keep only large sells", st == 200 and all(r["kind"] == "sell" and abs(r["value"]) >= 100000 for r in rows(sells)),
          f"status {st} · {len(rows(sells))} rows")

    st, cook, took = read("insider_trades", insider=COOK)
    issuers = {r["issuer_cik"] for r in rows(cook)}
    check("Tim Cook's CIK answers his forms across two issuers", st == 200 and len(issuers) >= 2 and all(r["insider_cik"] == COOK for r in rows(cook)),
          f"status {st} · {len(rows(cook))} rows · issuers {sorted(issuers)} · symbols {sorted({str(r['symbol']) for r in rows(cook)})} · {took:.2f} s")

    st, feed, took = read("insider_trades")
    today = datetime.datetime.now(ZoneInfo("America/New_York")).date()
    # EDGAR takes filings from 06:00 ET on weekdays: before then, or on a weekend, the newest are the last weekday's.
    last = today - datetime.timedelta(days=1)
    while last.weekday() >= 5: last -= datetime.timedelta(days=1)
    filed = [r["filed"] for r in rows(feed)]
    check("the feed answers the newest Form 4s, today's or the last weekday's", st == 200 and filed
          and all(r["form"] == "4" for r in rows(feed)) and max(filed) >= last,
          f"status {st} · {len(rows(feed))} rows · {len({r['accession'] for r in rows(feed)})} filings · "
          f"{filed.count(today)} rows filed {today} · {len({r['issuer_cik'] for r in rows(feed)})} issuers · {took:.2f} s")

    st, unknown, _ = read("insider_trades", symbols="equity:ZZZZQQ")
    check("an unknown symbol answers no rows", st == 200 and isinstance(unknown, wirearrow.Arrow) and not rows(unknown),
          f"status {st} · {str(unknown)[:200]}")



def step_holdings_fund():
    def holdings(query):
        started = time.monotonic()
        st, body = get(f"/get/holdings?{urllib.parse.urlencode({'class': 'equity', **query})}")
        return st, body, time.monotonic() - started

    def summary(body):
        return json.loads(body.meta.get("summary") or "{}").get("", {}) if isinstance(body, wirearrow.Arrow) else {}

    BERKSHIRE = "1067983"
    st, latest, took = holdings({"filer": BERKSHIRE})
    held, fig = rows(latest), summary(latest)
    check("Berkshire's latest 13F answers rows with the summary", st == 200 and held and fig,
          f"status {st} · {len(held)} rows · {took:.2f} s · {str(latest)[:200]}")
    live = [r for r in held if r["status"] != "sold_out"]
    statuses = {r["status"] for r in held}
    check("every line has a status, one quarter, the filer's name and CIK",
          held and statuses <= {"new", "added", "reduced", "unchanged", "sold_out"}
          and len({r["quarter"] for r in held}) == 1 and all(r["filer_cik"] == BERKSHIRE and r["filer_name"] for r in held),
          f"statuses {sorted(statuses)} · quarter {held[0]['quarter'] if held else None}")
    gone = [r for r in held if r["status"] == "sold_out"]
    check("a sold-out prior line is a row of shares 0 and value 0",
          gone and all(r["shares"] == 0 and r["value"] == 0 and r["change_shares"] < 0 and r["change_pct"] == -100 for r in gone),
          f"{len(gone)} sold out, e.g. {json.dumps({k: gone[0][k] for k in ('symbol', 'issuer', 'change_shares')} if gone else None, default=str)}")
    total = sum(r["value"] for r in live)
    check("the summary states the rows' total and count, a top-10 share, a turnover and sectors summing to 100",
          fig and abs(Decimal(fig["value"]) - total) < 1 and fig["positions"] == len(live) and 0 < Decimal(fig["top10_pct"]) <= 100
          and fig["turnover"] is not None and abs(sum(Decimal(x["pct"]) for x in fig["sectors"]) - 100) < Decimal("0.001"),
          json.dumps({k: v for k, v in fig.items() if k != "sectors"}), f"{len(fig.get('sectors', []))} sectors")
    check("pct_of_portfolio sums to 100 and AAPL carries its symbol",
          abs(sum(r["pct_of_portfolio"] for r in live) - 100) < Decimal("0.001") and any(r["symbol"] == "AAPL" for r in live),
          f"sum {sum(r['pct_of_portfolio'] for r in live)}")

    st, again, took_again = holdings({"filer": BERKSHIRE})
    check("the second ask is reused", st == 200 and len(rows(again)) == len(held) and took_again < 1, f"status {st} · {took_again:.2f} s")

    st, old, _ = holdings({"filer": BERKSHIRE, "quarter": "2022-06-30"})
    old_total = Decimal(summary(old).get("value", "0"))
    check("a 2022 report (values filed in thousands) is in dollars", st == 200 and old_total > 10 ** 11,
          f"status {st} · {len(rows(old))} rows · total {old_total}")

    st, past, _ = holdings({"filer": BERKSHIRE, "at": "2024-06-01T00:00:00Z"})
    check("a read at a past instant answers the newest report accepted by it",
          st == 200 and rows(past) and {str(r["quarter"]) for r in rows(past)} == {"2024-03-31"} and all(r["knowable_utc"] <= 1717200000 for r in rows(past)),
          f"status {st} · {len(rows(past))} rows · {sorted({str(r['quarter']) for r in rows(past)})}")

    st, big, took = holdings({"filer": "2012383"})
    held_big = [r for r in rows(big) if r["status"] != "sold_out"]
    check("BlackRock's whole report answers past 5,000 lines", st == 200 and len(held_big) > 5000 and len(held_big) == summary(big).get("positions"),
          f"status {st} · {len(rows(big))} rows · {len(held_big)} held · positions {summary(big).get('positions')} · {took:.1f} s")

    st, notice, _ = holdings({"filer": "102909"})
    check("a 13F-NT filer answers a notice and no rows",
          st == 200 and not rows(notice) and summary(notice).get("notice", {}).get("form") == "13F-NT", f"status {st} · {summary(notice)}")

    st, unknown, _ = holdings({"filer": "1"})
    check("an unknown filer answers no rows and no summary",
          st == 200 and isinstance(unknown, wirearrow.Arrow) and not rows(unknown) and not summary(unknown),
          f"status {st} · {str(unknown)[:200]}")


def step_holdings():
    def summary(body, key):
        return json.loads(body.meta.get("summary") or "{}").get(key, {}) if isinstance(body, wirearrow.Arrow) else {}

    # A page holds 5,000 rows by default, the largest first: the most a page takes holds every AAPL holder.
    st, aapl, took = read("holdings", symbols="equity:AAPL", limit="10000")
    held, fig = rows(aapl), summary(aapl, "equity:AAPL")
    quarters = fig.get("quarters", [])
    check("AAPL's holders answer off the newest two sets", st == 200 and len(held) >= 1000 and fig,
          f"status {st} · {len(held)} rows · {len({r['filer_cik'] for r in held})} filers · {took:.1f} s · {str(aapl)[:200]}")
    newest = quarters[-1]["quarter"] if quarters else None
    check("summary.cusip is 037833100 with two quarters, published and latest_filed",
          fig.get("cusip") == "037833100" and len(quarters) == 2 and fig.get("published") and fig.get("latest_filed"),
          json.dumps({k: v for k, v in fig.items() if k != "quarters"}), json.dumps(quarters))
    check("institutional_pct and the counts on the newest quarter",
          quarters and quarters[-1]["institutional_pct"] is not None and quarters[-1]["holders"] >= 1000
          and all(quarters[-1][k] is not None for k in ("new", "added", "reduced", "sold_out")), json.dumps(quarters[-1:]))
    statuses = {r["status"] for r in held}
    check("every row is AAPL's, in the newest quarter, with a status where compared",
          held and all(r["symbol"] == "AAPL" and str(r["quarter"]) == newest for r in held)
          and {"new", "added", "reduced", "sold_out"} <= statuses, f"statuses {sorted(map(str, statuses))}")
    shares = [r for r in held if not r["principal"] and r["put_call"] is None and r["shares"]]
    check("a share line carries pct_of_shares_out, an option line none",
          shares and all(r["pct_of_shares_out"] is not None for r in shares)
          and all(r["pct_of_shares_out"] is None for r in held if r["put_call"] is not None),
          f"largest {json.dumps({k: shares[0][k] for k in ('filer_name', 'shares', 'value', 'pct_of_shares_out', 'pct_of_portfolio')} if shares else None, default=str)}")

    st, spy, took = read("holdings", symbols="equity:SPY")
    check("SPY's holders answer off edgartools' CUSIP", st == 200 and rows(spy) and summary(spy, "equity:SPY").get("cusip") == "78462F103"
          and all(r["cusip"] == "78462F103" and r["symbol"] == "SPY" for r in rows(spy)),
          f"status {st} · {len(rows(spy))} rows · {took:.1f} s · cusip {summary(spy, 'equity:SPY').get('cusip')}")

    st, directory, took = read("holdings")
    d = summary(directory, "")
    funds, bought, sold = d.get("funds", []), d.get("most_bought", []), d.get("most_sold", [])
    check("the directory answers 50 funds, 20 most bought and 20 most sold",
          st == 200 and not rows(directory) and len(funds) == 50 and len(bought) == 20 and len(sold) == 20
          and all(Decimal(b["net_value"]) > 0 for b in bought) and all(Decimal(s["net_value"]) < 0 for s in sold),
          f"status {st} · {took:.1f} s · top fund {json.dumps(funds[:1])}", f"most bought {json.dumps(bought[:1])}",
          f"most sold {json.dumps(sold[:1])}")

    st, early, _ = read("holdings", symbols="equity:AAPL", at="2020-01-01T00:00:00Z")
    check("a read before every held quarter answers no rows and no quarters",
          st == 200 and not rows(early) and summary(early, "equity:AAPL").get("quarters") == [], f"status {st} · {summary(early, 'equity:AAPL')}")

    desks = json.loads(get("/read/desks")[1])
    desk = desks[0]["id"] if isinstance(desks, list) and desks else None
    st, quote = get("/fetch", {"desk_id": desk, "product": "holdings", "class": "equity", "quarters": "4", "dry_run": True})
    quote = json.loads(quote) if st == 200 else quote
    names = [s.get("name") for s in quote.get("sets", [])] if isinstance(quote, dict) else []
    check("a /fetch of four quarters quotes the two absent sets' bytes",
          st == 200 and len(names) == 2 and quote.get("bytes", 0) > 10 ** 7, f"status {st} · {json.dumps(quote)[:300]}")


def num(v):
    return None if v is None else float(v)


def step_stakes():
    st, aapl, took = read("ownership_stakes", symbols="equity:AAPL", forms="13G")
    got = rows(aapl)
    check("AAPL's 13G history answers", st == 200 and got and all(r["active"] is False and "13G" in r["form"] for r in got),
          f"status {st} · {len(got)} rows · {len({r['accession'] for r in got})} filings · {took:.1f} s · {str(aapl)[:200]}")
    check("each row names AAPL as the issuer and carries its acceptance",
          got and all(r["issuer_cik"] == "320193" and r["symbol"] == "AAPL" and r["knowable_utc"] > 0 and r["filer_name"] for r in got),
          f"{len({r['filer_name'] for r in got})} filers")
    eras = {r["form"].split()[0] for r in got}
    check("both form eras are read", {"SC", "SCHEDULE"} <= eras, f"{sorted({r['form'] for r in got})}")
    text = [r for r in got if r["shares"] is None]
    check("a row with no shares has its filer, no percent of class",
          text and all(r["filer_name"] and r["pct_of_class"] is None for r in text),
          f"{len(text)} rows · {json.dumps(text[0], default=str)[:300] if text else None}")
    figured = [r for r in got if r["shares"] is not None]
    check("a structured row has shares and a percent of class", figured and all(r["pct_of_class"] is not None for r in figured),
          f"{len(figured)} rows · {json.dumps(figured[0], default=str)[:300] if figured else None}")
    by = {r["accession"]: r for r in got}
    linked = [r for r in got if r["amends"]]
    check("amendments link to an original of the read, filed before them",
          linked and all(r["amends"] in by and "/A" not in by[r["amends"]]["form"] and by[r["amends"]]["filed"] <= r["filed"] and "/A" in r["form"]
                         for r in linked),
          f"{len(linked)} of {sum('/A' in r['form'] for r in got)} amendment rows linked")
    st, again, took_again = read("ownership_stakes", symbols="equity:AAPL", forms="13G")
    check("the second ask is reused", st == 200 and len(rows(again)) == len(got) and took_again < 2, f"status {st} · {took_again:.2f} s")

    st, cvi, took = read("ownership_stakes", symbols="equity:CVI", forms="13D")
    got = rows(cvi)
    by = {r["accession"]: r for r in got}
    linked = [r for r in got if r["amends"]]
    check("CVR Energy's Icahn 13D chain answers, active, its amendments linked",
          st == 200 and got and all(r["active"] is True and r["issuer_cik"] == "1376139" for r in got) and linked
          and all(r["amends"] in by and "/A" not in by[r["amends"]]["form"] for r in linked),
          f"status {st} · {len(got)} rows · {len(linked)} linked · {took:.1f} s · {str(cvi)[:200] if not got else ''}")
    purposes = [r for r in got if r["purpose"]]
    check("a structured 13D carries its Item 4", purposes, f"{len(purposes)} rows · {(purposes[0]['purpose'] or '')[:120] if purposes else None}")
    persons = [r for r in got if r["filer_cik"] is not None]
    check("a group's persons are rows of their own",
          persons and len({r["filer_name"] for r in got if r["accession"] == persons[0]["accession"]}) > 1, f"{persons[0]['accession'] if persons else None}")

    st, since, took = read("ownership_stakes", symbols="equity:AAPL", forms="13G", **{"from": "2025-01-01"})
    got = rows(since)
    by = {r["accession"]: r for r in got}
    check("a from leaves an amendment's original out: its amends is null unless the original is in the read",
          st == 200 and got and all(str(r["filed"]) >= "2024-12-31" for r in got) and all(r["amends"] is None or r["amends"] in by for r in got),
          f"status {st} · {len(got)} rows · {sum(r['amends'] is not None for r in got)} linked")

    st, market, took = read("ownership_stakes", forms="13D", limit="10")
    got = rows(market)
    check("the market's newest 13Ds answer without symbols",
          st == 200 and got and len({r["accession"] for r in got}) <= 10 and all(r["active"] is True and "/A" not in r["form"] for r in got),
          f"status {st} · {len(got)} rows · {len({r['accession'] for r in got})} filings · {took:.1f} s · "
          f"symbols {[r['symbol'] for r in got[:6]]} · {str(market)[:200] if not got else ''}")
    check("a market row's symbol is its CUSIP's, null where none", all(r["symbol"] is None or r["cusip"] for r in got),
          f"{sum(r['symbol'] is not None for r in got)} of {len(got)} with a symbol")


def step_comp():
    st, aapl, took = read("executive_comp", symbols="equity:AAPL")
    got = rows(aapl)
    check("AAPL's proxies answer their named executives", st == 200 and got and all(r["symbol"] == "AAPL" and r["name"] and r["year"] for r in got),
          f"status {st} · {len(got)} rows · {len({r['accession'] for r in got})} proxies · {took:.1f} s · {str(aapl)[:200]}")
    cutoff = time.time() - 5 * 366 * 86400
    check("the default span is the last five years", got and all(r["knowable_utc"] >= cutoff for r in got),
          f"oldest filed {min((r['filed'] for r in got), default=None)}")
    newest = max(got, key=lambda r: r["knowable_utc"])["accession"] if got else None
    latest = [r for r in got if r["accession"] == newest]
    cook = next((r for r in latest if r["name"].startswith("Tim Cook")), None)
    check("the newest proxy states Tim Cook's pay, blank cells null",
          cook is not None and cook["salary"] and cook["total"] and cook["bonus"] is None and cook["option_awards"] is None,
          json.dumps(cook, default=str)[:400])
    check("every figure is a dollar amount or null, never a zero for a blank",
          all(r[c] is None or num(r[c]) > 0 for r in got for c in ("salary", "bonus", "stock_awards", "option_awards", "non_equity", "other", "total")),
          f"{sum(r['total'] is None for r in got)} rows without a total")
    st, since, _ = read("executive_comp", symbols="equity:AAPL", **{"from": str(max(r["filed"] for r in got))})
    check("a from keeps the newest proxy only", st == 200 and rows(since) and {r["accession"] for r in rows(since)} == {newest},
          f"status {st} · {len(rows(since))} rows")
    st, again, took_again = read("executive_comp", symbols="equity:AAPL")
    check("the second ask is reused", st == 200 and len(rows(again)) == len(got) and took_again < 2, f"status {st} · {took_again:.2f} s")
    st, msft, _ = read("executive_comp", symbols="equity:MSFT")
    althoff = {(r["accession"], r["name"]) for r in rows(msft) if r["year"] == 2024 and "Althoff" in r["name"]}
    check("MSFT's FY2024 Althoff is one person in each proxy stating it, the title words out of the name",
          st == 200 and len(althoff) >= 2 and {n for _, n in althoff} == {"Judson B. Althoff"}
          and not any("Vice" in r["name"] for r in rows(msft)), f"status {st} · {sorted(althoff)}")
    st, unknown, _ = read("executive_comp", symbols="equity:ZZZZQQ")
    check("an unknown symbol answers no rows", st == 200 and isinstance(unknown, wirearrow.Arrow) and not rows(unknown), f"status {st} · {str(unknown)[:200]}")
    st, nothing, _ = read("executive_comp")
    check("no symbols is a 400", st == 400, f"status {st} · {str(nothing)[:200]}")


RUN = {
    "filings": step_filings,
    "filings-events": step_events,
    "filings-search": step_search,
    "sections": step_sections,
    "insiders": step_insiders,
    "holdings-fund": step_holdings_fund,
    "holdings": step_holdings,
    "stakes": step_stakes,
    "comp": step_comp,
}
for step in STEPS if sys.argv[2] == "all" else (sys.argv[2],):
    print(f"\n== {step}", flush=True)
    RUN[step]()
print(f"\nedgar {sys.argv[2]}: {'PASS' if not fails else 'FAIL'} ({len(fails)} failed)")
for f in fails: print("   ", f)
sys.exit(len(fails))
