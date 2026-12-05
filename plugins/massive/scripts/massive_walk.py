#!/usr/bin/env python3
"""The Massive keyed walk, one phase at a time.

Usage: plugins/massive/scripts/massive_walk.py <port> link|live|history|products|reference|cleanup.
Every phase prints numbered PASS/FAIL checkpoints, exits non-zero on a failed
check, and writes what the next phase needs to $TAJI_STATE_DIR/massive-walk.json.

The operator owns the kernel; this script never boots or quits one:

    TAJI_HEADLESS=1 TAJI_WIRE=<port> TAJI_STATE_DIR=<dir> TAJI_STORE_DIR=<dir> \
    target/debug/taji

Env: TAJI_STATE_DIR (required), MASSIVE_API_KEY (link, required; never printed), GATE_VAULT_PASSWORD (the
vault is minted under it), WALK_OPTION (an OCC contract, default below),
WALK_FUTURE (a dated future, default below), WALK_INDEX_ALL=1 (reference:
also ask the index `scan=all`, which pages at 250 and may pass 5 GETs; only on
a plan that serves indices without the 5-a-minute cap).

At most 5 vendor GETs in any 60 s, by construction: every read that may reach
the vendor waits 15 s and for a rolling budget of 4 a minute the walk state
carries, so a 2-GET read stays under 5. The link and an unlock (the kernel's
probe) count one GET per class and wait for an empty window. Every read is one
window and one page (one session, one expiry within 5 of the strike), and the
future search counts 2 (contracts, then products), corporate actions 4
(dividends, splits, IPOs, ticker events) and the futures snapshot one page
(50,000 rows). A repeat the cache answers
is free; one that reaches the vendor is counted after it. The vault opens only
on the walk's paced unlock, so the probe runs there alone.
`live` spends no GET: a socket auth is not one.
"""
import json, os, sys, time
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "..", "engine", "crates", "taji", "scripts"))
import walklog, wslive, wirearrow
import urllib.error, urllib.parse, urllib.request
from datetime import date, datetime, timedelta, timezone


PHASES = ("link", "live", "history", "products", "reference", "cleanup")
if len(sys.argv) != 3 or sys.argv[2] not in PHASES:
    print(f"usage: massive_walk.py <port> {'|'.join(PHASES)}"); sys.exit(2)
port, phase = int(sys.argv[1]), sys.argv[2]
base = f"http://127.0.0.1:{port}"
state_dir = walklog.state_dir()
CLASSES = ("equity", "option", "index", "future", "crypto")
SYMBOLS = {
    "equity": "AAPL",
    "option": os.environ.get("WALK_OPTION", "SPY261218C00600000"),
    "index": "$SPX.X",
    "future": os.environ.get("WALK_FUTURE", "ESZ26"),
    "crypto": "BTC/USD",
}
ITEMS = {cls: f"{cls}:{symbol}" for cls, symbol in SYMBOLS.items()}
GAP, PACE, WINDOW = 15, 4, 60


def wire_token():
    # Minted per launch, so read per request: a relaunch between phases retires the old one.
    with open(os.path.join(state_dir, "wire-token")) as f:
        return f.read().strip()


def call(method, path, body=None, timeout=120):
    data = None if body is None else json.dumps(body).encode()
    headers = {"x-taji-token": wire_token()}
    if data:
        headers["content-type"] = "application/json"
    req = urllib.request.Request(base + path, data=data, method=method, headers=headers)
    try:
        with urllib.request.urlopen(req, timeout=timeout) as r:
            return r.status, wirearrow.body(r.headers.get("content-type"), r.read())
    except urllib.error.HTTPError as e:
        return e.code, e.read().decode()


def get(p): return call("GET", p)
def post(p, b=None): return call("POST", p, b if b is not None else {})


def j(s):
    try: return json.loads(s)
    except Exception: return s


n = 0
def step(what, *lines):
    global n; n += 1
    print(f"\nSTEP {n} · {what}", flush=True)
    for line in lines: print("   ", line, flush=True)


fails = []
def check(ok, what):
    print(f"    {'PASS' if ok else 'FAIL'} · {what}", flush=True)
    if not ok: fails.append(what)


STATE = os.path.join(state_dir, "massive-walk.json")
def walk_state():
    try: return json.load(open(STATE))
    except Exception: return {}


def save(**fields):
    # 0o600: the file carries the vault password.
    prev = walk_state(); prev.update(fields)
    fd = os.open(STATE, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
    with open(fd, "w") as f: json.dump(prev, f)
    os.chmod(STATE, 0o600)


def recent():
    return [t for t in walk_state().get("sent", []) if t > time.time() - WINDOW]


def pace(gets=1):
    """Wait until `gets` more vendor GETs keep the rolling window at PACE a
    minute; a burst of PACE or more waits for an empty window."""
    sent = recent()
    wait = GAP if sent else 0
    over = len(sent) + gets - PACE
    if over > 0 and sent:
        wait = max(wait, sent[min(over, len(sent)) - 1] + WINDOW - time.time())
    if wait > 0:
        time.sleep(wait)
    save(sent=recent() + [time.time()] * gets)


def spent(gets=1):
    """GETs a read made that pace() did not reserve."""
    save(sent=recent() + [time.time()] * gets)


def unlock():
    """A phase after `link` may be the first on a fresh launch, and the key is behind the vault."""
    password = walk_state().get("password")
    if not password or j(get("/read/link/vault")[1]).get("state") != "locked":
        return
    if walk_state().get("tier"):
        pace(gets=len(CLASSES))
    st, body = post("/verb/link/vault/unlock", {"password": password})
    step("unlock the vault", f"status {st} {body[:80]}")
    check(st == 200, "the vault unlocks")


def tier():
    data = (j(get("/read/link")[1]) or {}).get("data") or {}
    return (data.get("massive") or {}).get("tier") or {}


# The wire takes UTC seconds; every datetime here is a naive UTC one.
def secs(dt): return int(dt.replace(tzinfo=timezone.utc).timestamp())


def session_day():
    """The newest weekday before today: a full session the vendor has closed."""
    d = date.today() - timedelta(days=1)
    while d.weekday() >= 5: d -= timedelta(days=1)
    return d


def read(product, cls, vendor=True, gets=1, **q):
    """GET /get/<product> with provider=massive; `vendor` reads are paced. `class` goes only on a read with no `symbols`."""
    if vendor: pace(gets)
    query = urllib.parse.urlencode({**({} if "symbols" in q else {"class": cls}), "provider": "massive", **q})
    st, body = get(f"/get/{product}?{query}")
    return st, j(body)


def source_of(body):
    """An Arrow answer's `source`, else `None`."""
    return body.source if isinstance(body, wirearrow.Arrow) else None


def rows_of(body):
    """A body's row count: an Arrow answer's, a JSON one's `rows`."""
    if isinstance(body, wirearrow.Arrow): return len(body)
    if not isinstance(body, dict): return None
    rows = body.get("rows")
    return len(rows) if isinstance(rows, list) else rows


SERVES = ("realtime", "delayed", "history")


def entitled():
    t = walk_state().get("tier") or tier()
    return [c for c in CLASSES if t.get(c) in SERVES]


def in_rth():
    """09:30-16:00 ET on a weekday, the offset taken as EDT March-October."""
    now = datetime.now(timezone.utc)
    et = now - timedelta(hours=4 if 3 <= now.month <= 10 else 5)
    return et.weekday() < 5 and (9, 30) <= (et.hour, et.minute) < (16, 0)


def bar_frames(item, seconds):
    """`item`'s (`kind:text`) 1m live `rows` frames off `/ws/market` for `seconds`, each with its second since the ask."""
    return wslive.live_bars(port, wire_token(), item, "1m", seconds, "extended")


# ---- link: the vault and the key, one probe per class
if phase == "link":
    key = os.environ.get("MASSIVE_API_KEY")
    if not key:
        print("link needs MASSIVE_API_KEY"); sys.exit(1)
    vault = j(get("/read/link/vault")[1]).get("state")
    if vault == "unsealed":
        asked = os.environ.get("GATE_VAULT_PASSWORD")
        st, body = post("/verb/link/vault/mint", {"password": asked} if asked else None)
        password = j(body).get("password") if st == 200 else None
        if password: save(password=password)
        step("mint the vault", f"status {st}", f"vault {j(get('/read/link/vault')[1])}")
    unlock()
    vault = j(get("/read/link/vault")[1]).get("state")
    if vault != "unlocked":
        print(f"\nthe vault is {vault}: unlock it in Taji's window, then rerun link"); sys.exit(1)

    pace(gets=len(CLASSES))
    st, body = post("/verb/link/data/link", {"provider": "massive", "key": key})
    got = j(body)
    step("link the Massive key", f"status {st}",
         f"tier {got.get('tier') if isinstance(got, dict) else str(got)[:160]}")
    check(st == 200, "the key seals (its stocks minute-bars GET answered 200)")
    t = tier()
    save(tier=t, linked_utc=datetime.now(timezone.utc).isoformat())
    step("read link.data.massive", f"tier {t}")
    check(any(v in SERVES for v in t.values()), "at least one class reads realtime, delayed or history")
    check(set(t) >= set(CLASSES), "every class is probed")

# ---- live: a bounded quote read per streaming class, then the bar stream on a real-time one
elif phase == "live":
    unlock()
    t = walk_state().get("tier") or tier()
    live = [c for c in CLASSES if t.get(c) in ("realtime", "delayed")]
    step("streaming classes", f"tier {t}", f"live {live}", f"rth {in_rth()}")
    measured = walk_state().get("live", {})
    for cls in live:
        st, body = read("quotes", cls, vendor=False, symbols=ITEMS[cls], hold=5000, limit=5, session="24h")
        rows = rows_of(body)
        lapsed = body.meta.get("lapsed") if isinstance(body, wirearrow.Arrow) else None
        open_now = cls == "crypto" or in_rth()
        step(f"{cls} {SYMBOLS[cls]} quotes hold=5000 ({t[cls]})",
             f"status {st} source {source_of(body)}",
             f"rows {rows} lapsed {lapsed}", *([] if st == 200 else [f"body {str(body)[:200]}"]))
        check(st == 200 and source_of(body) == "live", f"{cls} answers source live")
        if open_now:
            check(bool(rows), f"{cls} streams a row while its market is open")
        hub = j(get("/read/data/hub")[1])
        check(not (hub.get("hub") if isinstance(hub, dict) else hub), f"{cls}: data/hub is empty once the read ends")
        # A delayed verdict IS the real-time host refusing the key at auth; a
        # real-time class the vendor refuses later lapses at subscribe.
        measured[cls] = {"tier": t[cls], "status": st, "rows": rows, "lapsed": lapsed, "open": open_now,
                         "realtime_refused": "auth" if t[cls] == "delayed" else (f"subscribe: {lapsed}" if lapsed else None)}
        if t[cls] != "realtime":
            continue
        chart = f"desk/{j(get('/')[1])['desk']['desk']}/chart/1"
        post("/verb/link/prefer", {"kind": "data", "class": cls, "value": ["massive"]})
        post(f"/verb/{chart}/set_symbol", {"pane_id": 1, "symbol": ITEMS[cls]})
        post(f"/verb/{chart}/set_timeframe", {"pane_id": 1, "timeframe": "1m"})
        frames = bar_frames(ITEMS[cls], 75)
        first_s = next((at for at, _ in frames), None)
        post("/verb/link/prefer", {"kind": "data", "class": cls, "value": []})
        step(f"{cls} /ws/market {SYMBOLS[cls]}:1m", f"frames {len(frames)}", f"first live rows at {first_s} s")
        if open_now:
            check(first_s is not None and first_s <= 10, f"{cls}: a live bar within 10 s")
        measured[cls].update(live_s=first_s)
    # LULD's doc table says `t` is ms and its sample reads ns: a row stamped
    # within a day of now settles which the hub's division is right for.
    if "equity" in live:
        st, body = read("status", "equity", vendor=False, symbols=ITEMS["equity"], hold=30000, limit=1)
        row = (body.rows or [None])[0] if isinstance(body, wirearrow.Arrow) else None
        now = int(datetime.now(timezone.utc).timestamp())
        step(f"equity {SYMBOLS['equity']} status hold=30000 (LULD)", f"status {st}",
             f"row {str(row)[:200]}", f"now {now}")
        if row:
            check(abs(row["ts_event"] // 1_000_000_000 - now) <= 86_400, "LULD ts_event lands within a day of now")
        measured["luld"] = {"status": st, "ts_event": row and row["ts_event"], "ts_init": row and row["ts_init"], "now": now}
    save(live=measured, live_utc=datetime.now(timezone.utc).isoformat())

# ---- history: bars at 1m and D per entitled class, then the cache repeat
elif phase == "history":
    unlock()
    day = session_day()
    classes = entitled()
    step("entitled classes", f"{classes}", f"session {day}")
    check(bool(classes), "the key reads at least one class")
    spans = {
        "1m": (datetime.combine(day, datetime.min.time()),
               datetime.combine(day + timedelta(days=1), datetime.min.time())),
        "D": (datetime.combine(day - timedelta(days=30), datetime.min.time()),
              datetime.combine(day + timedelta(days=1), datetime.min.time())),
    }
    measured = walk_state().get("history", {})
    for cls in classes:
        for tf, (a, b) in spans.items():
            q = dict(symbols=ITEMS[cls], timeframe=tf,
                     **{"from": secs(a), "to": secs(b)})
            st, body = read("bars", cls, **q)
            src = body.source if isinstance(body, wirearrow.Arrow) else None
            st2, again = read("bars", cls, vendor=False, **q)
            src2 = again.source if isinstance(again, wirearrow.Arrow) else None
            if src2 != "store": spent()
            step(f"{cls} {SYMBOLS[cls]} bars {tf}", f"status {st} source {src} rows {rows_of(body)}",
                 f"repeat status {st2} source {src2}",
                 *([] if st == 200 else [f"body {str(body)[:200]}"]))
            check(st == 200 and src == "vendor", f"{cls} {tf} answers off the vendor")
            check(st2 == 200 and src2 == "store", f"{cls} {tf} repeats from the store")
            measured[f"{cls}/{tf}"] = {"status": st, "source": src, "rows": rows_of(body), "repeat": src2}
    if "equity" in classes:
        a = datetime.combine(day, datetime.min.time())
        q = dict(symbols=ITEMS["equity"], timeframe="1m", session="extended",
                 **{"from": secs(a), "to": secs(a + timedelta(days=1))})
        st, body = read("bars", "equity", **q)
        step("equity bars 1m session=extended", f"status {st} source {source_of(body) or body} rows {rows_of(body)}")
        check(st == 200, "extended-session bars answer")
        measured["equity/1m/extended"] = {"status": st, "rows": rows_of(body)}
    save(history=measured, history_utc=datetime.now(timezone.utc).isoformat())

# ---- products: trades, quotes, chain, search, instrument, a future's status
elif phase == "products":
    unlock()
    day = session_day()
    classes = entitled()
    minute = datetime.combine(day, datetime.min.time()) + timedelta(hours=15)
    tick = {"from": secs(minute), "to": secs(minute + timedelta(minutes=1))}
    asks = []
    for cls in classes:
        s, item = SYMBOLS[cls], ITEMS[cls]
        if cls != "index":
            asks.append(("trades", cls, dict(symbols=item, limit=100, **tick)))
        if cls in ("equity", "option", "future"):
            asks.append(("quotes", cls, dict(symbols=item, limit=100, **tick)))
        asks.append(("quotes", cls, dict(symbols=item)))
        asks.append(("instrument", cls, dict(symbols=item)))
        asks.append(("search", cls, dict(search=s.lstrip("$").split(".")[0][:3])))
    if "option" in classes:
        occ = SYMBOLS["option"]
        expiry = f"20{occ[-15:-13]}-{occ[-13:-11]}-{occ[-11:-9]}"
        asks.append(("chains", "option", dict(symbols=f"equity:{occ[:-15].strip()}", expiry=expiry, strikes=10)))
    if "future" in classes:
        asks.append(("status", "future", dict(symbols=ITEMS["future"])))
    measured = walk_state().get("products", {})
    for product, cls, q in asks:
        st, body = read(product, cls, gets=2 if (product, cls) == ("search", "future") else 1, **q)
        step(f"{cls} {product} {q}", f"status {st} source {source_of(body)} rows {rows_of(body)}",
             *([] if st == 200 else [f"body {str(body)[:200]}"]))
        check(st == 200, f"{cls} {product} answers")
        measured[f"{cls}/{product}/{'point' if set(q) <= {'symbols'} else 'range'}"] = {
            "status": st, "source": source_of(body), "rows": rows_of(body),
            "error": None if st == 200 else str(body)[:200]}
    save(products=measured, products_utc=datetime.now(timezone.utc).isoformat())

# ---- reference: statistics, corporate actions, news, fundamentals, earnings, screener
elif phase == "reference":
    unlock()
    day = session_day()
    classes = entitled()
    stamp = lambda d: secs(datetime.combine(d, datetime.min.time()))
    month = {"from": stamp(day - timedelta(days=30)), "to": stamp(day + timedelta(days=1))}
    asks = []
    if "future" in classes:
        asks.append(("statistics", "future", 1, dict(symbols=ITEMS["future"], **month)))
        asks.append(("statistics", "future", 1, dict(symbols=ITEMS["future"])))
        asks.append(("screener", "future", 1, dict(scan="all", limit=10)))
    if "option" in classes:
        asks.append(("statistics", "option", 1, dict(symbols=ITEMS["option"])))
    if "equity" in classes:
        asks.append(("corporate_actions", "equity", 4,
                     {"symbols": ITEMS["equity"], "from": stamp(day - timedelta(days=365)),
                      "to": stamp(day + timedelta(days=1))}))
        asks.append(("news", "equity", 1, {"symbols": ITEMS["equity"], "from": stamp(day),
                                           "to": stamp(day + timedelta(days=1)), "limit": 50}))
        for kind in ("ratios", "income", "balance", "cash_flow", "short_interest", "short_volume", "float"):
            asks.append(("fundamentals", "equity", 1, dict(symbols=ITEMS["equity"], kind=kind)))
        asks.append(("earnings", "equity", 1, dict(symbols=ITEMS["equity"], **month)))
    for cls in ("equity", "crypto"):
        if cls in classes:
            for scan in ("gainers", "losers", "all"):
                asks.append(("screener", cls, 1, dict(scan=scan, limit=10)))
    if "index" in classes and os.environ.get("WALK_INDEX_ALL") == "1":
        asks.append(("screener", "index", 5, dict(scan="all", limit=10)))
    measured = walk_state().get("reference", {})
    for product, cls, gets, q in asks:
        st, body = read(product, cls, gets=gets, **q)
        arrow = isinstance(body, wirearrow.Arrow)
        src = body.source if arrow else body.get("source") if isinstance(body, dict) else None
        skipped = st == 501 and "massive" in str(body)
        step(f"{cls} {product} {q}", f"status {st} source {src} rows {rows_of(body)}",
             *([] if st == 200 else [f"body {str(body)[:200]}"]))
        # Benzinga is an add-on: without it the plan's refusal skips massive.
        # An Arrow answer says `vendor` for a round trip this read made, a JSON one the provider.
        fresh = "vendor" if arrow else "massive"
        ok = st == 200 and src == fresh or product == "earnings" and skipped
        check(ok, f"{cls} {product} answers source {fresh}" + (" or skips it" if product == "earnings" else ""))
        key = "/".join([cls, product] + [q[w] for w in ("kind", "scan") if w in q]
                       + ["range" if "from" in q else "now"])
        measured[key] = {"status": st, "source": src, "rows": rows_of(body),
                         "error": None if st == 200 else str(body)[:200]}
    save(reference=measured, reference_utc=datetime.now(timezone.utc).isoformat())

# ---- cleanup: the key leaves the vault
elif phase == "cleanup":
    unlock()
    st, body = post("/verb/link/data/unlink", {"provider": "massive"})
    data = (j(get("/read/link")[1]) or {}).get("data") or {}
    step("unlink Massive", f"status {st} {body[:80]}", f"link.data.massive {data.get('massive')}")
    check(st == 200 and not data.get("massive"), "the key is gone")

print(f"\n{phase}: {'PASS' if not fails else 'FAIL'} ({len(fails)} failed)")
for f in fails: print("   ", f)
sys.exit(1 if fails else 0)
