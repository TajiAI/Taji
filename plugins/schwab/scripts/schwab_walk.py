#!/usr/bin/env python3
"""The Schwab walk, against the user's own linked app.

Usage: plugins/schwab/scripts/schwab_walk.py <port> link|accounts|bars|data|live|relink|order|cleanup.
Every phase but `order` reads only: no order, no link, no secret. The user runs
`taji-link schwab` in a TTY themselves; every phase refuses to run on a kernel
that holds no Schwab row. Each phase prints numbered PASS/FAIL checkpoints,
`RECORD ·` lines for what is measured rather than judged, exits non-zero on a
failed check, and writes its dated answers to <state dir>/schwab-walk.json.

The operator owns the kernel (see AGENTS.md); this script never
boots or quits one. Every account is live.

  link      link.venues.schwab (method, refresh_by_utc, relink, rotated) and the rows
  accounts  per row: money and positions (`account`), waiting up to 120 s for
            the row's first refresh, orders over a year
  bars      AAPL 1m (the last session, and 47 days back for the depth), daily
            from 1985, session=extended, each twice (the second off the
            cache); $SPX and ESZ26 recorded (out of the provider table)
  data      point quotes per class, a filtered chain, movers, search,
            details, instrument
  live      RTH (futures in Globex hours) else SKIP: level-one quotes per
            class, the equity and option books, AAPL and the future's 1m on
            the chart for 75 s
  relink    refresh_by_utc, the days left, relink a day ahead, rotated
  order     refused unless WALK_ORDER_YES=1, set only to place live orders
            (every account is live): each declared order word previewed
            (`previewOrder`, which places nothing); in RTH an AAPL limit buy
            qty 1 at 0.6x last placed, read back, repriced to 0.55x and
            cancelled, and the same for a call near the money at half its mid
  cleanup   the equity and future data preferences back to [], should
            an interrupted `live` have left them on schwab

Env: TAJI_STATE_DIR (required), WALK_OPTION (an OCC contract), WALK_FUTURE (a dated future, default the
next quarterly ES), WALK_FUTURE_OPTION (`<future> <C|P><strike>`, optional).
"""
import json, os, sys, time
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "..", "engine", "crates", "taji", "scripts"))
import walklog, wslive, wirearrow
from decimal import Decimal
import urllib.error, urllib.parse, urllib.request
from datetime import date, datetime, timedelta, timezone


def plain(x):
    """A number as the plain word the wire takes: `250.0000000000` is `250`."""
    return format(Decimal(str(x)).normalize(), "f")


PHASES = ("link", "accounts", "bars", "data", "live", "relink", "order", "cleanup")
if len(sys.argv) != 3 or sys.argv[2] not in PHASES:
    print(f"usage: schwab_walk.py <port> {'|'.join(PHASES)}"); sys.exit(2)
port, phase = int(sys.argv[1]), sys.argv[2]
if phase == "order" and os.environ.get("WALK_ORDER_YES") != "1":
    print("order: every Schwab account is live; set WALK_ORDER_YES=1 only to place live orders")
    sys.exit(2)
base = f"http://127.0.0.1:{port}"
state_dir = walklog.state_dir()
STATE = os.path.join(state_dir, "schwab-walk.json")
DAY = 86_400


def quarterly_future(today):
    """The next ES quarterly (H M U Z) at least a week out, Taji's spelling."""
    for year in (today.year, today.year + 1):
        for month, code in ((3, "H"), (6, "M"), (9, "U"), (12, "Z")):
            if date(year, month, 15) > today + timedelta(days=7):
                return f"ES{code}{year % 100:02d}"


SYMBOLS = {
    "equity": "AAPL",
    "option": os.environ.get("WALK_OPTION", "AAPL261218C00250000"),
    "future": os.environ.get("WALK_FUTURE") or quarterly_future(date.today()),
    "index": "$SPX",
}
if os.environ.get("WALK_FUTURE_OPTION"):
    SYMBOLS["future_option"] = os.environ["WALK_FUTURE_OPTION"]
ITEMS = {cls: f"{cls}:{symbol}" for cls, symbol in SYMBOLS.items()}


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


def j(s):
    try: return json.loads(s)
    except Exception: return s


def get(p, timeout=120):
    st, body = call("GET", p, timeout=timeout)
    return st, j(body)


def post(p, b=None):
    st, body = call("POST", p, b if b is not None else {})
    held = j(body).get("approval") if st == 202 and isinstance(j(body), dict) else None
    if held is None: return st, body
    # Approvals are on: the act waits for the user's Approve; its answer is the approval's `result`.
    print(f"    approve in Taji's window ({p})", flush=True)
    for _ in range(600):
        time.sleep(1)
        ast, card = get(f"/read/approvals/{held}")
        if ast != 200 or not isinstance(card, dict): return ast, json.dumps(card)
        if card.get("state") == "done":
            result = card.get("result") or {}
            answer = result.get("body")
            return result.get("status"), answer if isinstance(answer, str) else json.dumps(answer)
        if card.get("state") != "pending" and card.get("state") != "approved":
            return 409, json.dumps({"error": f"approval {card.get('state')}"})
    return 408, json.dumps({"error": "approval not answered in 10 minutes"})


n = 0
def step(what, *lines):
    global n; n += 1
    print(f"\nSTEP {n} · {what}", flush=True)
    for line in lines: print("   ", line, flush=True)


fails = []
def check(ok, what):
    print(f"    {'PASS' if ok else 'FAIL'} · {what}", flush=True)
    if not ok: fails.append(what)


def record(what):
    print(f"    RECORD · {what}", flush=True)


def save(**fields):
    try: prev = json.load(open(STATE))
    except Exception: prev = {}
    stamped = {k: {"at_utc": datetime.now(timezone.utc).isoformat(), "answer": v} for k, v in fields.items()}
    prev.update(stamped)
    with open(STATE, "w") as f: json.dump(prev, f, indent=1)


def now(): return int(datetime.now(timezone.utc).timestamp())
def iso(secs): return datetime.fromtimestamp(secs, timezone.utc).isoformat() if isinstance(secs, int) else None
def midnight(d): return int(datetime(d.year, d.month, d.day, tzinfo=timezone.utc).timestamp())


def session_day():
    """The newest weekday before today: a full session the vendor has closed."""
    d = date.today() - timedelta(days=1)
    while d.weekday() >= 5: d -= timedelta(days=1)
    return d


def rows_of(body):
    if isinstance(body, wirearrow.Arrow): return len(body)
    if not isinstance(body, dict): return None
    rows = body.get("rows")
    return len(rows) if isinstance(rows, list) else rows


def read(product, cls, **q):
    query = urllib.parse.urlencode({**({} if "symbols" in q else {"class": cls}), "provider": "schwab", **q})
    return get(f"/get/{product}?{query}")


# ---- every phase: a Schwab row on this kernel, or nothing to walk
try:
    # A link just answered names its rows `connecting` until the boot it started binds them.
    link = wslive.settled(port, wire_token())
except wslive.Unsettled as e:
    print(f"the rows never settled: {e}"); sys.exit(1)
except (OSError, urllib.error.URLError) as e:
    print(f"no Taji answers on {port} with {state_dir}'s wire token ({e}): launch it headless first"); sys.exit(1)
link = link if isinstance(link, dict) else {}
ROWS = [row for row in link.get("accounts") or [] if row.get("brokerage") == "schwab"]
VENUE = (link.get("venues") or {}).get("schwab")
if not ROWS:
    print("this kernel holds no Schwab row: run `taji-link schwab` in a terminal first"); sys.exit(1)
if (link.get("vault") or {}).get("state") != "unlocked":
    print("the vault is not open: unlock it in Taji's window or with taji-link, then rerun"); sys.exit(1)


def et_now():
    t = datetime.now(timezone.utc)
    return t - timedelta(hours=4 if 3 <= t.month <= 10 else 5)


def in_rth():
    et = et_now()
    return et.weekday() < 5 and (9, 30) <= (et.hour, et.minute) < (16, 0)


def in_globex():
    """CME Globex: ET Sunday 18:00 to Friday 17:00, less 17:00-18:00 daily."""
    et = et_now()
    if et.weekday() == 5 or (et.weekday() == 6 and et.hour < 18) or (et.weekday() == 4 and et.hour >= 17):
        return False
    return et.hour != 17


def bar_frames(item, seconds):
    """`item`'s (`kind:text`) 1m live `rows` frames off `/ws/market` for `seconds`, each with its second since the ask."""
    return wslive.live_bars(port, wire_token(), item, "1m", seconds, "extended")


# ---- link: the venue entry and the rows, read; the sign-in is the user's
if phase == "link":
    by = (VENUE or {}).get("refresh_by_utc")
    step("link.venues.schwab", f"{VENUE}", f"refresh_by {iso(by)}")
    check(VENUE is not None and VENUE.get("method") == "oauth", "schwab is linked by a sign-in")
    check(isinstance(by, int), "refresh_by_utc is stated")
    if isinstance(by, int):
        record(f"days left {round((by - now()) / DAY, 2)}")
    for row in ROWS:
        step(f"row {row['id']}", f"alias {row.get('alias')} tail {row.get('tail')} live {row.get('live')}",
             f"bound {row.get('bound')} reason {row.get('reason')}")
        check(row.get("live") is True, f"{row['id']} is live (Schwab has no paper)")
        check(row.get("bound") is True, f"{row['id']} is bound")
    save(link={"venue": VENUE, "rows": [{k: r.get(k) for k in ("id", "tail", "live", "bound", "reason")} for r in ROWS]})

# ---- accounts: money, positions and a year of orders per row
elif phase == "accounts":
    measured = {}
    for row in ROWS:
        acct = row["id"]
        # A row just linked reads `money` null until its first refresh lands.
        for _ in range(120):
            st, body = get(f"/read/trading/{acct}/account")
            money = body.get("money") if isinstance(body, dict) else None
            if st != 200 or (isinstance(money, dict) and money.get("equity") is not None): break
            time.sleep(1)
        positions = body.get("positions") if isinstance(body, dict) else None
        step(f"{acct} account", f"status {st}", f"money {money}",
             f"positions {len(positions) if isinstance(positions, list) else positions}")
        check(st == 200 and isinstance(money, dict) and money.get("equity") is not None, f"{acct}: money states equity")
        check(isinstance(positions, list), f"{acct}: positions read")
        ost, orders = get(f"/read/trading/{acct}/orders?from={now() - 365 * DAY}&limit=10000"); orders = orders.get("rows") if isinstance(orders, dict) else orders
        step(f"{acct} orders over a year", f"status {ost} rows {len(orders) if isinstance(orders, list) else str(orders)[:200]}")
        check(ost == 200, f"{acct}: orders read")
        measured[acct] = {"money": money, "positions": len(positions) if isinstance(positions, list) else None,
                          "orders": len(orders) if isinstance(orders, list) else None}
    save(accounts=measured)

# ---- bars: 1m, its depth, daily from 1985, extended; index and future recorded
elif phase == "bars":
    day = session_day()
    asks = [
        ("1m session", "equity", "AAPL", dict(timeframe="1m", **{"from": midnight(day), "to": midnight(day) + DAY})),
        ("1m depth", "equity", "AAPL", dict(timeframe="1m", **{"from": midnight(day) - 47 * DAY, "to": midnight(day) - 46 * DAY})),
        ("daily from 1985", "equity", "AAPL", dict(timeframe="D", **{"from": midnight(date(1985, 1, 2)), "to": midnight(day) + DAY})),
        ("1m extended", "equity", "AAPL", dict(timeframe="1m", session="extended", **{"from": midnight(day), "to": midnight(day) + DAY})),
    ]
    measured = {}
    for what, cls, symbol, q in asks:
        st, body = read("bars", cls, symbols=f"{cls}:{symbol}", **q)
        src = body.source if isinstance(body, wirearrow.Arrow) else None
        times = [int(t.timestamp()) for t in body.column("start_dt")] if isinstance(body, wirearrow.Arrow) else None
        first = iso(times[0]) if isinstance(times, list) and times else None
        st2, again = read("bars", cls, symbols=f"{cls}:{symbol}", **q)
        src2 = again.source if isinstance(again, wirearrow.Arrow) else None
        step(f"{symbol} {what}", f"status {st} source {src} rows {rows_of(body)} first {first}",
             f"repeat status {st2} source {src2}", *([] if st == 200 else [f"body {str(body)[:200]}"]))
        check(st == 200 and src == "vendor", f"{what} answers off the vendor")
        check(st2 == 200 and src2 == "store", f"{what} repeats from the store")
        measured[what] = {"status": st, "rows": rows_of(body), "first": first}
    for cls in ("index", "future"):
        symbol = SYMBOLS[cls]
        st, body = read("bars", cls, symbols=ITEMS[cls], timeframe="1m", **{"from": midnight(day), "to": midnight(day) + DAY})
        step(f"{symbol} 1m (out of the provider table)", f"status {st} body {str(body)[:200]}")
        record(f"{cls} {symbol} bars: {st}")
        measured[cls] = {"status": st, "body": str(body)[:200]}
    save(bars=measured)

# ---- data: every REST product once
elif phase == "data":
    today = date.today()
    asks = [("quotes", cls, dict(symbols=ITEMS[cls])) for cls in SYMBOLS]
    asks += [
        ("chains", "option", dict(symbols="equity:AAPL", expiry_from=today.isoformat(),
                                  expiry_to=(today + timedelta(days=10)).isoformat())),
        ("screener", "equity", dict(scan="$SPX", limit=10)),
        ("search", "equity", dict(search="apple")),
        ("details", "equity", dict(symbols="equity:AAPL")),
        ("instrument", "equity", dict(symbols="equity:AAPL")),
    ]
    measured = {}
    for product, cls, q in asks:
        st, body = read(product, cls, **q)
        src = body.source if isinstance(body, wirearrow.Arrow) else None
        delayed = body.get("delayed") if isinstance(body, dict) else None
        if product == "quotes" and isinstance(body, wirearrow.Arrow):
            delayed = next((r["delayed"] for r in body.rows if r["delayed"] is not None), None)
        step(f"{cls} {product} {q}", f"status {st} source {src} rows {rows_of(body)} delayed {delayed}",
             *([] if st == 200 else [f"body {str(body)[:200]}"]))
        if product == "quotes":
            record(f"{cls} quote delayed={delayed}")
        check(st == 200, f"{cls} {product} answers")
        measured[f"{cls}/{product}"] = {"status": st, "source": src, "rows": rows_of(body), "delayed": delayed,
                                        "error": None if st == 200 else str(body)[:200]}
    save(data=measured)

# ---- live: level-one quotes, books, chart bars
elif phase == "live":
    measured = {}
    open_for = {"equity": in_rth(), "option": in_rth(), "future": in_globex(), "future_option": in_globex()}
    asks = [("quotes", cls) for cls in ("equity", "option", "future", "future_option") if cls in SYMBOLS]
    asks += [("depth", "equity"), ("depth", "option")]
    for product, cls in asks:
        if not open_for[cls]:
            step(f"{cls} {product} live", "SKIP: its market is closed"); continue
        st, body = read(product, cls, symbols=ITEMS[cls], hold=5000, limit=5, session="24h")
        # Quotes answer JSON, depth Arrow with `source` and `lapsed` in its metadata.
        arrow = isinstance(body, wirearrow.Arrow)
        src = body.source if arrow else body.get("source") if isinstance(body, dict) else None
        lapsed = body.meta.get("lapsed") if arrow else body.get("lapsed") if isinstance(body, dict) else body
        step(f"{cls} {SYMBOLS[cls]} {product} hold=5000", f"status {st} source {src} rows {rows_of(body)}",
             f"lapsed {lapsed}")
        check(st == 200 and src == "live", f"{cls} {product} answers source live")
        check(bool(rows_of(body)), f"{cls} {product} streams a row")
        measured[f"{cls}/{product}"] = {"status": st, "rows": rows_of(body)}
    for cls in ("equity", "future"):
        if not open_for[cls]:
            step(f"{cls} chart bars", "SKIP: its market is closed"); continue
        root = get("/")[1]
        desk = ((root.get("desk") or {}) if isinstance(root, dict) else {}).get("desk")
        if not desk:
            record(f"{cls} chart bars skipped: no desk"); continue
        chart = f"desk/{desk}/chart/1"
        view = get(f"/read/{chart}/view")[1]
        view = view if isinstance(view, dict) else {}
        prior = ((link.get("prefer") or {}).get("data") or {}).get(cls) or []
        try:
            post("/verb/link/prefer", {"kind": "data", "class": cls, "value": ["schwab"]})
            post(f"/verb/{chart}/set_symbol", {"pane_id": 1, "symbol": ITEMS[cls]})
            post(f"/verb/{chart}/set_timeframe", {"pane_id": 1, "timeframe": "1m"})
            frames = bar_frames(ITEMS[cls], 75)
        finally:
            post("/verb/link/prefer", {"kind": "data", "class": cls, "value": prior})
            for verb, word in (("set_symbol", "symbol"), ("set_timeframe", "timeframe")):
                if view.get(word):
                    post(f"/verb/{chart}/{verb}", {"pane_id": 1, word: view[word]})
        first_s = next((at for at, _ in frames), None)
        step(f"{cls} /ws/market {SYMBOLS[cls]}:1m", f"frames {len(frames)}", f"first live rows at {first_s} s")
        check(first_s is not None and first_s <= 75, f"{cls}: a live bar within 75 s")
        measured[f"{cls}/bars"] = {"frames": len(frames), "live_s": first_s}
    record("ACCT_ACTIVITY wakes reconcile alone: no wire read shows a frame")
    save(live=measured)

# ---- relink: when the sign-in dies, the warning a day ahead, whether a refresh rotated
elif phase == "relink":
    by = (VENUE or {}).get("refresh_by_utc")
    left = (by - now()) / DAY if isinstance(by, int) else None
    step("link.venues.schwab", f"refresh_by {iso(by)} days left {None if left is None else round(left, 2)}",
         f"relink {VENUE.get('relink')} rotated {VENUE.get('rotated')}")
    check(isinstance(by, int), "refresh_by_utc is stated")
    if left is not None:
        check(VENUE.get("relink") is (left <= 1) or VENUE.get("relink") is True,
              "relink turns true a day ahead")
    record(f"rotated={VENUE.get('rotated')} (a refresh this run answered a new refresh token)")
    for row in ROWS:
        record(f"{row['id']} bound {row.get('bound')} reason {row.get('reason')}")
    if VENUE.get("relink"):
        print("\nthe sign-in is due: run `taji-link schwab`, then this phase again")
    save(relink={"refresh_by_utc": by, "days_left": left, "relink": VENUE.get("relink"),
                 "rotated": VENUE.get("rotated"),
                 "rows": [{k: r.get(k) for k in ("id", "bound", "reason")} for r in ROWS]})

# ---- order: every word previewed; an equity and an option limit placed, repriced, cancelled
elif phase == "order":
    acct = ROWS[0]["id"]
    st, q = read("quotes", "equity", symbols="equity:AAPL", refresh=1)
    last = q.rows[0]["last"] if isinstance(q, wirearrow.Arrow) and q.rows else None
    last = float(last) if last is not None else None
    step("AAPL last", f"status {st} last {last}")
    check(isinstance(last, (int, float)) and last > 0, "AAPL has a last")
    if not fails:
        today = date.today()
        cst, chain = read("chains", "option", symbols="equity:AAPL",
                          expiry_from=(today + timedelta(days=21)).isoformat(),
                          expiry_to=(today + timedelta(days=45)).isoformat(), right="call")
        calls = [c for c in chain.rows if (c["mid"] or 0) > 0] if isinstance(chain, wirearrow.Arrow) else []
        call_row = min(calls, key=lambda c: abs(float(c["strike"]) - last)) if calls else None
        step("AAPL call near the money, 3-6 weeks out", f"status {cst} {json.dumps(call_row, default=str)[:300]}")
        check(call_row is not None, "a call with a mid")
    if not fails:
        px = lambda k: f"{last * k:.2f}"
        mid = float(call_row["mid"])
        nickel = lambda k: f"{max(0.05, round(mid * k * 20) / 20):.2f}"
        call = lambda strike: {"Option": {"root": "AAPL", "expiry": call_row["expiry"].isoformat(), "strike": plain(strike),
                                          "right": "Call"}}
        # A spread leg names its contract's item.
        leg_item = lambda strike: f"option:AAPL{call_row['expiry']:%y%m%d}C{round(float(strike) * 1000):08d}"
        good_till = (datetime.now(timezone.utc) + timedelta(days=1)).replace(hour=20, minute=0, second=0, microsecond=0).isoformat()
        tomorrow = (datetime.now(timezone.utc) + timedelta(days=1)).isoformat()

        def E(exec_, tif="Day", side="Buy", **more):
            if exec_ is not None: more["entry"] = exec_
            return {"Order": {"instrument": {"Equity": {"symbol": "AAPL"}}, "side": side, "qty": "1", "tif": tif, **more}}

        def C(exec_, tif="Day", side="Buy", effect="Open", **more):
            if exec_ is not None: more["entry"] = exec_
            return {"Order": {"instrument": call(call_row["strike"]), "side": side, "effect": effect, "qty": "1",
                              "tif": tif, **more}}

        lim, opt = {"Limit": px(0.6)}, {"Limit": nickel(0.5)}
        exit_ = lambda take, stop: [{"qty": "1", **({"take": take} if take else {}), "stop": {"price": stop}}]
        equity = {
            "market": E("Market"), "limit": E(lim), "stop": E({"Stop": px(1.4)}),
            "stop_limit": E({"StopLimit": {"stop": px(1.4), "limit": px(1.45)}}),
            "trailing_stop": E({"TrailingStop": {"Amount": px(0.4)}}),
            "trailing_stop_limit": E({"TrailingStopLimit": {"trail": {"Amount": px(0.4)}, "limit_offset": px(0.4)}}),
            "moc": E("Moc"), "loc": E({"Loc": px(0.6)}),
            "bracket": E(lim, exits=exit_(px(1.4), px(0.5))),
            "oto": E(lim, exits=exit_(None, px(0.5))),
            "oco": E(None, exits=exit_(px(0.6), px(1.4))),
            "day": E(lim), "gtc": E(lim, "Gtc"), "gtd": E(lim, {"Gtd": good_till}), "fok": E(lim, "Fok"),
            "all_or_none": E(lim, constraints={"all_or_none": True}),
            "do_not_reduce": E(lim, constraints={"do_not_reduce": True}),
            "trigger": E({"Stop": px(1.4)}, constraints={"trigger": "last"}),
            "route": E(lim, constraints={"route": "NASDAQ"}),
            "activate_at": E(lim, constraints={"activate_at": tomorrow}),
            "tax_lot": E(lim, constraints={"tax_lot": "fifo"}),
            "activation_price": E({"TrailingStop": {"Amount": px(0.4)}}, constraints={"activation_price": px(1.4)}),
            "stop_link": E({"TrailingStop": {"Amount": px(0.4)}}, constraints={"stop_link": "mark"}),
            "limit_link": E({"TrailingStopLimit": {"trail": {"Amount": px(0.4)}, "limit_offset": px(0.4)}},
                            constraints={"limit_link": {"basis": "last", "unit": "value"}}),
            "all_shares": E("Market", side="Sell", constraints={"all_shares": True}),
            "notional": {"Order": {"instrument": {"Equity": {"symbol": "AAPL"}}, "side": "Buy", "qty": "0",
                                   "entry": "Market", "tif": "Day", "notional": px(0.9)}},
            "short": E({"Limit": px(1.4)}, side="Sell", effect="Open"),
        }
        option = {
            "market": C("Market"), "limit": C(opt), "stop": C({"Stop": nickel(1.5)}),
            "stop_limit": C({"StopLimit": {"stop": nickel(1.5), "limit": nickel(1.6)}}),
            "trailing_stop": C({"TrailingStop": {"Amount": nickel(0.5)}}),
            "bracket": C(opt, exits=exit_(nickel(1.5), nickel(0.25))),
            "oto": C(opt, exits=exit_(None, nickel(0.25))),
            "oco": C(None, effect="Close", exits=exit_(nickel(0.5), nickel(1.5))),
            "multi_leg": {"Spread": {"qty": "1", "tif": "Day", "net": {"Debit": nickel(0.2)}, "legs": [
                {"instrument": leg_item(call_row["strike"]), "side": "Buy", "effect": "Open", "ratio": 1},
                {"instrument": leg_item(call_row["strike"] + 10), "side": "Sell", "effect": "Open", "ratio": 1}]}},
            "day": C(opt), "gtc": C(opt, "Gtc"), "gtd": C(opt, {"Gtd": good_till}), "fok": C(opt, "Fok"),
            "ioc": C(opt, "Ioc"), "end_of_week": C(opt, "EndOfWeek"), "end_of_month": C(opt, "EndOfMonth"),
            "next_end_of_month": C(opt, "NextEndOfMonth"),
            "all_or_none": C(opt, constraints={"all_or_none": True}),
            "do_not_reduce": C(opt, constraints={"do_not_reduce": True}),
            "trigger": C({"Stop": nickel(1.5)}, constraints={"trigger": "last"}),
            "route": C(opt, constraints={"route": "CBOE"}),
            "activate_at": C(opt, constraints={"activate_at": tomorrow}),
            "tax_lot": C(opt, constraints={"tax_lot": "fifo"}),
            "activation_price": C({"TrailingStop": {"Amount": nickel(0.5)}}, constraints={"activation_price": nickel(1.5)}),
            "stop_link": C({"TrailingStop": {"Amount": nickel(0.5)}}, constraints={"stop_link": "mark"}),
            "all_shares": C("Market", constraints={"all_shares": True}),
            "short": C({"Limit": nickel(1.5)}, side="Sell"),
        }
        measured = {}
        for cls, words in (("equity", equity), ("option", option)):
            for word, kind in words.items():
                pst, body = post(f"/verb/trading/orders/{cls}/preview",
                                 {"kind": kind, "account": acct, "live": True,
                                  "ref_price": px(1.0) if cls == "equity" else f"{mid:.2f}"})
                body = j(body)
                venue = body.get("venue") if isinstance(body, dict) else None
                said = (venue or {}).get("error") if isinstance(venue, dict) else None
                step(f"{cls} {word}: preview", f"status {pst} venue {json.dumps(venue)[:300]}",
                     *([] if pst == 200 else [f"body {str(body)[:300]}"]))
                check(pst == 200, f"{cls} {word} previews")
                if said:
                    record(f"{cls} {word}: Schwab's previewOrder refused: {said}")
                measured[f"{cls}/{word}"] = {"status": pst, "venue": venue}

        def placed_row(cls, kind, price):
            before = {o.get("intent_id") for o in ((get(f"/read/trading/{acct}/orders?working=1")[1] or {}).get("rows") or [])}
            pst, body = post(f"/verb/trading/orders/{cls}/place",
                             {"kind": kind, "account": acct, "live": True, "ref_price": price})
            row = None
            for _ in range(30):
                rows = (get(f"/read/trading/{acct}/orders?working=1")[1] or {}).get("rows") or []
                row = next((o for o in rows if o.get("intent_id") not in before), None)
                if row and row.get("state") != "PendingIntent": break
                time.sleep(1)
            return pst, body, row

        def ended(intent_id):
            last_row = None
            for _ in range(30):
                st, last_row = get(f"/read/trading/{acct}/orders/{intent_id}")
                if isinstance(last_row, dict) and last_row.get("state") in ("Canceled", "Rejected", "Filled"): break
                time.sleep(1)
            return last_row if isinstance(last_row, dict) else {}

        if not in_rth():
            step("place, reprice, cancel", "SKIP: outside RTH")
        else:
            for cls, kind, price, moved in (
                    ("equity", E(lim), px(0.6), px(0.55)),
                    ("option", C(opt), nickel(0.5), nickel(0.45))):
                pst, body, row = placed_row(cls, kind, price)
                intent_id = (row or {}).get("intent_id")
                step(f"{cls} limit at {price}: place", f"status {pst} {body[:200]}", f"row {json.dumps(row)[:400]}")
                check(pst == 202 and intent_id is not None, f"{cls} limit is placed")
                if not intent_id: continue
                check(row.get("state") in ("Acked", "Working", "Accepted"), f"{cls} limit rests (read {row.get('state')})")
                rst, rbody = post(f"/verb/trading/{acct}/orders/{intent_id}/reprice", {"price": moved, "live": True})
                time.sleep(3)
                again = get(f"/read/trading/{acct}/orders/{intent_id}")[1]
                step(f"{cls} limit reprice to {moved}", f"status {rst} {rbody[:200]}", f"row {json.dumps(again)[:400]}")
                check(rst in (200, 202), f"{cls} limit reprices (Schwab's replace mints a new id)")
                cst, cbody = post(f"/verb/trading/{acct}/orders/{intent_id}/cancel")
                final = ended(intent_id)
                step(f"{cls} limit cancel", f"status {cst} {cbody[:200]}", f"final {final.get('state')}: {final.get('why')}")
                check(final.get("state") == "Canceled", f"{cls} limit ends Canceled")
                measured[f"{cls}/place"] = {"placed": pst, "reprice": rst, "final": final.get("state")}
        save(order=measured)

# ---- cleanup: the preferences an interrupted `live` may have left
elif phase == "cleanup":
    for cls in ("equity", "future"):
        st, body = post("/verb/link/prefer", {"kind": "data", "class": cls, "value": []})
        step(f"prefer data {cls} []", f"status {st} {body[:80]}")
        check(st == 200, f"{cls} data preference reset")

print(f"\n{phase}: {'PASS' if not fails else 'FAIL'} ({len(fails)} failed)")
for f in fails: print("   ", f)
sys.exit(1 if fails else 0)
