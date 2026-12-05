#!/usr/bin/env python3
"""The contract-lookup probes: each vendor claim its docs leave unverified, read through the kernel's own seam.

Usage: engine/crates/taji-open/scripts/lookup_probe.py <port> [P1 … P5, P7, P8]. Against a headless kernel whose venues are already linked (a headless
boot); this script never boots one, links nothing and calls no verb. Every probe is a
`GET /get/<product>` with `provider=` named. One line per probe, `P<n> PASS|FAIL|SKIP <venue> <claim>:
<measured value>`; SKIP when the provider is not linked (422 `not_linked`), the read is `not_served` (501),
or IB Gateway's paper port 4002 is silent. Exit code = FAIL count.

Env: TAJI_STATE_DIR (the wire token); unset, it exits 2 (`walklog.state_dir`).
"""
import json, os, socket, sys, urllib.error, urllib.parse, urllib.request
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "taji", "scripts"))
import walklog, wirearrow
from collections import Counter
from datetime import date

if len(sys.argv) < 2:
    print("usage: lookup_probe.py <port> [P1 … P5, P7, P8]"); sys.exit(2)
port, only = int(sys.argv[1]), {p.upper() for p in sys.argv[2:]}
state_dir = walklog.state_dir()
# `dte=30` names one day; the window to it is what lists the next month's roots.
WINDOW = {"dte_from": 0, "dte_to": 30, "strikes": 2}


class Skip(Exception): pass


def read(product, **q):
    with open(os.path.join(state_dir, "wire-token")) as f: token = f.read().strip()
    url = f"http://127.0.0.1:{port}/get/{product}?" + urllib.parse.urlencode(q)
    req = urllib.request.Request(url, headers={"x-taji-token": token})
    try:
        with urllib.request.urlopen(req, timeout=300) as r:
            body = wirearrow.body(r.headers.get("content-type"), r.read())
            return r.status, body if isinstance(body, wirearrow.Arrow) else json.loads(body)
    except urllib.error.HTTPError as e:
        raw = e.read().decode(errors="replace")
        try: body = json.loads(raw)
        except ValueError: body = raw
        err = body.get("error") if isinstance(body, dict) else None
        if err in ("not_linked", "not_served"):
            raise Skip(f"{e.code} {err}" + (f" ({body.get('reason')})" if body.get("reason") else ""))
        return e.code, body


def short(body): return json.dumps(body, default=str)[:160] if not isinstance(body, str) else body[:160]


def chain(provider, **q):
    st, body = read("chains", **{"provider": provider, "symbols": "index:SPX", **WINDOW, **q})
    if st != 200: return st, body, {}
    per_root = Counter(e["root"] for e in expiries(body))
    return st, body, per_root


def expiries(body):
    """The chain's `{expiry, root, dte}` entries across its underlyings."""
    return [e for per_underlying in (body.meta.get("expiries") or {}).values() for e in per_underlying]


def roots_text(per_root): return ", ".join(f"{r} {n} expiries" for r, n in sorted(per_root.items())) or "no expiries"


def front(root):
    """The quarterly front: this quarter's month until its 10th, then the next."""
    today = date.today()
    year, month = today.year, ((today.month - 1) // 3 + 1) * 3
    if month == today.month and today.day >= 10: month += 3
    if month > 12: year, month = year + 1, month - 12
    code = "HMUZ"[month // 3 - 1]
    return f"{root}{code}{year % 100:02d}", f"{root}{code}{year % 10}"


def spellings(provider):
    """Each spelling's answer: a vendor refusal is `not_served` (its `Errors` row), a measurement, not a SKIP."""
    answered = []
    for symbol in front("ES"):
        try:
            st, body = read("instrument", **{"provider": provider, "symbols": f"future:{symbol}"})
        except Skip as why:
            if "not_linked" in str(why): raise
            answered.append((symbol, why, "")); continue
        row = body.rows[0] if st == 200 and body.rows else {}
        answered.append((symbol, st, row.get("symbol") if st == 200 else short(body)))
    ok = any(st == 200 for _, st, _ in answered)
    return ok, "; ".join(f"{s} {st}" + (f" as {sym}" if st == 200 else f" {sym}" if sym else "") for s, st, sym in answered)


def p1():
    st, body, per_root = chain("alpaca")
    return {"SPX", "SPXW"} <= set(per_root), f"{st} {roots_text(per_root) if st == 200 else short(body)}"


def p2():
    seen = {}
    for root in ("SPX", "SPXW"):
        st, body, per_root = chain("tradestation", root=root)
        if st != 200: return False, f"root={root} {st} {short(body)}"
        seen[root] = (body, per_root)
    spx, spxw = seen["SPX"][1], seen["SPXW"][1]
    monthly = {e["expiry"]: e.get("expiry_type") for e in expiries(seen["SPX"][0])}
    weekly = next((r["contract"] for r in seen["SPXW"][0].rows if r["root"] == "SPXW"), None)
    if not weekly: return False, f"root=SPX {roots_text(spx)}; root=SPXW lists no row"
    st, body = read("instrument", **{"provider": "tradestation", "symbols": f"option:{weekly}"})
    sym = ((body.rows or [{}])[0].get("symbol") if st == 200 else short(body))
    ok = set(spx) == {"SPX"} and set(spxw) == {"SPXW"} and st == 200
    return ok, (f"root=SPX {roots_text(spx)} {sorted(set(monthly.values()), key=str)}; root=SPXW {roots_text(spxw)}; "
                f"instrument {weekly} {st} {sym}")


def p3(): return spellings("tradestation")


def p4():
    try: socket.create_connection(("127.0.0.1", 4002), timeout=2).close()
    except OSError: raise Skip("127.0.0.1:4002 is silent")
    st, body, per_root = chain("ibkr")
    return {"SPX", "SPXW"} <= set(per_root), f"{st} {roots_text(per_root) if st == 200 else short(body)}"


def p5():
    st, body, per_root = chain("robinhood-agentic")
    if st != 200: return False, f"{st} {short(body)}"
    settle = {r["root"]: r["settlement"] for r in body.rows}
    return {"SPX", "SPXW"} <= set(per_root) and len(set(settle.values())) > 1, f"{roots_text(per_root)}; settlement {settle}"


def p7():
    st, body, per_root = chain("massive")
    return st == 200, f"{st} {roots_text(per_root) if st == 200 else short(body)}"


def p8(): return spellings("tradovate")


PROBES = [
    ("P1", p1, "alpaca", "SPX lists both SPX and SPXW"),
    ("P2", p2, "tradestation", "$SPX.X monthlies, $SPXW.X weeklies, a weekly's instrument answers"),
    ("P3", p3, "tradestation", "which ES spelling symbols/ takes"),
    ("P4", p4, "ibkr", "SPX lists SPX and SPXW trading classes"),
    ("P5", p5, "robinhood", "SPX lists chains of differing settlement"),
    ("P7", p7, "massive", "underlying SPX lists O:SPXW"),
    ("P8", p8, "tradovate", "which ES spelling the seam takes (taji_tradovate::symbol::outbound sends contract/find one year digit)"),
]

fails = 0
for name, probe, venue, claim in PROBES:
    if only and name not in only: continue
    try:
        ok, measured = probe()
        verdict = "PASS" if ok else "FAIL"
    except Skip as why:
        verdict, measured = "SKIP", str(why)
    except OSError as e:
        verdict, measured = "SKIP", f"the wire on {port} does not answer: {e}"
    fails += verdict == "FAIL"
    print(f"{name} {verdict} {venue} {claim}: {measured}", flush=True)
sys.exit(fails)
