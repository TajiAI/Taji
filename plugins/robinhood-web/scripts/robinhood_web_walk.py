#!/usr/bin/env python3
"""The Robinhood web walk, one phase at a time (plugins/robinhood-web/README.md).

Usage: plugins/robinhood-web/scripts/robinhood_web_walk.py <port> link|live|depth|history|reference.
Every phase reads only: no order, no link, no account read. The user runs
`taji-link robinhood-web` in a TTY (their own Chrome sign-in); every phase
refuses to run on a kernel that holds no robinhood-web record. Each phase
prints numbered PASS/FAIL checkpoints and `RECORD ·` lines for what is measured
rather than judged, exits with the FAIL count, and writes its output to
<state dir>/robinhood-web-walk-<phase>-<UTC instant>.txt (walklog.py).

The operator owns the kernel (see AGENTS.md); this script never
boots or quits one. Run it with only robinhood-web linked, then again with
robinhood-agentic beside it: the live reads name robinhood-web both times.

  link    link.data["robinhood-web"] enabled and not expired, and what else is
          linked. Run after each of two relaunches on the same state dir: the
          rotated token persisted, so neither needs the browser
  live    AAPL at any hour Robinhood serves (Sunday 20:00 to Friday 20:00 ET;
          session regular in regular hours, else 24h): quotes and trades
          hold=5000, then its 1m on /ws/market, a forming bar and a closed one,
          the status frame's provider and liveness. Regular hours: 75 s, forming
          within 2 s, closed within 65 s. Otherwise 135 s, a candle moving only
          on a print: both just arrive, their timings recorded. In regular hours only, else SKIP: quotes hold=5000 for
          $SPX and one SPXW call, then $SPX's 1m the same way. An index that
          answers nothing FAILs loudly: its candles' instrumentType "index" is
          unconfirmed until it answers. Then $SPX's live chain hold=5000 on its
          nearest SPXW expiry's call nearest the spot (off a chain read pinned
          to robinhood-web): a frame naming robinhood-web whose row holds IV,
          delta and open interest. Then the Options panel's load on one
          socket: the 20 strikes nearest the spot on each of $SPX's 8 nearest
          SPXW expiries streamed at once for 45 s, each expiry streaming 90%
          or more of its contracts; per expiry what streamed is recorded. At
          any hour Robinhood serves: get/statistics of equity:SPY and $SPX pinned to robinhood-web: each
          names robinhood-web, its rows stating iv and iv_percentile
          (`optstat`). Then the live `statistics` stream of equity:SPY and
          $SPX on /ws/market pinned to robinhood-web for 15 s: SPY's open,
          high and low rows each carry ts_ref, and $SPX states iv and
          expiry_iv rows, the expiry_iv rows with ts_ref. Recorded, never
          judged: whether SPY sends a close row (a FINAL close) and when in
          ET, whether SPY's live iv equals the newest daily candle's iv
          get/statistics answers. Run it in RTH, and
          again after 16:00 ET for the FINAL close. In Globex hours,
          else SKIP:
          continuous:@MNQ's instrument pinned to robinhood-web names its front
          contract, whose quotes hold=5000 and 1m chart (every future leg on
          session regular 09:30-16:15 ET, else extended) answer as AAPL's (a
          candle silent on instrumentType "future" FAILs loudly). Then the
          root series as the web app reads it: continuous:@MNQ's trades hold=5000
          and its 1m on /ws/market (root-series candles), each naming
          robinhood-web, a forming bar and a closed within 65 s. At any
          hour: crypto:BTC/USD's quotes and trades hold=5000 on session 24h
          and 1m chart on regular, as the window asks, each naming
          robinhood-web, a forming bar and a closed within 65 s
  history  $SPX 1m (the last session) and daily (a year), each twice: the
          first off the vendor naming robinhood-web (robinhood-agentic when it
          is linked beside it), the repeat from the store (asked each second up to
          10 s until it says store, the wait recorded). AAPL's 1m and daily
          and WALK_OPTION's 1m the same; AAPL's 1m again with session=24h,
          which must hold overnight rows (20:00 to 04:00 ET). With agentic
          linked, a read passes on the hub's ranking: rows from agentic and
          web only, the first by time agentic's (web fills what agentic has
          not served); the option's 1m web alone (agentic ranks volumeless
          bars last). `--self-test` replays that rule on measured answers
          /MNQ's front, as live names it: 1m over that session and 5m over 5
          days on session regular, 1h over 5 days on extended (regular's
          09:30 hours are off the vendor's hour grid, so the kernel folds them
          from the stored 5m), each twice the same way, off robinhood-web
          (agentic serves no future). crypto:BTC/USD's 1m and daily the same, off
          robinhood-web
  depth   crypto:BTC/USD's book at any hour for 30 s: the status frame names
          robinhood-web, each frame a book; the order count recorded. Then,
          weekdays 04:00-20:00 ET, else SKIP (Nasdaq's overnight book is
          unsized, NaN, measured 2026-11-06): AAPL's book on /ws/market for
          30 s, as the window's ladder asks it: the status frame names
          robinhood-web, 2 or more frames a second, each with bids best first
          (descending), asks best first (ascending), each side's levels from
          0, and best bid < best ask. The order count per frame recorded. Then the
          stream closed and reopened within 2 s: the first frame after holds
          90% or more of the orders the last frame before the close did. Then,
          in Globex hours, else SKIP: the front contract's book (as live names
          it) on session regular (09:30-16:15 ET), else extended, the same
          checks; GLBX has never been sent by Taji
  reference  every reference read twice, bare then pinned provider=robinhood-web:
          the bare naming robinhood-web (robinhood-agentic when it is linked
          beside it), the pinned robinhood-web, each read sending only the words
          its `get/<product>` takes. AAPL's float fundamentals and earnings
          from a year back; AAPL's news from 30 days back (pinned only: web
          ranks last); a search of each of equity, index and crypto; AAPL's and
          BTC/USD's instrument; AAPL's details (who gave each column); AAPL's
          and $SPX's chains (whether a row is quoted recorded, not judged:
          outside regular hours the quotes may be stale); a point quote of
          AAPL, $SPX, WALK_OPTION and BTC/USD off the vendor. A bare read that
          names robinhood-web beside agentic passes only if agentic pinned says
          not served (501, 404); a rate refusal (429) is waited out as it
          states, 1 s if none, up to 3 more asks, then FAILs ("agentic's budget
          never freed"); if agentic answers, the bare read asked again must
          name it. `--self-test` replays both rules. A
          row names its provider in `provider` or `served_by`; an answer that names none is
          recorded, as instrument's always is (its schema has no provider column)

Env: TAJI_STATE_DIR (required), WALK_OPTION (an OCC SPXW contract, default below; past its expiry, name
another).
"""
import json, os, sys, time
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "..", "engine", "crates", "taji", "scripts"))
import walklog, wslive
import urllib.error, urllib.parse, urllib.request
from datetime import datetime, timedelta, timezone
from zoneinfo import ZoneInfo


WEB_NAME, AGENTIC_NAME = "robinhood-web", "robinhood-agentic"


def ranked(cls, providers):
    """Whether bars whose rows name `providers` (by time) follow the hub's ranking with agentic linked: an
    option's 1m is web alone (agentic ranks volumeless bars last, `data_request.rs` `rank_key`); the rest
    are agentic and web only, the first row agentic's (web fills what agentic has not served)."""
    if cls == "option":
        return bool(providers) and set(providers) == {WEB_NAME}
    return bool(providers) and set(providers) <= {AGENTIC_NAME, WEB_NAME} and providers[0] == AGENTIC_NAME


def rest_of(body, now):
    """Seconds a 429 `rate_limited` body (the parsed dict, or None; `rest_after` the not-before epoch second) asks
    us to wait, 1 when it states none, at most 30."""
    rest = body.get("rest_after") if isinstance(body, dict) else None
    return min(max(rest - now, 0), 30) if isinstance(rest, (int, float)) else 1


def refusal_verdict(ask, sleep=time.sleep, clock=time.time):
    """`ask()` -> (status, body) of agentic pinned, retried on a rate refusal (429) up to 3 times after waiting what it
    states: "answered" (200), "not_served" (501, 404), "never_freed" (429 every time), else "refused"."""
    for attempt in range(4):
        st, body = ask()
        if st == 200: return "answered", st, body
        if st in (501, 404): return "not_served", st, body
        if st != 429: return "refused", st, body
        if attempt < 3: sleep(rest_of(body, clock()))
    return "never_freed", st, body


def greeked(rows):
    """Whether a live chain's rows hold a contract with its IV, delta and open interest."""
    return any(all(row.get(k) is not None for k in ("iv", "delta", "open_interest")) for row in rows)


def stated(rows):
    """The `stat` words a statistics answer's rows state a figure for."""
    return {row.get("stat") for row in rows if row.get("price") is not None} - {None}


def newest_daily_iv(rows):
    """The `iv` of the newest daily candle among a statistics answer's rows: a daily row is stamped at a UTC
    midnight, an `optstat` row when first seen."""
    daily = [r for r in rows if r.get("stat") == "iv" and r.get("price") is not None and r["ts_event"] % 86_400_000_000_000 == 0]
    return max(daily, key=lambda r: r["ts_event"])["price"] if daily else None


def self_test():
    a, w = AGENTIC_NAME, WEB_NAME
    cases = [
        ("equity D, 249 agentic then 1 web passes", "equity", [a] * 249 + [w], True),
        ("index D, 249 agentic then 1 web passes", "index", [a] * 249 + [w], True),
        ("equity 1m 24h, agentic then web passes", "equity", [a] * 390 + [w] * 120, True),
        ("equity D, web first fails", "equity", [w] + [a] * 249, False),
        ("index D, a third provider fails", "index", [a] * 249 + ["yahoo"], False),
        ("option 1m, 134 web alone passes", "option", [w] * 134, True),
        ("option 1m, agentic's rows first fails", "option", [a] * 5 + [w] * 134, False),
        ("equity D, no rows fails", "equity", [], False),
    ]
    bad = 0
    for name, cls, providers, want in cases:
        ok = ranked(cls, providers) == want
        bad += not ok
        print(f"{'ok  ' if ok else 'FAIL'} {name}")
    limited = {"error": "rate_limited", "provider": AGENTIC_NAME, "rest_after": 1002}
    refusals = [
        ("a rate refusal then an answer waits its 2 s and answers", [(429, limited), (200, [])], "answered", [2]),
        ("a not-served refusal passes unwaited", [(501, {"error": "not_served"})], "not_served", []),
        ("a 404 passes as not served", [(404, "")], "not_served", []),
        ("a refusal that never frees waits 1 s three times and fails", [(429, {})] * 4, "never_freed", [1, 1, 1]),
        ("any other refusal is neither", [(502, {"error": "vendor"})], "refused", []),
    ]
    chains = [
        ("a chain row with IV, delta and OI passes", [{"iv": 0.25, "delta": 0.5, "open_interest": 100}], True),
        ("a quoted row with no greeks fails", [{"bid": 40.0, "iv": None, "delta": None, "open_interest": None}], False),
        ("no row fails", [], False),
    ]
    for name, rows, want in chains:
        ok = greeked(rows) == want
        bad += not ok
        print(f"{'ok  ' if ok else 'FAIL'} {name}")
    statistics = [
        ("optstat's iv and percentile beside a daily iv are stated",
         [{"stat": "iv", "price": 0.25}, {"stat": "iv_percentile", "price": 50.0}, {"stat": "iv", "price": 0.3}],
         {"iv", "iv_percentile"}),
        ("a null figure states nothing", [{"stat": "iv_percentile", "price": None}], set()),
    ]
    for name, rows, want in statistics:
        ok = stated(rows) == want
        bad += not ok
        print(f"{'ok  ' if ok else 'FAIL'} {name}")
    midnight_ns = 1_796_000_000 // 86_400 * 86_400 * 1_000_000_000
    dailies = [
        ("the newest midnight-stamped iv is the daily one",
         [{"stat": "iv", "price": 0.2, "ts_event": midnight_ns}, {"stat": "iv", "price": 0.3, "ts_event": midnight_ns + 86_400_000_000_000},
          {"stat": "iv", "price": 0.4, "ts_event": midnight_ns + 86_400_000_000_000 + 5}], 0.3),
        ("no midnight-stamped iv is none", [{"stat": "iv", "price": 0.4, "ts_event": midnight_ns + 5}], None),
    ]
    for name, rows, want in dailies:
        ok = newest_daily_iv(rows) == want
        bad += not ok
        print(f"{'ok  ' if ok else 'FAIL'} {name}")
    for name, answers, want, waits in refusals:
        asked, slept, queue = [], [], list(answers)
        verdict = refusal_verdict(lambda: asked.append(1) or queue.pop(0), slept.append, lambda: 1000)[0]
        ok = verdict == want and slept == waits and len(asked) == len(answers)
        bad += not ok
        print(f"{'ok  ' if ok else 'FAIL'} {name}")
    return bad


PHASES = ("link", "live", "depth", "history", "reference")
if sys.argv[1:] in (["-h"], ["--help"]):
    print(__doc__); sys.exit(0)
if sys.argv[1:] == ["--self-test"]:
    sys.exit(self_test())
if len(sys.argv) != 3 or sys.argv[2] not in PHASES:
    print(f"usage: robinhood_web_walk.py <port> {'|'.join(PHASES)}"); sys.exit(2)
import wirearrow  # pyarrow, which only a walk needs
port, phase = int(sys.argv[1]), sys.argv[2]
base = f"http://127.0.0.1:{port}"
state_dir = walklog.state_dir()
PROVIDER = WEB_NAME
ITEMS = {
    "equity": "equity:AAPL",
    "index": "index:$SPX",
    "option": "option:" + os.environ.get("WALK_OPTION", "SPXW261218C07700000"),
    "crypto": "crypto:BTC/USD",
}


def wire_token():
    # Minted per launch, so read per request: a relaunch between phases retires the old one.
    with open(os.path.join(state_dir, "wire-token")) as f:
        return f.read().strip()


def get(path, timeout=60):
    req = urllib.request.Request(base + path, headers={"x-taji-token": wire_token()})
    try:
        with urllib.request.urlopen(req, timeout=timeout) as r:
            return r.status, wirearrow.body(r.headers.get("content-type"), r.read())
    except urllib.error.HTTPError as e:
        return e.code, e.read().decode()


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


def et_now():
    return datetime.now(ZoneInfo("America/New_York"))


def in_rth():
    et = et_now()
    return et.weekday() < 5 and (9, 30) <= (et.hour, et.minute) < (16, 0)


def future_session():
    # A future's `regular` is 09:30-16:15 ET; outside it only `extended` (Globex) streams.
    et = et_now()
    return "regular" if et.weekday() < 5 and (9, 30) <= (et.hour, et.minute) < (16, 15) else "extended"


def in_web_24h():
    # Robinhood's 24 Hour Market: Sunday 20:00 to Friday 20:00 New York.
    et = et_now()
    day, hm = et.weekday(), (et.hour, et.minute)
    if day == 5: return False
    if day == 6: return hm >= (20, 0)
    return not (day == 4 and hm >= (20, 0))


def in_depth_hours():
    et = et_now()
    return et.weekday() < 5 and (4, 0) <= (et.hour, et.minute) < (20, 0)


def in_globex():
    # CME Globex: Sunday 18:00 to Friday 17:00 New York, dark 17:00-18:00 each day.
    et = et_now()
    day, hm = et.weekday(), (et.hour, et.minute)
    if day == 5: return False
    if day == 6: return hm >= (18, 0)
    return not ((17, 0) <= hm < (18, 0)) and not (day == 4 and hm >= (17, 0))


def rows_of(body):
    if isinstance(body, wirearrow.Arrow): return body.rows
    try: rows = json.loads(body).get("rows")
    except (AttributeError, TypeError, ValueError): return None
    return rows if isinstance(rows, list) else None


def mnq_front():
    """/MNQ's front off web's own instrument read, checked; None when it names no dated contract."""
    q = urllib.parse.urlencode({"symbols": "continuous:@MNQ", "provider": PROVIDER})
    st, body = get(f"/get/instrument?{q}", 30)
    rows = rows_of(body) or [{}]
    contract, until = rows[0].get("trades_as"), rows[0].get("until")
    step("continuous:@MNQ instrument, robinhood-web", f"status {st} trades_as {contract} until {until}")
    check(st == 200 and str(contract).startswith("future:MNQ"), "/MNQ's front is a dated contract")
    return contract if str(contract).startswith("future:") else None


def live_future():
    """/MNQ's front, then its quotes and 1m chart."""
    if not in_globex():
        step("/MNQ live", "SKIP: outside Globex hours"); return
    contract = mnq_front()
    if contract is None:
        return
    session = future_session()
    record(f"future legs on session {session}")
    st, src, providers, n_rows = held("quotes", contract, session)
    step(f"{contract} quotes hold=5000", f"status {st} source {src} providers {providers} rows {n_rows}")
    check(st == 200 and src == "live", "future quotes answer source live")
    check(providers == [PROVIDER], f"future quotes name {PROVIDER}")
    forming, closed, providers, status = chart(contract, 75, session)
    step(f"{contract} /ws/market 1m", f"forming at {forming} s, closed at {closed} s",
         f"providers {providers}", f"status provider {status.get('provider')} liveness {status.get('liveness')}")
    check(providers == [PROVIDER] and status.get("provider") == PROVIDER, f"future bars name {PROVIDER}")
    if forming is None and closed is None:
        print("    the future's candles answered nothing: instrumentType \"future\" is refused or wrong")
    check(forming is not None, "future: a forming bar")
    check(closed is not None and closed <= 65, "future: a closed bar within 65 s")
    root = "continuous:@MNQ"
    st, src, providers, n_rows = held("trades", root, session)
    step(f"{root} trades hold=5000", f"status {st} source {src} providers {providers} rows {n_rows}")
    check(st == 200 and providers == [PROVIDER], f"continuous trades name {PROVIDER}")
    forming, closed, providers, status = chart(root, 75, session)
    step(f"{root} /ws/market 1m", f"forming at {forming} s, closed at {closed} s",
         f"providers {providers}", f"status provider {status.get('provider')} liveness {status.get('liveness')}")
    check(providers == [PROVIDER] and status.get("provider") == PROVIDER, f"continuous bars name {PROVIDER}")
    check(forming is not None, "continuous: a forming bar")
    check(closed is not None and closed <= 65, "continuous: a closed bar within 65 s")


def live_chain():
    """$SPX's live chain on its nearest SPXW expiry, the call nearest the spot: one frame with greeks and OI."""
    st, _, _, rows = reference_read("chains", {"symbols": ITEMS["index"], "root": "SPXW", "dte_to": 7,
                                                "strikes": 1, "provider": PROVIDER})
    rows = rows if isinstance(rows, list) else []
    near = min(rows, key=lambda r: str(r.get("expiry")), default=None)
    step(f"{ITEMS['index']} SPXW nearest expiry, robinhood-web", f"status {st} rows {len(rows)} picked {near and (near.get('expiry'), near.get('strike'))}")
    check(near is not None, "an SPXW contract to stream")
    if near is None:
        return
    strike = f"{float(near['strike']):g}"
    st, src, providers, rows = reference_read("chains", {"symbols": ITEMS["index"], "hold": 5000, "limit": 5,
                                                          "expiry": str(near["expiry"])[:10], "right": "call",
                                                          "strike_min": strike, "strike_max": strike})
    rows = rows if isinstance(rows, list) else []
    step(f"{ITEMS['index']} chains hold=5000, {near['expiry']} {strike} call",
         f"status {st} source {src} providers {providers} rows {len(rows)}",
         f"last row {rows[-1] if rows else None}")
    check(st == 200 and providers == [PROVIDER], f"the live chain names {PROVIDER}")
    check(greeked(rows), "a live chain row holds IV, delta and open interest")


def chain_capacity(seconds=45, opened=8):
    """The Options panel's load on one md socket: the 20 strikes nearest the spot on each of $SPX's `opened` nearest
    SPXW expiries, each its own `/ws/market` chains stream as `ChainMode.tsx` asks, all at once for `seconds`.
    Recorded per expiry: contracts asked, contracts that streamed a row, and those with IV, delta and OI."""
    st, _, _, rows = reference_read("chains", {"symbols": ITEMS["index"], "root": "SPXW", "dte_to": 14,
                                                "strikes": 20, "provider": PROVIDER})
    rows = rows if isinstance(rows, list) else []
    expiries = sorted({str(r["expiry"])[:10] for r in rows})[:opened]
    step(f"{ITEMS['index']} SPXW 20 strikes, robinhood-web", f"status {st} rows {len(rows)} expiries {expiries}")
    check(len(expiries) >= 2, "two or more SPXW expiries to stream")
    asked, seen, full, statuses = {}, {}, {}, []
    sock = wslive.open(port, wire_token(), "/ws/market")
    try:
        for i, expiry in enumerate(expiries):
            mine = [r for r in rows if str(r["expiry"])[:10] == expiry]
            strikes = sorted(float(r["strike"]) for r in mine)
            sid = f"c{i}"
            asked[sid], seen[sid], full[sid] = (expiry, len(mine)), set(), set()
            wslive.send(sock, json.dumps({"type": "stream", "id": sid, "product": "chains",
                                          "symbols": [ITEMS["index"]], "expiry": expiry,
                                          "strike_min": f"{strikes[0]:g}", "strike_max": f"{strikes[-1]:g}"}))
        for header, tail in wslive.tails(sock, seconds):
            if header.get("type") == "status":
                statuses.append({k: header[k] for k in ("id", "provider", "liveness", "reason") if header.get(k)})
            elif header.get("type") == "rows" and header.get("id") in seen and tail:
                for row in wirearrow.Arrow(tail).rows:
                    key = (row.get("strike"), row.get("right"))
                    seen[header["id"]].add(key)
                    if greeked([row]): full[header["id"]].add(key)
    finally:
        sock.close()
    for sid, (expiry, n) in asked.items():
        record(f"chain capacity {expiry}: {n} asked, {len(seen[sid])} streamed, {len(full[sid])} with IV, delta and OI")
    record(f"chain capacity statuses: {statuses[-2 * len(asked):]}")
    check(asked and all(len(seen[sid]) >= 0.9 * n for sid, (_, n) in asked.items()),
          f"each of {len(asked)} open expiries streams 90% or more of its contracts on one socket")


def live_statistics():
    """SPY's and $SPX's statistics pinned to robinhood-web: each names it, with iv and iv_percentile."""
    for item in ("equity:SPY", ITEMS["index"]):
        st, _, providers, rows = reference_read("statistics", {"symbols": item, "provider": PROVIDER,
                                                          "from": int(time.time()) - 30 * 86400})
        rows = rows if isinstance(rows, list) else []
        stats = stated(rows)
        step(f"{item} statistics, robinhood-web", f"status {st} providers {providers} rows {len(rows)}",
             f"stated {sorted(stats)}")
        check(st == 200 and providers == [PROVIDER], f"{item} statistics name {PROVIDER}")
        check({"iv", "iv_percentile"} <= stats, f"{item} statistics state iv and iv_percentile")


def live_statistics_stream(seconds=15):
    """SPY's and $SPX's `statistics` off /ws/market, pinned to robinhood-web, for `seconds`. Judged: SPY's open, high
    and low rows carry ts_ref; $SPX states iv and expiry_iv rows, the expiry_iv ones with ts_ref. Recorded, stat words,
    presence and equality only, never a value: whether SPY sends a close row and when (ET); whether SPY's live iv equals
    the newest daily candle's iv that get/statistics answers."""
    items = {"spy": "equity:SPY", "spx": ITEMS["index"]}
    rows = {sid: [] for sid in items}
    first_close = None
    sock = wslive.open(port, wire_token(), "/ws/market")
    try:
        for sid, item in items.items():
            wslive.send(sock, json.dumps({"type": "stream", "id": sid, "product": "statistics", "symbols": [item],
                                          "provider": PROVIDER}))
        for header, tail in wslive.tails(sock, seconds):
            if header.get("type") == "rows" and header.get("id") in rows and tail:
                got = wirearrow.Arrow(tail).rows
                rows[header["id"]] += got
                if header["id"] == "spy" and first_close is None and any(r.get("stat") == "close" for r in got):
                    first_close = et_now()
    finally:
        sock.close()
    spy, spx = rows["spy"], rows["spx"]
    day = lambda sid, stat: [r for r in rows[sid] if r.get("stat") == stat and r.get("price") is not None]
    step(f"{items['spy']} and {items['spx']} statistics stream, {PROVIDER}, {seconds} s",
         f"spy stated {sorted(stated(spy))}", f"spx stated {sorted(stated(spx))}")
    for stat in ("open", "high", "low"):
        check(day("spy", stat) and all(r.get("ts_ref") for r in day("spy", stat)), f"SPY's {stat} rows carry ts_ref")
    check(day("spx", "iv"), "$SPX states iv rows")
    check(day("spx", "expiry_iv") and all(r.get("ts_ref") for r in day("spx", "expiry_iv")),
          "$SPX states expiry_iv rows, each with ts_ref")
    record(f"SPY close row: {'sent at ' + first_close.strftime('%H:%M ET') if first_close else 'not sent'}")
    st, _, _, answered = reference_read("statistics", {"symbols": items["spy"], "provider": PROVIDER,
                                                      "from": int(time.time()) - 30 * 86400})
    daily = newest_daily_iv(answered if isinstance(answered, list) else [])
    live = day("spy", "iv")
    record("SPY live iv vs newest daily candle iv: " + (
        "not compared (a side states none)" if not live or daily is None
        else "equal" if live[-1]["price"] == daily else "differ"))


def held(product, item, session="regular"):
    """One `hold=5000` read of `item`: status, `source`, the rows' providers, the row count (the body's words on a
    refusal)."""
    q = urllib.parse.urlencode({"symbols": item, "hold": 5000, "limit": 5, "session": session})
    st, body = get(f"/get/{product}?{q}", 30)
    if isinstance(body, wirearrow.Arrow):
        src, rows = body.source, body.rows
        meta = body.meta.get("provider")
    else:
        meta = None
        try: body = json.loads(body)
        except (TypeError, ValueError): return st, None, [], str(body)[:200]
        src, rows = body.get("source"), body.get("rows")
        if not isinstance(rows, list): return st, src, [], str(body)[:200]
    named = sorted({row.get("provider") for row in rows} - {None})
    return st, src, named or ([meta] if meta else []), len(rows)


def reference_read(product, params):
    """One `get/<product>` read: status, `source`, every provider its rows, their `served_by`, its meta or a details
    row's `sources` name, and the rows (the parsed body, else its text, on a refusal)."""
    st, body = get(f"/get/{product}?{urllib.parse.urlencode(params)}", 60)
    if isinstance(body, wirearrow.Arrow):
        src, rows, meta = body.source, body.rows, body.meta.get("provider")
    else:
        try: body = json.loads(body)
        except (TypeError, ValueError): return st, None, [], body
        src, rows, meta = body.get("source"), body.get("rows"), body.get("provider")
        if not isinstance(rows, list): return st, src, [], body
    named = {row.get("provider") for row in rows} - {None}
    for row in rows:
        if isinstance(row.get("served_by"), list): named |= set(row["served_by"]) - {None}
        if isinstance(row.get("sources"), list): named |= {one.get("provider") for one in row["sources"]} - {None}
    # Arrow metadata states the provider per item as a JSON string: `{"equity:AAPL": "robinhood-web"}`.
    if isinstance(meta, str) and meta.startswith("{"):
        meta = json.loads(meta)
    named |= set(meta.values()) if isinstance(meta, dict) else {meta} - {None}
    return st, src, sorted(named), rows


def midnight(d): return int(datetime(d.year, d.month, d.day, tzinfo=timezone.utc).timestamp())


def session_day():
    """The newest weekday before today: a full session the vendor has closed."""
    d = datetime.now(timezone.utc).date() - timedelta(days=1)
    while d.weekday() >= 5: d -= timedelta(days=1)
    return d


def bars(item, timeframe, start, end, session="regular"):
    """One bars read of `item`: status, `source`, the rows' providers, the row count (the body's words on a
    refusal), the rows' (New York start time, provider) by time."""
    q = urllib.parse.urlencode({"symbols": item, "timeframe": timeframe, "from": start, "to": end, "session": session})
    st, body = get(f"/get/bars?{q}", 120)
    if isinstance(body, wirearrow.Arrow):
        ny = ZoneInfo("America/New_York")
        rows = sorted((t.astimezone(ny), row.get("provider")) for t, row in zip(body.column("start_dt"), body.rows))
        return st, body.source, sorted({row.get("provider") for row in body.rows} - {None}), len(body), rows
    return st, None, [], str(body)[:200], []


def bars_again(item, timeframe, start, end, session="regular"):
    """The repeat of a bars read: asked again each second, up to 10 s, until `source` is `store` (the store write is
    async and no read waits on it); how long that took is recorded."""
    began = time.time()
    while True:
        got = bars(item, timeframe, start, end, session)
        waited = time.time() - began
        if got[1] == "store" or waited >= 10: break
        time.sleep(1)
    record(f"{item} {timeframe} {session} repeat read {got[1]} after {waited:.1f} s")
    return got


def chart(item, seconds, session="regular"):
    """`item`'s 1m bars off /ws/market for `seconds`: the second the first forming and the first
    closed live row arrived, the live rows' providers, and the last status frame."""
    sock = wslive.open(port, wire_token(), "/ws/market")
    wslive.send(sock, json.dumps({"type": "stream", "id": "w", "product": "bars", "symbols": [item],
                                  "timeframe": "1m", "session": session}))
    start, forming, closed, providers, status = time.time(), None, None, set(), {}
    try:
        for header, tail in wslive.tails(sock, seconds):
            at = round(time.time() - start, 2)
            if header.get("type") == "status":
                status = header
            if header.get("type") != "rows" or header.get("history") is not False or not tail:
                continue
            for row in wirearrow.Arrow(tail).rows:
                providers.add(row.get("provider"))
                if row.get("closed") is False and forming is None: forming = at
                if row.get("closed") is True and closed is None: closed = at
            if forming is not None and closed is not None and status:
                break
    finally:
        sock.close()
    return forming, closed, sorted(providers - {None}), status


def book(item, seconds, first=False, session="24h"):
    """`item`'s depth off /ws/market for `seconds` (`first`: until its first frame), asked as `packages/plugin/state/ticks.ts`
    asks it: each frame's rows, and the last status frame."""
    sock = wslive.open(port, wire_token(), "/ws/market")
    wslive.send(sock, json.dumps({"type": "stream", "id": "d", "product": "depth", "symbols": [item], "session": session}))
    frames, status = [], {}
    try:
        for header, tail in wslive.tails(sock, seconds):
            if header.get("type") == "status":
                status = header
            elif header.get("type") == "rows" and tail:
                frames.append(wirearrow.Arrow(tail).rows)
                if first:
                    break
    finally:
        sock.close()
    return frames, status


def ordered(rows):
    """Whether one frame is a book: bids descending and asks ascending by price, each side's levels 0.., and
    best bid < best ask."""
    side = lambda name: [r for r in rows if r.get("side") == name]
    bids, asks = side("bid"), side("ask")
    prices = lambda levels: [r["price"] for r in levels]
    return (prices(bids) == sorted(prices(bids), reverse=True) and prices(asks) == sorted(prices(asks))
            and all([r["level"] for r in levels] == list(range(len(levels))) for levels in (bids, asks))
            and len(bids) + len(asks) == len(rows)
            and (not bids or not asks or bids[0]["price"] < asks[0]["price"]))


def book_checks(item, label, session="24h"):
    """`item`'s book for 30 s as the window's ladder asks it, then closed and reopened within 2 s."""
    seconds = 30
    frames, status = book(item, seconds, session=session)
    rate = len(frames) / seconds
    step(f"{item} depth on /ws/market for {seconds} s", f"{len(frames)} frames, {rate:.1f} a second",
         f"status provider {status.get('provider')} liveness {status.get('liveness')}")
    check(status.get("provider") == PROVIDER, f"{label} depth names {PROVIDER}")
    check(rate >= 2, f"{label} depth: 2 or more frames a second")
    bad = [i for i, rows in enumerate(frames) if not ordered(rows)]
    check(frames and not bad, f"every {label} frame is a book, bids descending, asks ascending, best bid < best ask (bad: {bad[:5]})")
    if frames:
        counts = sorted(len(rows) for rows in frames)
        record(f"{label} orders a frame: min {counts[0]}, median {counts[len(counts) // 2]}, max {counts[-1]}")
        last = frames[-1]
        record(f"{label} best bid {next((r['price'] for r in last if r['side'] == 'bid'), None)}, "
               f"best ask {next((r['price'] for r in last if r['side'] == 'ask'), None)}")
    # A book closed and reopened within 2 s joins the held fan-out: it must be asked its snapshot again.
    before, _ = book(item, 5, session=session)
    time.sleep(1)
    after, _ = book(item, 10, first=True, session=session)
    step(f"{item} depth closed and reopened within 2 s",
         f"{len(before[-1]) if before else 0} orders in the last frame before, {len(after[0]) if after else 0} in the first after")
    check(before and after and len(after[0]) >= 0.9 * len(before[-1]),
          f"{label} first frame after the reopen holds 90% or more of the orders the last before the close did")
    print("    the kernel log names any side word the book refused (`robinhood-web: <symbol>'s book refused`)")


walklog.tee(state_dir, f"robinhood-web-walk-{phase}")
try:
    link = wslive.settled(port, wire_token())
except (OSError, urllib.error.URLError, wslive.Unsettled) as e:
    print(f"no Taji answers on {port} with {state_dir}'s wire token ({e}): launch it headless first"); sys.exit(1)
WEB = (link.get("data") or {}).get(PROVIDER)
if (link.get("vault") or {}).get("state") != "unlocked":
    print("the vault is not open: unlock it in Taji's window or with taji-link, then rerun"); sys.exit(1)
if WEB is None:
    print("this kernel holds no robinhood-web record: run `taji-link robinhood-web` in a terminal first"); sys.exit(1)
AGENTIC = "robinhood-agentic" in (link.get("venues") or {})

# ---- link: the record, read; the sign-in is the user's
if phase == "link":
    step('link.data["robinhood-web"]', f"{WEB}")
    check(WEB.get("enabled") is True, "robinhood-web is linked, its data on")
    check(WEB.get("expired") is False, "its sign-in is not spent")
    keyed = sorted(k for k, v in (link.get("data") or {}).items() if v not in (None, {}))
    record(f"data linked: {keyed}; robinhood-agentic linked: {AGENTIC}")
    if WEB.get("expired"):
        print("\nthe sign-in is spent: run `taji-link robinhood-web`, then this phase again")

# ---- live: held quotes and trades, then the chart's bars
elif phase == "live":
    record(f"robinhood-agentic linked beside it: {AGENTIC}")
    equity = ITEMS["equity"]
    if not in_web_24h():
        step("equity live", "SKIP: outside Robinhood's 24 Hour Market (Sunday 20:00 to Friday 20:00 ET)")
    else:
        session = "regular" if in_rth() else "24h"
        record(f"equity legs on session {session}")
        st, src, providers, rows = held("quotes", equity, session)
        step(f"{equity} quotes hold=5000", f"status {st} source {src} providers {providers} rows {rows}")
        check(st == 200 and src == "live", "equity quotes answer source live")
        check(providers == [PROVIDER], f"equity quotes name {PROVIDER}")
        check(isinstance(rows, int) and rows > 0, "equity quotes stream a row")
        st, src, providers, rows = held("trades", equity, session)
        step(f"{equity} trades hold=5000", f"status {st} source {src} providers {providers} rows {rows}")
        check(st == 200 and providers == [PROVIDER], f"equity trades name {PROVIDER}")
        forming, closed, providers, status = chart(equity, 75 if session == "regular" else 135, session)
        step(f"{equity} /ws/market 1m", f"forming at {forming} s, closed at {closed} s",
             f"providers {providers}", f"status provider {status.get('provider')} liveness {status.get('liveness')}")
        check(providers == [PROVIDER] and status.get("provider") == PROVIDER, f"equity bars name {PROVIDER}")
        check(status.get("liveness") == "live", "equity bars read liveness live")
        if session == "regular":
            check(forming is not None and forming <= 2, "equity: a forming bar within 2 s")
            check(closed is not None and closed <= 65, "equity: a closed bar within 65 s")
        else:
            record(f"equity 24h: forming at {forming} s, closed at {closed} s")
            check(forming is not None, "equity: a forming bar")
            check(closed is not None, "equity: a closed bar")
    if not in_rth():
        step("index and option live", "SKIP: outside regular hours")
    else:
        for cls in ("index", "option"):
            item = ITEMS[cls]
            st, src, providers, rows = held("quotes", item)
            step(f"{item} quotes hold=5000", f"status {st} source {src} providers {providers} rows {rows}")
            check(st == 200 and src == "live", f"{cls} quotes answer source live")
            check(providers == [PROVIDER], f"{cls} quotes name {PROVIDER}")
            if cls == "index" and not rows:
                print("    the index answered nothing: its subscription's instrumentType \"index\" is unconfirmed")
            check(isinstance(rows, int) and rows > 0, f"{cls} quotes stream a row")
        forming, closed, providers, status = chart(ITEMS["index"], 75)
        step(f"{ITEMS['index']} /ws/market 1m", f"forming at {forming} s, closed at {closed} s",
             f"providers {providers}", f"status provider {status.get('provider')} liveness {status.get('liveness')}")
        check(providers == [PROVIDER] and status.get("provider") == PROVIDER, f"index bars name {PROVIDER}")
        check(status.get("liveness") == "live", "index bars read liveness live")
        if forming is None and closed is None:
            print("    the index's candles answered nothing: instrumentType \"index\" is refused or wrong")
        check(forming is not None, "index: a forming bar")
        check(closed is not None and closed <= 65, "index: a closed bar within 65 s")
        live_chain()
        chain_capacity()
    live_statistics()
    live_statistics_stream()
    live_future()
    pair = ITEMS["crypto"]
    for product in ("quotes", "trades"):
        st, src, providers, rows = held(product, pair, "24h")
        step(f"{pair} {product} hold=5000", f"status {st} source {src} providers {providers} rows {rows}")
        check(st == 200 and src == "live", f"crypto {product} answer source live")
        check(providers == [PROVIDER], f"crypto {product} name {PROVIDER}")
    forming, closed, providers, status = chart(pair, 75)
    step(f"{pair} /ws/market 1m", f"forming at {forming} s, closed at {closed} s",
         f"providers {providers}", f"status provider {status.get('provider')} liveness {status.get('liveness')}")
    check(providers == [PROVIDER] and status.get("provider") == PROVIDER, f"crypto bars name {PROVIDER}")
    if forming is None and closed is None:
        print("    the pair's candles answered nothing: instrumentType \"crypto\" is refused or wrong")
    check(forming is not None, "crypto: a forming bar")
    check(closed is not None and closed <= 65, "crypto: a closed bar within 65 s")

# ---- history: the vendor's candles, then the store's copy
elif phase == "history":
    record(f"robinhood-agentic linked beside it: {AGENTIC}"
           + ("; rows from agentic then web, the option web alone" if AGENTIC else f"; every row names {PROVIDER}"))

    def answers(cls, what, st, src, providers, got):
        """The first read's check: off the vendor, its providers as the hub ranks them."""
        if not AGENTIC or cls == "option":
            check(st == 200 and src == "vendor" and providers == [PROVIDER],
                  f"{what} answers off the vendor, {PROVIDER}"
                  + (" alone: agentic ranks intraday option bars last, they carry no volume" if AGENTIC else ""))
            return
        names = [p for _, p in got]
        first_web = next((t for t, p in got if p == PROVIDER), None)
        record(f"{what}: {len(names) - names.count(PROVIDER)} rows from agentic, {names.count(PROVIDER)} from {PROVIDER}"
               + (f", the first web row at {first_web}" if first_web else ""))
        check(st == 200 and src == "vendor" and ranked(cls, names),
              f"{what} answers off the vendor, agentic first, web filling what agentic has not served")

    day = session_day()
    windows = {"1m": (midnight(day), midnight(day) + 86_400), "D": (midnight(day) - 365 * 86_400, midnight(day) + 86_400)}
    asks = [("index", "1m"), ("index", "D"), ("equity", "1m"), ("equity", "D"), ("option", "1m")]
    for cls, timeframe in asks:
        item = ITEMS[cls]
        start, end = windows[timeframe]
        st, src, providers, rows, got = bars(item, timeframe, start, end)
        st2, src2, providers2, rows2, _ = bars_again(item, timeframe, start, end)
        step(f"{item} {timeframe} {datetime.fromtimestamp(start, timezone.utc).date()}..",
             f"status {st} source {src} providers {providers} rows {rows}",
             f"repeat status {st2} source {src2} providers {providers2} rows {rows2}")
        answers(cls, f"{cls} {timeframe}", st, src, providers, got)
        check(st2 == 200 and src2 == "store" and rows2 == rows, f"{cls} {timeframe} repeats from the store")
        if (cls, timeframe) == ("equity", "1m"):
            st, src, providers, rows, got = bars(item, timeframe, start, end, "24h")
            st2, src2, providers2, rows2, _ = bars_again(item, timeframe, start, end, "24h")
            night = sum(t.hour >= 20 or t.hour < 4 for t, _ in got)
            step(f"{item} {timeframe} session 24h {datetime.fromtimestamp(start, timezone.utc).date()}..",
                 f"status {st} source {src} providers {providers} rows {rows}, {night} between 20:00 and 04:00 ET",
                 f"repeat status {st2} source {src2} providers {providers2} rows {rows2}")
            answers(cls, f"{cls} {timeframe} 24h", st, src, providers, got)
            check(st2 == 200 and src2 == "store" and rows2 == rows, f"{cls} {timeframe} 24h repeats from the store")
            if night == 0:
                print("    no row between 20:00 and 04:00 ET: the 24h admission is wrong")
            check(night > 0, f"{cls} {timeframe} 24h holds overnight rows")
    contract = mnq_front()
    if contract:
        for timeframe, days, session in [("1m", 1, "regular"), ("5m", 5, "regular"), ("1h", 5, "extended")]:
            end = midnight(day) + 86_400
            start = end - days * 86_400
            st, src, providers, rows, _ = bars(contract, timeframe, start, end, session)
            st2, src2, providers2, rows2, _ = bars_again(contract, timeframe, start, end, session)
            step(f"{contract} {timeframe} {session} {datetime.fromtimestamp(start, timezone.utc).date()}..",
                 f"status {st} source {src} providers {providers} rows {rows}",
                 f"repeat status {st2} source {src2} providers {providers2} rows {rows2}")
            check(st == 200 and src == "vendor" and providers == [PROVIDER], f"future {timeframe} answers off the vendor, {PROVIDER}")
            check(st2 == 200 and src2 == "store" and rows2 == rows, f"future {timeframe} repeats from the store")
    for timeframe in ("1m", "D"):
        start, end = windows[timeframe]
        st, src, providers, rows, _ = bars(ITEMS["crypto"], timeframe, start, end)
        st2, src2, providers2, rows2, _ = bars_again(ITEMS["crypto"], timeframe, start, end)
        step(f"{ITEMS['crypto']} {timeframe} {datetime.fromtimestamp(start, timezone.utc).date()}..",
             f"status {st} source {src} providers {providers} rows {rows}",
             f"repeat status {st2} source {src2} providers {providers2} rows {rows2}")
        check(st == 200 and src == "vendor" and providers == [PROVIDER], f"crypto {timeframe} answers off the vendor, {PROVIDER}")
        check(st2 == 200 and src2 == "store" and rows2 == rows, f"crypto {timeframe} repeats from the store")
# ---- reference: the REST reads, ranked after agentic
elif phase == "reference":
    expected = "robinhood-agentic" if AGENTIC else PROVIDER
    record(f"robinhood-agentic linked beside it: {AGENTIC}; the bare reads should name {expected}")
    reads = [
        ("fundamentals", {"symbols": "equity:AAPL", "kind": "float"}),
        ("earnings", {"symbols": "equity:AAPL", "from": str(datetime.now(timezone.utc).date() - timedelta(days=365)),
                      "limit": 5}),
        ("news", {"symbols": "equity:AAPL", "from": str(datetime.now(timezone.utc).date() - timedelta(days=30)),
                  "limit": 5}),
        ("search", {"class": "equity", "search": "apple", "limit": 5}),
        ("search", {"class": "index", "search": "SPX", "limit": 5}),
        ("search", {"class": "crypto", "search": "BTC", "limit": 5}),
        ("instrument", {"symbols": "equity:AAPL"}),
        ("instrument", {"symbols": "crypto:BTC/USD"}),
        ("details", {"symbols": "equity:AAPL"}),
        ("chains", {"symbols": "equity:AAPL"}),
        ("chains", {"symbols": "index:$SPX"}),
    ] + [("quotes", {"symbols": item}) for item in (ITEMS["equity"], ITEMS["index"], ITEMS["option"], "crypto:BTC/USD")]
    for product, params in reads:
        what = f"{product} " + " ".join(f"{k}={v}" for k, v in params.items() if k not in ("limit", "from"))
        # News ranks web last, so only a pinned read asks it.
        for pinned in ((True,) if product == "news" else (False, True)):
            want = PROVIDER if pinned else expected
            st, src, providers, rows = reference_read(product, dict(params, **({"provider": PROVIDER} if pinned else {})))
            answered = isinstance(rows, list) and len(rows) > 0
            step(f"{what}{', pinned' if pinned else ''}",
                 f"status {st} source {src} providers {providers} rows {len(rows) if isinstance(rows, list) else str(rows)[:200]}")
            check(st == 200 and answered, f"{what} answers rows")
            fell_back = not pinned and AGENTIC and want not in providers and PROVIDER in providers
            if fell_back:
                # Web answering a bare read is right only when agentic, ranked first, refuses it.
                def ask_agentic():
                    a_st, _, _, a_why = reference_read(product, dict(params, provider=AGENTIC_NAME))
                    return a_st, a_why
                verdict, a_st, a_why = refusal_verdict(ask_agentic)
                a_why = str(a_why)[:200]
                if verdict != "answered":
                    record(f"{what}: robinhood-agentic refused, {a_st} {a_why}")
                if verdict == "not_served":
                    check(True, f"{what}: agentic does not serve it ({a_st} {a_why}), web behind it answered")
                elif verdict == "never_freed":
                    check(False, f"{what}: agentic's budget never freed ({a_st} {a_why})")
                elif verdict == "refused":
                    check(False, f"{what}: agentic refused with neither a rate limit nor not-served ({a_st} {a_why})")
                else:
                    _, _, again, _ = reference_read(product, params)
                    if want in again:
                        record(f"{what}: the first bare read fell back on a refusal that has since cleared")
                    check(want in again, f"{what} names {want}")
            elif providers:
                check(want in providers, f"{what} names {want}")
            else:
                record(f"{what}: the answer names no provider")
            if product == "quotes":
                check(src == "vendor", f"{what} answers off the vendor")
            if product == "chains" and answered:
                record(f"{what}: a row quoted {any(r.get('bid') is not None or r.get('ask') is not None for r in rows)}")
# ---- depth: the books the hub keeps off `Order` rows, NTV for an equity, AGGREGATE for a pair
elif phase == "depth":
    record(f"robinhood-agentic linked beside it: {AGENTIC}")
    frames, status = book(ITEMS["crypto"], 30)
    step(f"{ITEMS['crypto']} depth on /ws/market for 30 s", f"{len(frames)} frames, {len(frames) / 30:.1f} a second",
         f"status provider {status.get('provider')} liveness {status.get('liveness')}")
    check(status.get("provider") == PROVIDER, f"crypto depth names {PROVIDER}")
    bad = [i for i, rows in enumerate(frames) if not ordered(rows)]
    check(frames and not bad, f"every crypto frame is a book (bad: {bad[:5]})")
    if frames:
        counts = sorted(len(rows) for rows in frames)
        record(f"crypto orders a frame: min {counts[0]}, median {counts[len(counts) // 2]}, max {counts[-1]}")
    if not in_depth_hours():
        step("depth", "SKIP: Nasdaq's overnight book is unsized (NaN), measured 2026-11-06")
    else:
        book_checks(ITEMS["equity"], "AAPL")
    if not in_globex():
        step("/MNQ depth", "SKIP: outside Globex hours")
    elif (contract := mnq_front()) is not None:
        session = future_session()
        record(f"future depth on session {session}")
        book_checks(contract, "the future's", session)

print(f"\n{len(fails)} FAIL" + "".join(f"\n  - {f}" for f in fails))
sys.exit(len(fails))
