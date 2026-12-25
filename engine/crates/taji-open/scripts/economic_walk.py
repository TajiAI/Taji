#!/usr/bin/env python3
"""The `get/economic` walk: Yahoo's calendar keyless, FRED's values linked.

Usage: engine/crates/taji-open/scripts/economic_walk.py <port> unlinked|linked|at. Prints numbered PASS/FAIL
checkpoints and exits with the FAIL count. The operator owns the kernel (a headless
boot); this script never boots one.

`unlinked`: on a kernel with no FRED or FMP key, the week of 2026-10-27 holds Yahoo's
rows of more than one country, each with an `estimate` column and `values`
`yahoo`, `meta.providers` `["yahoo"]`; `countries=US` keeps the US alone and
`releases=all` is 400. `linked` (after the FRED link): every landed headline
row of 2026-10-12 to 2026-10-19 matches FRED's own `units=<transform>` at
`realtime_start=realtime_end=<date>` for its `period` within 1e-4, payrolls
and CPI rows carry `values` `fred`, and a 2025 span answers headline rows
date-only. FRED_API_KEY is read for the cross-checks, 0.6 s between FRED
calls, and never printed. `at` (after the FRED link): the CPI and payrolls
read before and after their releases, and Yahoo's later rows read empty. Its
output is also written to <state dir>/economic-walk-<phase>-<UTC instant>.txt.
Env: TAJI_STATE_DIR, required (the kernel's).
"""
import json, os, sys, time
import urllib.error, urllib.parse, urllib.request
from datetime import date, datetime, timedelta, timezone
from decimal import Decimal

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "taji", "scripts"))
import walklog, wirearrow

PHASES = ("unlinked", "linked", "at")
if len(sys.argv) != 3 or sys.argv[2] not in PHASES:
    print(f"usage: economic_walk.py <port> {'|'.join(PHASES)}"); sys.exit(2)
port, phase = int(sys.argv[1]), sys.argv[2]
base = f"http://127.0.0.1:{port}"
state_dir = walklog.state_dir()
walklog.tee(state_dir, f"economic-walk-{phase}")
FRED = "https://api.stlouisfed.org/fred/series/observations"
TOL = Decimal("0.0001")


def token():
    with open(os.path.join(state_dir, "wire-token")) as f: return f.read().strip()


def get(path, timeout=120):
    req = urllib.request.Request(base + path, headers={"x-taji-token": token()})
    try:
        with urllib.request.urlopen(req, timeout=timeout) as r:
            return r.status, wirearrow.body(r.headers.get("content-type"), r.read())
    except urllib.error.HTTPError as e:
        raw = e.read().decode()
        try: return e.code, json.loads(raw)
        except Exception: return e.code, raw


n, fails = 0, []
def step(what, *lines):
    global n; n += 1
    print(f"\nSTEP {n} · {what}", flush=True)
    for line in lines: print("   ", line, flush=True)


def check(ok, what):
    print(f"    {'PASS' if ok else 'FAIL'} · {what}", flush=True)
    if not ok: fails.append(what)


def close(a, b):
    return a is not None and abs(a - Decimal(str(b))) <= TOL


def at(y, m, d, hh, mm):
    return int(datetime(y, m, d, hh, mm, tzinfo=timezone.utc).timestamp())


def economic(frm, to, releases=None, when=None, countries=None):
    q = (f"from={frm}&to={to}" + (f"&releases={releases}" if releases else "") + (f"&at={when}" if when else "")
         + (f"&countries={countries}" if countries else ""))
    return get(f"/get/economic?{q}")


def providers(body):
    return json.loads(body.meta.get("providers", "null")) if isinstance(body, wirearrow.Arrow) else None


def rows_of(frm, to, releases=None, when=None, countries=None):
    status, body = economic(frm, to, releases, when, countries)
    check(status == 200 and isinstance(body, wirearrow.Arrow), f"{frm}..{to} answers rows (status {status})")
    return body.rows if status == 200 and isinstance(body, wirearrow.Arrow) else []


def find(rows, event, on):
    return next((r for r in rows if r["event"] == event and r["date"] == date.fromisoformat(on)), None)


def fred(series, units, vintage, observation):
    """FRED's own value of `observation` at `vintage` under `units`, a Decimal or None."""
    key = os.environ["FRED_API_KEY"]
    query = urllib.parse.urlencode({
        "series_id": series, "units": units, "realtime_start": vintage, "realtime_end": vintage,
        "observation_start": observation, "observation_end": observation,
        "api_key": key, "file_type": "json",
    })
    time.sleep(0.6)
    try:
        with urllib.request.urlopen(f"{FRED}?{query}", timeout=30) as r:
            body = json.load(r)
    except urllib.error.HTTPError as e:
        print(f"    FRED answered {e.code} for {series}")
        return None
    cells = [o["value"] for o in body.get("observations", []) if o["value"] != "."]
    return Decimal(cells[0]) if cells else None


if phase == "unlinked":
    step("a keyless kernel answers Yahoo's rows of every country")
    status, body = economic("2026-10-27", "2026-11-03")
    rows = body.rows if status == 200 and isinstance(body, wirearrow.Arrow) else []
    check(len(rows) > 0, f"{len(rows)} rows (status {status})")
    countries = {r["country"] for r in rows}
    check(len(countries) > 1, f"{len(countries)} countries")
    check(rows and all("estimate" in r for r in rows), "every row has an estimate column")
    check(rows and all(r["values"] == "yahoo" for r in rows), "every row's values are yahoo")
    check(providers(body) == ["yahoo"], f"meta.providers yahoo ({providers(body)})")
    print("    e.g.", next((dict(r) for r in rows if r["headline"]), rows[0] if rows else None))
    step("countries=US keeps the US alone; releases=all is 400")
    us = rows_of("2026-10-27", "2026-11-03", countries="US")
    check(len(us) > 0 and all(r["country"] == "US" for r in us), f"{len(us)} rows, all US")
    status, body = economic("2026-10-12", "2026-10-19", "all")
    check(status == 400, f"releases=all: status 400 (got {status})")
    print(f"\n{len(fails)} FAIL", flush=True)
    sys.exit(len(fails))

if phase == "at":
    step("at reads what was knowable then")
    before = find(rows_of("2026-10-14", "2026-10-14", "cpi", "2026-10-14T12:00:00Z"), "cpi.mom", "2026-10-14")
    check(before is not None and before["actual"] is None and before["prior"] is not None,
          f"cpi.mom at 12:00Z: no actual, a prior ({before and (before['actual'], before['prior'])})")
    after = find(rows_of("2026-10-14", "2026-10-14", "cpi", "2026-10-15T13:00:00Z"), "cpi.mom", "2026-10-14")
    check(after is not None and after["actual"] is not None,
          f"cpi.mom at the next day: actual {after and after['actual']}")
    nfp = find(rows_of("2026-10-02", "2026-10-02", "nfp", "2026-10-02T12:00:00Z"), "nfp.payrolls", "2026-10-02")
    check(nfp is not None and nfp["actual"] is None and nfp["prior"] is not None,
          f"nfp.payrolls at 12:00Z: no actual, a prior ({nfp and (nfp['actual'], nfp['prior'])})")

    step("Yahoo's rows after at are listed with no figures")
    when = at(2026, 10, 27, 0, 0)
    week = rows_of("2026-10-20", "2026-10-27", when="2026-10-27T00:00:00Z")
    later = [r for r in week if r["values"] == "yahoo" and r["knowable_utc"] > when]
    check(all(r["actual"] is None and r["prior"] is None for r in later), f"{len(later)} later Yahoo rows hold no figures")
    print(f"\n{len(fails)} FAIL", flush=True)
    sys.exit(len(fails))

if "FRED_API_KEY" not in os.environ:
    print("linked needs FRED_API_KEY for its cross-checks."); sys.exit(2)

step("every landed headline row of 2026-10-12..2026-10-19 is FRED's own figure")
status, body = economic("2026-10-12", "2026-10-19", countries="US")
week = body.rows if status == 200 and isinstance(body, wirearrow.Arrow) else []
check(providers(body) == ["yahoo", "fred"], f"meta.providers yahoo, fred ({providers(body)})")
headline = [r for r in week if r["headline"]]
check(len(headline) > 0, f"{len(headline)} headline rows of {len(week)}")
check(all(r["values"] == "fred" for r in headline), "every headline row's values are fred")
check(all(r["values"] == "yahoo" for r in week if not r["headline"]), "every other row's values are yahoo")
checked = 0
for r in headline:
    if r["release"] == "fomc":
        if r["actual"] is None: continue
        want = fred(r["series"], "lin", r["date"] + timedelta(days=1), r["date"] + timedelta(days=1))
    elif r["period"] is None:
        check(r["actual"] is None, f"{r['event']} {r['date']} not landed: no actual")
        continue
    else:
        want = fred(r["series"], r["transform"], r["date"], r["period"])
    checked += 1
    check(close(r["actual"], want) if want is not None else False,
          f"{r['event']} {r['date']}: actual {r['actual']} vs FRED {want}")
check(checked > 0, f"{checked} rows cross-checked")

step("CPI and payrolls carry FRED's values")
cpi = rows_of("2026-10-14", "2026-10-14", "cpi")
mom = find(cpi, "cpi.mom", "2026-10-14")
check(mom is not None and mom["values"] == "fred", f"cpi.mom values fred ({mom and mom['values']})")
check(mom is not None and mom["time_utc"] in (at(2026, 10, 14, 12, 30), None), f"cpi.mom at 12:30Z or date-only ({mom and mom['time_utc']})")
check(mom is not None and mom["actual"] is not None and mom["prior"] is not None, f"cpi.mom actual and prior ({mom and (mom['actual'], mom['prior'])})")
nfp = find(rows_of("2026-10-02", "2026-10-02", "nfp"), "nfp.payrolls", "2026-10-02")
check(nfp is not None and nfp["values"] == "fred", f"nfp.payrolls values fred ({nfp and nfp['values']})")
check(nfp is not None and nfp["actual"] is not None and nfp["prior"] is not None and nfp["prior_revised_from"] is not None,
      f"nfp.payrolls actual, prior, and the figure it was revised from ({nfp and (nfp['actual'], nfp['prior'], nfp['prior_revised_from'])})")
gdp = find(rows_of("2026-09-30", "2026-09-30", "gdp"), "gdp.qoq", "2026-09-30")
check(gdp is not None and gdp["actual"] is not None and gdp["prior"] is not None,
      f"gdp.qoq 2026-09-30 actual and prior ({gdp and (gdp['actual'], gdp['prior'])})")

step("a 2025 span answers the headline releases on FRED's dates")
old = rows_of("2025-03-01", "2025-03-31", "cpi,nfp")
events = {r["event"] for r in old}
check({"cpi.mom", "nfp.payrolls"} <= events, f"cpi.mom and nfp.payrolls listed ({sorted(events)})")
check(old and all(r["time_utc"] is None and r["values"] == "fred" for r in old), "each date-only, FRED's values")
check(old and all(r["actual"] is not None for r in old if r["event"] in ("cpi.mom", "nfp.payrolls")), "each landed")

print(f"\n{len(fails)} FAIL", flush=True)
sys.exit(len(fails))
