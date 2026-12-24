#!/usr/bin/env python3
"""The TradeStation walk, on the SIM host's rows (`tradestation_paper_*`).

Usage: tradestation_walk.py <port> link|data|future|option|fop|plan|vertical|spx_stop|own_stop|spread_stop|cross_entry|cleanup.
Each phase prints numbered PASS/FAIL checkpoints, `RECORD ·` lines for what is
measured rather than judged, and exits with its FAIL count. Whoever runs it
boots the kernel (see AGENTS.md); this script never boots one.

  link     opens the vault, then `link/venue/oauth` on the user's own key and
           secret: the kernel opens TradeStation's sign-in, which the user
           completes in the browser; with TRADESTATION_REFRESH_TOKEN set it is
           posted too, and the kernel links off it with no browser
  data     bars, quote and the listing per class: MNQ's front (bars, quote,
           `search`), a SPY call near the money on the nearest expiry 30 or
           more days out, else the farthest listed (bars, quote, chain), an NQ
           future option near the money (chain, quote, bars)
  future   MNQ's front on the futures row; option the SPY call on the margin
  option   row. Each: a Buy Limit qty 1 at 0.7x its last rested, read Working,
           repriced up one tick, cancelled, read Canceled; with WALK_MARKET=1
           also a Market Buy qty 1 read Filled, then the position closed and
           read flat
  fop      the NQ future option on the futures row: TradeStation's order API
           refuses future options (plugins/tradestation/README.md ## Orders), so
           the Buy Limit (and with WALK_MARKET=1 the Market Buy) is refused 409
           `no_route` "does not trade future_option", nothing placed
  plan     per class, on a held contract (bought at market under WALK_MARKET=1,
           else SKIP): plans/open one take at 1.3x and a stop at 0.7x, plans/arm,
           the legs read WORKING, plans/disarm, then what it bought closed
  vertical a SPY call vertical on the margin row (buy spy_call's strike, sell
           the next one up) at a debit of 0.1x its natural, ref_price omitted:
           GTC read Working, cancelled, read Canceled; while the market is
           closed (16:00-09:30 ET, weekends) also DAY, read Rejected with the
           venue's closed-market reason. Nothing fills
  spx_stop on the margin row, WALK_MARKET=1 and 09:30-16:00 ET on a weekday
           only (else SKIP): an SPXW call nearest SPX's last on the nearest
           expiry bought at market, then a plan whose stop is judged on
           `index:SPX`: a tick stop on the contract itself armed on a
           `quotes` stream from `tradestation`, then disarmed; the arm refused
           on a level already past SPX's last, armed held a half point under it, a move past it refused, moved along until SPX
           trades through, then exactly one Sell 1 Exit(human) Filled, flat,
           the exits row and the plan gone
  own_stop WALK_MARKET=1: MNQ's front on the futures row while Globex trades
           (else SKIP), then an SPXW call on the margin row 09:30-16:00 ET on a
           weekday (else SKIP); each bought at market, a plan whose stop is
           judged on the contract's own prints ARM_TICKS ticks under its last
           on its tick grid, an `on` stop naming its own item, judged on ticks
           (both rows rest a plain one at the venue), armed held
           (a declined arm retried twice off a fresh last), Taji holding it on
           a live stream (MNQ `trades` from `tradestation`, SPXW `quotes`),
           moved up to one tick under the last until a print trades through,
           then exactly one Sell 1 Exit(human) Filled, flat, the exits row and
           the plan gone
  spread_stop WALK_MARKET=1, 09:30-16:00 ET on a weekday (else SKIP): a SPY
           call vertical on the margin row (spy_call's strike bought, the next
           one up sold) bought at its natural with one exit tranche whose stop
           sits one net tick under the net mid, judged on each leg's quotes:
           exactly one reversed spread Exit(human) placed and Filled, flat
  cross_entry WALK_MARKET=1 while Globex trades (else SKIP): SPY and QQQ judged on
           quote mid, on Robinhood's quotes when its stream sends a bid and ask in 5 s
           (`link/prefer` puts it first for equity data, restored after), else
           04:00-20:00 ET on a weekday on the hub's own ranking, else SKIP. An
           MNQ front Buy 1 Market on the futures row held by Taji until SPY's
           mid >= a level: one already past refused, nothing held; one 0.10
           over the mid held (`held_by: taji`, its exits activation on MNQ's
           row, a live fresh `quotes` feed), cancelled and held again 0.02 over
           a fresh mid every 60 s while it sits more than 0.02 over (a held
           order takes no reprice), until exactly one entry Filled and the rest
           cancelled, +1 MNQ; then a stop judged on QQQ's mid: an arm already
           past refused 409 `declined`, one 0.20 under the mid armed held (a
           declined arm retried twice off a fresh mid) and moved along until exactly one Sell 1 Exit(human) Filled, flat, the
           exits row and the plan gone
  cleanup  every working order on each SIM row cancelled, and every position in
           what this walk trades (MNQ's front, a SPY or SPXW option) closed; an
           NQ future option too, though `fop` places none

Env: TAJI_STATE_DIR (required), TRADESTATION_API_KEY, TRADESTATION_API_SECRET, TRADESTATION_REFRESH_TOKEN
(link: posted to the kernel alone, never printed; the token optional),
GATE_VAULT_PASSWORD (link: seals a vault it mints;
unlocks a locked one), WALK_CONTRACT (MNQ's front, else the quarterly month this
script computes; NQ takes its month), WALK_MARKET=1 (the fills).

Guards: only `tradestation_paper_*` rows are acted on, a `tradestation_live_*`
row never; every acting verb carries `live: false`, which the kernel refuses on a
live book.
"""
import json, math, os, re, sys, time
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "..", "engine", "crates", "taji", "scripts"))
import walklog, wslive, wirearrow
import urllib.error, urllib.parse, urllib.request
from datetime import date, datetime
from decimal import ROUND_FLOOR, Decimal
from zoneinfo import ZoneInfo

PHASES = ("link", "data", "future", "option", "fop", "plan", "vertical", "spx_stop", "own_stop", "spread_stop", "cross_entry",
          "cleanup")
if len(sys.argv) != 3 or sys.argv[2] not in PHASES:
    print(f"usage: tradestation_walk.py <port> {'|'.join(PHASES)}"); sys.exit(2)
port, phase = int(sys.argv[1]), sys.argv[2]
base = f"http://127.0.0.1:{port}"
state_dir = walklog.state_dir()
market_on = os.environ.get("WALK_MARKET") == "1"
WORKING = ("PendingIntent", "Acked", "PartiallyFilled")
NOW = int(time.time())
# own_stop arms this many ticks under the last: a print between the read and the arm must not reach it.
ARM_TICKS = 8
# cross_entry arms QQQ's stop this far under its mid on the 0.01 grid, for the same reason.
CROSS_MARGIN = 0.20
# cross_entry holds its entry this far over SPY's mid, so the hold reads `held` before any fire.
HOLD_MARGIN = 0.10
q = lambda s: urllib.parse.quote(s, safe="")


Arrow = wirearrow.Arrow


def qrow(body):
    """A `get/quotes` point answer's first row (`bid`, `ask`, `last`, …), `{}` when it has none."""
    return body.rows[0] if isinstance(body, Arrow) and body.rows else {}


def show(body, n=400):
    return json.dumps(body, default=str)[:n]


def token():
    with open(os.path.join(state_dir, "wire-token")) as f: return f.read().strip()


def call(method, path, body=None, timeout=60):
    headers = {"x-taji-token": token(), "content-type": "application/json"}
    data = None if body is None else json.dumps(body).encode()
    req = urllib.request.Request(base + path, data=data, method=method, headers=headers)
    try:
        with urllib.request.urlopen(req, timeout=timeout) as r:
            return r.status, j(wirearrow.body(r.headers.get("content-type"), r.read()))
    except urllib.error.HTTPError as e:
        return e.code, j(e.read().decode())


def j(s):
    try: return json.loads(s)
    except Exception: return s


def get(p, timeout=60): return call("GET", p, timeout=timeout)
def post(p, b=None, timeout=60): return call("POST", p, b if b is not None else {}, timeout)


def arm_plan(acct, item, **body):
    """`plans/arm` of `item`'s plan on `acct`, naming the `rev` it reads now."""
    rev = (get(f"/read/trading/{acct}/plans/{q(item)}")[1] or {}).get("rev")
    return post(f"/verb/trading/{acct}/plans/arm", {"symbol": item, "plan_rev": rev, **body}, timeout=120)


n, fails = 0, []
def step(what, *lines):
    global n; n += 1
    print(f"\nSTEP {n} · {what}", flush=True)
    for line in lines: print("   ", line, flush=True)


def check(ok, what):
    print(f"    {'PASS' if ok else 'FAIL'} · {what}", flush=True)
    if not ok: fails.append(what)


def wait_for(pred, secs, every=1):
    deadline = time.time() + secs
    while time.time() < deadline:
        got = pred()
        if got: return got
        time.sleep(every)
    return None


def sim_rows():
    return [r for r in (get("/read/link/accounts")[1] or [])
            if r.get("brokerage") == "tradestation" and not r.get("live")
            and re.fullmatch(r"tradestation_paper_\w+", r.get("id", ""))]


def row_of(kind):
    """The SIM row of TradeStation's `AccountType` `kind` (`futures`, `margin`)."""
    found = [r["id"] for r in sim_rows() if r.get("kind") == kind]
    if not found:
        print(f"no tradestation_paper_ {kind} row: run `link` first. Nothing was placed."); sys.exit(1)
    return found[0]


def orders(acct):
    st, body = get(f"/read/trading/{acct}/orders?working=1")
    return body["rows"] if st == 200 and isinstance(body, dict) else []


def order_row(acct, intent_id):
    st, body = get(f"/read/trading/{acct}/orders/{intent_id}")
    return body if st == 200 and isinstance(body, dict) else None


def all_ids(acct):
    st, body = get(f"/read/trading/{acct}/orders?limit=50")
    return {o.get("intent_id") for o in (body.get("rows") or [] if isinstance(body, dict) else [])}


def positions(acct):
    return {p.get("symbol"): float(p.get("net") or 0)
            for p in (get(f"/read/trading/{acct}/account")[1] or {}).get("positions") or []}


def item_of(acct, symbol):
    """The item of the position row spelled `symbol`."""
    rows = (get(f"/read/trading/{acct}/account")[1] or {}).get("positions") or []
    return next(p["item"] for p in rows if p.get("symbol") == symbol)


def held(acct, names):
    """(symbol as the book spells it, net) of the first of `names` held, else (None, 0)."""
    book = positions(acct)
    return next(((s, book[s]) for s in names if book.get(s)), (None, 0.0))


def front(root):
    """`root`'s quarterly front: this quarter's month until its 10th, then the next."""
    contract = os.environ.get("WALK_CONTRACT")
    if contract: return root + contract[-3:]
    today = date.today()
    year, month = today.year, ((today.month - 1) // 3 + 1) * 3
    if month == today.month and today.day >= 10: month += 3
    if month > 12: year, month = year + 1, month - 12
    return f"{root}{'HMUZ'[month // 3 - 1]}{year % 100:02d}"


def data(product, cls, words, timeout=120):
    """`cls` rides only on a read with no `symbols`; a symbol read names its kind in each item."""
    kind = "" if "symbols=" in words else f"class={cls}&"
    return get(f"/get/{product}?{kind}provider=tradestation&{words}", timeout=timeout)


def last_close(cls, symbol):
    st, body = data("bars", cls, f"symbols={cls}:{q(symbol)}&timeframe=D&from={NOW - 14 * 86400}&to={NOW}", 300)
    closes = body.column("close") if isinstance(body, Arrow) else []
    return float(closes[-1]) if st == 200 and closes else None


def last_of(cls, symbol):
    """The contract's last trade, else its bid: what 0.7x is set off."""
    st, body = data("quotes", cls, f"symbols={cls}:{q(symbol)}")
    row = qrow(body)
    px = row.get("last") or row.get("bid")
    return float(px) if px is not None else None


def snap(px, tick):
    return max(tick, math.floor(round(px / tick, 6)) * tick)


def pick_expiry(expiries):
    """The nearest listed expiry at or past 30 days out, else the farthest listed."""
    listed = sorted((e["dte"], e["expiry"]) for e in expiries if e.get("expiry") and e.get("dte") is not None)
    return ([e for e in listed if e[0] >= 30] or listed[-1:] or [(None, None)])[0][1]


def spy_call():
    """A SPY call, the nearest expiry 30 days out, the strike nearest SPY's last."""
    under = last_of("equity", "SPY") or last_close("equity", "SPY")
    st, frame = data("chains", "option", "symbols=equity:SPY&root=SPY&dte_to=90&strikes=1")
    expiries = (frame.meta.get("expiries") or {}).get("equity:SPY", []) if isinstance(frame, Arrow) else []
    expiry = pick_expiry(expiries)
    if not under or not expiry:
        print(f"no SPY last ({under}) or listed expiry ({st}: {show(frame, 300)})"); sys.exit(1)
    st, chain = data("chains", "option", f"symbols=equity:SPY&root=SPY&expiry={expiry}&right=call&strikes=5")
    strikes = [float(r["strike"]) for r in (chain.rows if isinstance(chain, Arrow) else [])]
    if not strikes:
        print(f"no SPY strikes on {expiry} ({st}: {show(chain, 300)})"); sys.exit(1)
    strike = min(strikes, key=lambda k: abs(k - under))
    y, m, d = expiry.split("-")
    occ = f"SPY{y[2:]}{m}{d}C{round(strike * 1000):08d}"
    return {"cls": "option", "symbol": occ, "names": (occ, f"SPY {y[2:]}{m}{d}C{strike:g}"), "tick": 0.01,
            "instrument": {"Option": {"root": "SPY", "expiry": expiry, "strike": f"{strike:g}", "right": "Call"}},
            "expiries": expiries, "chain": chain, "under": under}


def nq_call():
    """An NQ future-option call on NQ's front, the strike nearest the future's last."""
    future = front("NQ")
    under = last_of("future", future) or last_close("future", future)
    st, chain = data("chains", "future_option", f"symbols=future:{future}")
    calls = [r for r in (chain.rows if isinstance(chain, Arrow) else []) if r["right"] == "call"]
    if not under or not calls:
        print(f"no {future} last ({under}) or call ({st}: {show(chain, 300)})"); sys.exit(1)
    pick = min(calls, key=lambda r: abs(float(r["strike"]) - under))
    return {"cls": "future_option", "symbol": pick["contract"], "names": (pick["contract"],), "tick": 0.25,
            "instrument": {"FutureOption": {"contract": pick["contract"]}}, "chain": chain, "under": under,
            "point": float(pick["multiplier"] or 0),
            # The kernel routes none: TradeStation's order API refuses future options
            # (plugins/tradestation/README.md ## Orders).
            "refused": "does not trade future_option"}


def spxw_call():
    """An SPXW call, the nearest listed expiry, the strike nearest SPX's last."""
    under = last_of("index", "SPX")
    st, frame = data("chains", "option", "symbols=index:SPX&root=SPXW&dte_to=7&strikes=1")
    expiries = (frame.meta.get("expiries") or {}).get("index:$SPX", []) if isinstance(frame, Arrow) else []
    listed = sorted((e["dte"], e["expiry"]) for e in expiries if e.get("expiry") and e.get("dte") is not None)
    expiry = listed[0][1] if listed else None
    if not under or not expiry:
        print(f"no SPX last ({under}) or listed SPXW expiry ({st}: {show(frame, 300)})"); sys.exit(1)
    st, chain = data("chains", "option", f"symbols=index:SPX&root=SPXW&expiry={expiry}&right=call&strikes=5")
    strikes = [float(r["strike"]) for r in (chain.rows if isinstance(chain, Arrow) else [])]
    if not strikes:
        print(f"no SPXW strikes on {expiry} ({st}: {show(chain, 300)})"); sys.exit(1)
    strike = min(strikes, key=lambda k: abs(k - under))
    y, m, d = expiry.split("-")
    occ = f"SPXW{y[2:]}{m}{d}C{round(strike * 1000):08d}"
    # Ticks 0.05 under 3, 0.10 from 3 (plugins/tradestation/README.md, SPXW vertical).
    return {"cls": "option", "symbol": occ, "names": (occ, f"SPXW {y[2:]}{m}{d}C{strike:g}"), "tick": 0.05,
            "instrument": {"Option": {"root": "SPXW", "expiry": expiry, "strike": f"{strike:g}", "right": "Call"}},
            "under": under}


def future_of(contract):
    """`ESZ26` (or `ESZ6`, this decade's, the next once past) as the kernel's `Future`."""
    root, code, yy = re.fullmatch(r"([A-Z0-9]{1,3})([FGHJKMNQUVXZ])(\d{1,2})", contract).groups()
    this = date.today().year
    year = 2000 + int(yy) if len(yy) == 2 else this - this % 10 + int(yy)
    return {"Future": {"root": root, "year": year + (10 if year < this else 0), "month": "FGHJKMNQUVXZ".index(code) + 1}}


def mnq():
    c = front("MNQ")
    return {"cls": "future", "symbol": c, "names": (c,), "tick": 0.25, "instrument": future_of(c)}


def human_exit(row):
    """An order row Exit(human) placed: `intent.source` is `{"Exit": "Human"}`; a unit source reads as a bare
    string (`"Human"`), never an exit."""
    source = (row.get("intent") or {}).get("source")
    return isinstance(source, dict) and str(source.get("Exit", "")).lower() == "human"


def kind(inst, side, entry):
    return {"Order": {"instrument": inst["instrument"], "side": side, "qty": "1", "tif": "Day", "entry": entry}}


def ref_of(inst, last):
    """`ref_price`: a future's last, a future option's dollars per contract, an option's the kernel's own."""
    if inst["cls"] == "future": return f"{last:.2f}"
    if inst["cls"] == "future_option": return f"{last * inst['point']:.2f}"
    return None


def place(acct, inst, k, name, last):
    """Place `k`: (status, body, the new row's intent id once listed, else None, the `failed` frame on the
    row's orders when the order was refused before a row was written, else None)."""
    before = all_ids(acct)
    conn = wslive.open(port, token())
    try:
        st, body = post(f"/verb/trading/orders/{inst['cls']}/place", {
            "kind": k, "account": acct, "live": False, "ref_price": ref_of(inst, last)})
        new = frame = None
        deadline = time.time() + 30
        while st == 202 and time.time() < deadline and not new and not frame:
            new = next((i for i in all_ids(acct) - before if i), None)
            frame = next((json.dumps({k: v for k, v in header.items() if k not in ("type", "seq")})
                          for header in wslive.changes(conn, 1)
                          if header.get("type") == "failed" and f"trading/{acct}/orders" in (header.get("path") or "")),
                         None)
        return st, body, new, frame
    finally:
        conn.close()


CLOSED_ROUTES = "all routes are closed"  # SIM's refusal of a Day order outside its hours, a `failed` frame with no row


def refused_as_expected(inst, body, row, frame):
    """The known refusal of `inst`, or SIM's closed-market one while its market is closed, recorded rather than
    failed: True when it is the words read."""
    words = " ".join(str(w) for w in (body, row.get("why"), row.get("answer"), frame) if w)
    closed = globex_closed() if inst.get("cls", "").startswith("future") else market_closed()
    if (inst.get("refused") and inst["refused"] in words) or (closed and CLOSED_ROUTES in words):
        print(f"    RECORD · {inst['symbol']} refused as expected: {words[:300]}")
        return True
    return False


def state_of(acct, intent_id, states, secs=30):
    wait_for(lambda: (order_row(acct, intent_id) or {}).get("state") in states, secs)
    return order_row(acct, intent_id) or {}


def close(acct, symbol):
    st, body = post(f"/verb/trading/{acct}/positions/{q(symbol)}/close", {"live": False})
    flat = wait_for(lambda: not positions(acct).get(symbol), 60)
    step(f"close {symbol}", f"close {st} {body}", f"positions {positions(acct)}")
    check(bool(flat), f"{symbol} reads flat")


def unwind(acct, inst, item, armed, symbol, bought):
    """A stop phase's cleanup: its plan disarmed and discarded, a position it bought (`symbol`, found when
    unknown) closed."""
    P = f"/verb/trading/{acct}"
    if armed and item: post(f"{P}/plans/disarm", {"symbol": item})
    if item: post(f"{P}/plans/discard", {"symbol": item})
    if bought and not symbol: symbol = wait_for(lambda: held(acct, inst["names"])[0], 30)
    if symbol and positions(acct).get(symbol): close(acct, symbol)


def buy_market(acct, inst):
    """A Market Buy qty 1 read Filled: (intent id, filled, refused as expected)."""
    last = last_of(inst["cls"], inst["symbol"]) or last_close(inst["cls"], inst["symbol"])
    st, body, new, frame = place(acct, inst, kind(inst, "Buy", "Market"), "Market Buy 1", last)
    row = state_of(acct, new, ("Filled", "Rejected", "Canceled"), 60) if new else {}
    step(f"{inst['symbol']} Market Buy 1", f"place {st} {body}", f"row {json.dumps(row)[:500]}", f"failed {frame}")
    if refused_as_expected(inst, body, row, frame):
        return new, False, True
    check(row.get("state") == "Filled", f"the market buy reads Filled ({row.get('why') or row.get('answer') or frame})")
    return new, row.get("state") == "Filled", False


def cancel_working(acct):
    for o in orders(acct):
        if o.get("state") in WORKING:
            print("    cancel", o["intent_id"], *post(f"/verb/trading/{acct}/orders/{o['intent_id']}/cancel"))
    return wait_for(lambda: not [o for o in orders(acct) if o.get("state") in WORKING], 30)


def order_phase(acct, inst):
    last = last_of(inst["cls"], inst["symbol"]) or last_close(inst["cls"], inst["symbol"])
    if not last:
        print(f"no last for {inst['symbol']}: nothing was placed."); sys.exit(1)
    limit, tick = snap(last * 0.7, inst["tick"]), inst["tick"]
    name = f"Buy Limit {limit:.2f} (0.7x {last:.2f}) Day"
    try:
        st, body, new, frame = place(acct, inst, kind(inst, "Buy", {"Limit": f"{limit:.2f}"}), name, last)
        row = state_of(acct, new, ("Acked", "Rejected", "Canceled")) if new else {}
        step(f"{inst['symbol']} {name} on {acct}", f"place {st} {body}", f"row {json.dumps(row)[:500]}",
             f"failed {frame}")
        if refused_as_expected(inst, body, row, frame):
            return
        check(st == 202 and bool(new), f"the limit is routed to {acct}")
        check(row.get("state") == "Acked", f"the limit reads Working (read {row.get('state')}: "
                                           f"{row.get('why') or row.get('answer')})")
        if row.get("state") == "Acked":
            to = limit + tick
            rst, rbody = post(f"/verb/trading/{acct}/orders/{new}/reprice", {"price": f"{to:.2f}", "live": False})
            moved = wait_for(lambda: abs(float((order_row(acct, new) or {}).get("limit_now") or 0) - to) < 1e-9, 30)
            step(f"reprice to {to:.2f}", f"reprice {rst} {rbody}", f"row {json.dumps(order_row(acct, new))[:500]}")
            check(bool(moved), "the limit reprices in place")
            cst, cbody = post(f"/verb/trading/{acct}/orders/{new}/cancel")
            row = state_of(acct, new, ("Canceled",))
            step("cancel the limit", f"cancel {cst} {cbody}", f"row {json.dumps(row)[:500]}")
            check(row.get("state") == "Canceled", "the limit reads Canceled")
        if not market_on:
            print("\n    SKIP · the fill: WALK_MARKET unset")
            return
        _, filled, _ = buy_market(acct, inst)
        if filled:
            symbol, _ = wait_for(lambda: held(acct, inst["names"])[0] and held(acct, inst["names"]), 30) or (None, 0)
            check(bool(symbol), f"the book holds {inst['symbol']}")
            if symbol: close(acct, symbol)
    finally:
        cancel_working(acct)


def fop_phase(acct, inst):
    """Each order on `inst` refused 409 `no_route` before a row is written: TradeStation's order API refuses
    future options."""
    last = last_of(inst["cls"], inst["symbol"]) or last_close(inst["cls"], inst["symbol"])
    if not last:
        print(f"no last for {inst['symbol']}: nothing was placed."); sys.exit(1)
    limit = snap(last * 0.7, inst["tick"])
    asks = [(f"Buy Limit {limit:.2f} (0.7x {last:.2f}) Day", {"Limit": f"{limit:.2f}"})]
    asks += [("Market Buy 1", "Market")] if market_on else []
    for name, entry in asks:
        before = all_ids(acct)
        st, body, new, frame = place(acct, inst, kind(inst, "Buy", entry), name, last)
        step(f"{inst['symbol']} {name} on {acct}", f"place {st} {body}", f"failed {frame}")
        words = json.dumps(body)
        check(st == 409 and "no_route" in words and inst["refused"] in words,
              f"{name}: refused 409 no_route \"{inst['refused']}\"")
        check(not new and all_ids(acct) == before, f"{name}: nothing placed")


def plan_phase(acct, inst):
    P = f"/verb/trading/{acct}"
    symbol, net = held(acct, inst["names"])
    bought, item = False, None
    if not net and not market_on:
        print(f"\n    SKIP · plan on {inst['symbol']}: nothing held and WALK_MARKET unset")
        return
    try:
        if not net:
            _, bought, refused = buy_market(acct, inst)
            if refused: return
            got = wait_for(lambda: held(acct, inst["names"])[0] and held(acct, inst["names"]), 30)
            symbol, net = got or (None, 0.0)
            if not symbol:
                check(False, f"the book holds {inst['symbol']} after the fill"); return
        last = last_of(inst["cls"], inst["symbol"]) or last_close(inst["cls"], inst["symbol"])
        take, stop = snap(last * 1.3, inst["tick"]), snap(last * 0.7, inst["tick"])
        item = item_of(acct, symbol)
        post(f"{P}/plans/discard", {"symbol": item})
        st, body = post(f"{P}/plans/open", {"symbol": item, "stop": f"{stop:.2f}", "takes": [f"{take:.2f}"],
                                           "runner": False, "live": False})
        step(f"plans/open {symbol} (net {net:g}, last {last}): take {take:.2f}, stop {stop:.2f}",
             f"open {st} {json.dumps(body)[:300]}")
        check(st == 200, "the plan opens over the held contract")
        ast, abody = arm_plan(acct, item, live=False)
        if ast == 409 and isinstance(abody, dict) and abody.get("error") == "held_exits":
            print(f"    RECORD · plans/arm 409 held_exits {abody.get('legs')}: the row holds no venue pair; armed held")
            ast, abody = arm_plan(acct, item, live=False, held=True)
        legs = lambda: (get(f"/read/trading/{acct}/plans/{q(item)}")[1] or {}).get("legs") or []
        working = wait_for(lambda: (lambda ls: ls if ls and all(l.get("state") == "WORKING" for l in ls) else None)(legs()), 30)
        step("plans/arm", f"arm {ast} {json.dumps(abody)[:300]}",
             f"legs {json.dumps([(l.get('label'), l.get('price'), l.get('qty'), l.get('state')) for l in legs()])}")
        check(ast == 202 and bool(working), "the plan arms and its legs read WORKING")
        dst, dbody = post(f"{P}/plans/disarm", {"symbol": item})
        idle = wait_for(lambda: not [o for o in orders(acct) if o.get("state") in WORKING], 30)
        step("plans/disarm", f"disarm {dst} {json.dumps(dbody)[:300]}",
             f"working {[o.get('intent_id') for o in orders(acct) if o.get('state') in WORKING]}")
        check(dst == 202 and bool(idle), "disarmed: no order works")
    finally:
        cancel_working(acct)
        if item: post(f"{P}/plans/discard", {"symbol": item})
        if bought and symbol and positions(acct).get(symbol): close(acct, symbol)


def spx_stop_phase():
    if not market_on or market_closed():
        print("\n    SKIP · spx_stop: needs WALK_MARKET=1 and 09:30-16:00 ET on a weekday")
        return
    acct = row_of("margin")
    P, R = f"/verb/trading/{acct}", f"/read/trading/{acct}"
    spx = last_of("index", "SPX")
    step("SPX last", f"RECORD · index:SPX last {spx}")
    check(bool(spx), "SPX reads a last")
    if not spx: return
    inst = spxw_call()
    symbol, bought, item, armed = None, False, None, False
    plan = lambda: get(f"{R}/plans/{q(item)}")
    legs = lambda: (plan()[1] or {}).get("legs") or [] if plan()[0] == 200 else []
    sl1 = lambda: next((l for l in legs() if l.get("label") == "SL1"), None)
    exits_row = lambda: next((r for r in (get("/read/trading/exits")[1] or {}).get("rows") or []
                              if r.get("symbol") in inst["names"] or r.get("symbol") == symbol), None)
    arm = lambda: arm_plan(acct, item, live=False, held=True)
    try:
        since = int(time.time())
        _, bought, refused = buy_market(acct, inst)
        if refused or not bought: return
        got = wait_for(lambda: held(acct, inst["names"])[0] and held(acct, inst["names"]), 30)
        symbol, net = got or (None, 0.0)
        step(f"{inst['symbol']} held", f"positions {positions(acct)}")
        check(net == 1, f"the book holds +1 {inst['symbol']}")
        if not symbol: return
        item = item_of(acct, symbol)

        st, body = post(f"{P}/plans/open", {"symbol": item, "stop": {"on": item, "le": "0.05"}, "live": False})
        ast, abody = arm()
        armed = ast == 202
        own = leg_feed(wait_for(lambda: (lambda r: r if leg_feed(r).get("state") == "live" else None)(exits_row()), 10))
        step("a tick stop on the contract's own prints", f"open {st} {show(body, 300)}",
             f"arm {ast} {show(abody, 300)}", f"feed {own}")
        check(st == 200 and armed, "the arm is 202")
        check(own.get("product") == "quotes" and own.get("provider") == "tradestation",
              "judged on its quotes stream from tradestation")
        if armed: post(f"{P}/plans/disarm", {"symbol": item})
        armed = False
        post(f"{P}/plans/discard", {"symbol": item})

        spx = last_of("index", "SPX") or spx
        past = snap(spx + 5, 0.01)
        st, body = post(f"{P}/plans/open", {"symbol": item, "stop": {"on": "index:SPX", "le": f"{past:.2f}"}, "live": False})
        ast, abody = arm()
        step(f"trip-at-once trap: le {past:.2f} over SPX {spx}", f"open {st} {show(body, 300)}", f"arm {ast} {show(abody, 300)}")
        check(st == 200 and ast == 409 and isinstance(abody, dict) and abody.get("error") == "declined"
              and "already past" in (abody.get("reason") or ""), "the arm is 409 declined, already past")
        check(exits_row() is None, "no exits row for the contract")
        post(f"{P}/plans/discard", {"symbol": item})

        spx = last_of("index", "SPX") or spx
        level = snap(spx - 0.5, 0.01)
        st, body = post(f"{P}/plans/open", {"symbol": item, "stop": {"on": "index:SPX", "le": f"{level:.2f}"}, "live": False})
        leg = sl1()
        step(f"plans/open le {level:.2f} on index:SPX", f"open {st} {show(body, 300)}", f"SL1 {show(leg, 300)}")
        check(st == 200 and bool(leg) and bool(leg.get("on")), "one SL1 carrying on")
        ast, abody = arm()
        armed = ast == 202
        row = wait_for(lambda: (lambda r: r if leg_feed(r).get("state") == "live" else None)(exits_row()), 10)
        feed = leg_feed(row)
        fresh = feed.get("last_utc") is not None and abs(time.time() - float(feed["last_utc"])) <= 5
        step("plans/arm held", f"arm {ast} {show(abody, 300)}", f"exits row {show(row, 600)}",
             f"RECORD · provider {feed.get('provider')}")
        check(armed, "the arm is 202")
        check(bool(row) and row.get("feed") is None and fresh, "the exits row: no bar feed, its stream live and fresh")
        if not armed: return

        leg_id = (sl1() or {}).get("id")
        too_far = snap((last_of("index", "SPX") or spx) + 5, 0.01)
        conn = wslive.open(port, token())
        try:
            rst, rbody = post(f"{P}/orders/{leg_id}/reprice", {"price": f"{too_far:.2f}", "live": False})
            frame = next((h for h in wslive.changes(conn, 10) if h.get("type") == "failed"
                          and (h.get("path") or "").endswith("/legs/SL1")), None)
        finally:
            conn.close()
        kept = (sl1() or {}).get("price")
        step(f"move trap: SL1 to {too_far:.2f}", f"reprice {rst} {show(rbody, 300)}", f"frame {frame}", f"SL1 price {kept}")
        check(bool(frame) and "already past" in json.dumps(frame), "the move is framed failed, already past")
        check(kept is not None and abs(float(kept) - level) < 0.005, "the level unchanged")

        exits_of = lambda: [o for o in (get(f"{R}/orders?limit=50")[1] or {}).get("rows") or []
                            if ((o.get("intent") or {}).get("kind") or {}).get("Order", {}).get("instrument") == inst["instrument"]
                            and human_exit(o) and (o.get("at_utc") or 0) >= since]
        deadline, moved_at, last_utc = time.time() + 15 * 60, time.time(), feed.get("last_utc")
        while time.time() < deadline and not exits_of():
            last_utc = leg_feed(exits_row()).get("last_utc") or last_utc
            if time.time() - moved_at >= 60:
                moved_at = time.time()
                now = last_of("index", "SPX")
                if sl1() and now and now - level > 3:
                    level = snap(now - 0.5, 0.01)
                    rst, _ = post(f"{P}/orders/{(sl1() or {}).get('id')}/reprice", {"price": f"{level:.2f}", "live": False})
                    follows = wait_for(lambda: abs(float((sl1() or {}).get("price") or 0) - level) < 0.005, 10)
                    print(f"    moved SL1 to {level:.2f} (SPX {now}): {rst}")
                    check(bool(follows), f"SL1 follows to {level:.2f}")
            time.sleep(1)
        sent = exits_of()
        step("the trip", f"exits {show(sent, 600)}")
        check(len(sent) == 1, "exactly one Exit(human) order on the contract")
        if not sent: return
        armed = False
        close_id = sent[0].get("intent_id")
        row = state_of(acct, close_id, ("Filled", "Rejected", "Canceled"), 60)
        kind_ = next(iter(((row.get("intent") or {}).get("kind") or {}).values()), {})
        flat = wait_for(lambda: not positions(acct).get(symbol), 10)
        gone = wait_for(lambda: exits_row() is None and plan()[0] == 404, 10)
        step("the close", f"row {show(row, 600)}",
             f"RECORD · level {level:.2f}, SPX last_utc {last_utc}, close created {row.get('at_utc')}")
        check(kind_.get("side") == "Sell" and str(kind_.get("qty")) in ("1", "1.0"), "a Sell 1")
        check(row.get("state") == "Filled", "Filled within 60 s")
        check(bool(flat), "the contract reads flat")
        check(bool(gone), "the exits row and the plan are gone")
    finally:
        unwind(acct, inst, item, armed, symbol, bought)


def own_stop_phase(acct, inst):
    """`inst` bought at market on `acct`, a stop on its own prints ARM_TICKS ticks under its last on its tick grid,
    armed held and moved up to one tick under the last until a print trades through it: exactly one Sell 1
    Exit(human), Filled. It is an `on` stop naming its own item, which is never seated at the venue: both rows rest
    a plain one there."""
    P, R = f"/verb/trading/{acct}", f"/read/trading/{acct}"
    symbol, bought, item, armed = None, False, None, False
    plan = lambda: get(f"{R}/plans/{q(item)}")
    sl1 = lambda: next((l for l in ((plan()[1] or {}).get("legs") or [] if plan()[0] == 200 else [])
                        if l.get("label") == "SL1"), None)
    exits_row = lambda: next((r for r in (get("/read/trading/exits")[1] or {}).get("rows") or [] if r.get("symbol") == symbol), None)
    tick = Decimal(str(inst["tick"]))
    under = lambda px, n=1: ((Decimal(str(px)) - n * tick) / tick).to_integral_value(ROUND_FLOOR) * tick
    want = {"product": "trades", "provider": "tradestation"} if inst["cls"] == "future" else {"product": "quotes"}
    try:
        since = int(time.time())
        _, bought, refused = buy_market(acct, inst)
        if refused or not bought: return
        got = wait_for(lambda: held(acct, inst["names"])[0] and held(acct, inst["names"]), 30)
        symbol, net = got or (None, 0.0)
        check(net == 1, f"the book holds +1 {inst['symbol']}")
        if not symbol: return
        item = item_of(acct, symbol)
        last = last_of(inst["cls"], inst["symbol"])
        check(bool(last), f"{inst['symbol']} reads a last")
        if not last: return
        for tries in range(3):
            if tries:
                post(f"{P}/plans/discard", {"symbol": item})
                last = last_of(inst["cls"], inst["symbol"]) or last
            level = under(last, ARM_TICKS)
            stop = {"on": item, "le": f"{level}", "judge": "tick"}
            st, body = post(f"{P}/plans/open", {"symbol": item, "stop": stop, "live": False})
            ast, abody = arm_plan(acct, item, live=False, held=True)
            if not (ast == 409 and isinstance(abody, dict) and abody.get("error") == "declined"): break
            print(f"    arm declined at {level} under {inst['symbol']} {last}: {show(abody, 300)}")
        armed = ast == 202
        exits_of = lambda: [o for o in (get(f"{R}/orders?limit=50")[1] or {}).get("rows") or []
                            if ((o.get("intent") or {}).get("kind") or {}).get("Order", {}).get("instrument") == inst["instrument"]
                            and human_exit(o) and (o.get("at_utc") or 0) >= since]
        # Kept from the poll that saw it live: a trip in the next second takes the row away.
        row = wait_for(lambda: (lambda r: r if leg_feed(r).get("state") == "live" else None)(exits_row()), 10) or exits_row()
        feed = leg_feed(row)
        tripped = not row and bool(exits_of())
        step(f"plans/open SL1 {level} under {inst['symbol']} {last}", f"open {st} {show(body, 300)}",
             f"arm {ast} {show(abody, 300)}", f"exits row {show(row, 600)}")
        check(st == 200 and armed, "the plan opens and arms held")
        held_ = bool(row) and bool(((row.get("owners") or [{}])[0].get("legs")))
        check(held_ or tripped, "Taji holds SL1: the exits row holds the leg" if held_
              else "Taji held SL1: its Exit(human) was placed before the exits row was read" if tripped
              else "SL1 is not held by Taji: no exits row holds it")
        if not armed or not (held_ or tripped): return
        if held_:
            check(feed.get("state") == "live" and all(feed.get(k) == v for k, v in want.items()),
                  f"its own stream is live: {', '.join(f'{k} {v}' for k, v in want.items())}")
        deadline, moved_at, last_utc = time.time() + 15 * 60, time.time(), None
        while time.time() < deadline and not exits_of():
            last_utc = leg_feed(exits_row()).get("last_utc") or last_utc
            if time.time() - moved_at >= 30:
                moved_at = time.time()
                now = last_of(inst["cls"], inst["symbol"])
                if sl1() and now and under(now) > level:
                    rst, rbody = post(f"{P}/orders/{(sl1() or {}).get('id')}/reprice", {"price": f"{under(now)}", "live": False})
                    print(f"    moved SL1 to {under(now)} ({inst['symbol']} {now}): {rst} {show(rbody, 200) if rst >= 300 else ''}")
                    if rst < 300: level = under(now)
            time.sleep(1)
        sent = exits_of()
        step("the trip", f"exits {show(sent, 600)}")
        check(len(sent) == 1, f"exactly one Exit(human) order on {inst['symbol']}")
        if not sent: return
        armed = False
        row = state_of(acct, sent[0].get("intent_id"), ("Filled", "Rejected", "Canceled"), 60)
        kind_ = next(iter(((row.get("intent") or {}).get("kind") or {}).values()), {})
        flat = wait_for(lambda: not positions(acct).get(symbol), 10)
        gone = wait_for(lambda: exits_row() is None and plan()[0] == 404, 10)
        created = row.get("created_utc") or row.get("created")
        step("the close", f"row {show(row, 600)}",
             f"RECORD · level {level}, last print {last_utc}, close created {created}; update→submit ms in the "
             "kernel log (`exits: … submitted <n> ms after the update arrived`)")
        check(kind_.get("side") == "Sell" and str(kind_.get("qty")) in ("1", "1.0"), "a Sell 1")
        check(row.get("state") == "Filled", "Filled within 60 s")
        check(bool(flat), f"{inst['symbol']} reads flat")
        check(bool(gone), "the exits row and the plan are gone")
    finally:
        unwind(acct, inst, item, armed, symbol, bought)


def leg_feed(row):
    """The stream the exits row's first leg is judged on."""
    return (((row or {}).get("owners") or [{}])[0].get("legs") or [{}])[0].get("feed") or {}


def globex_closed():
    et = datetime.now(ZoneInfo("America/New_York"))
    t, day = et.hour * 60 + et.minute, et.weekday()
    return day == 5 or (day == 4 and t >= 17 * 60) or (day == 6 and t < 18 * 60) or 17 * 60 <= t < 18 * 60


def market_closed():
    et = datetime.now(ZoneInfo("America/New_York"))
    return et.weekday() >= 5 or not (9 * 60 + 30 <= et.hour * 60 + et.minute < 16 * 60)


def spread_stop_phase(acct):
    """A SPY call vertical bought at its natural, one exit tranche stopped one net tick under the net mid: the
    first leg quote moving the mid through it places exactly one reversed spread, Exit(human), Filled."""
    P, R = f"/verb/trading/{acct}", f"/read/trading/{acct}"
    opt = spy_call()
    o = opt["instrument"]["Option"]
    above = sorted(k for k in (float(r["strike"]) for r in opt["chain"].rows) if k > float(o["strike"]))
    if not above:
        print(f"no strike above {o['strike']} on {o['expiry']}: nothing was placed."); sys.exit(1)
    y, m, d = o["expiry"].split("-")
    short = f"SPY{y[2:]}{m}{d}C{round(above[0] * 1000):08d}"
    # Each leg as either spelling the book may use.
    names = (opt["names"], (short, f"SPY {y[2:]}{m}{d}C{above[0]:g}"))
    quote = lambda sym: qrow(data("quotes", "option", f"symbols=option:{q(sym)}")[1])
    long_q, short_q = quote(opt["symbol"]), quote(short)
    if not all(x.get(k) for x in (long_q, short_q) for k in ("bid", "ask")):
        print(f"no two-sided quote on both legs ({long_q}, {short_q}): nothing was placed."); sys.exit(1)
    natural = float(long_q["ask"]) - float(short_q["bid"])
    mid = (float(long_q["bid"]) + float(long_q["ask"]) - float(short_q["bid"]) - float(short_q["ask"])) / 2
    stop = round(mid - 0.01, 2)
    leg = lambda strike, side: {"instrument": f"option:SPY{y[2:]}{m}{d}C{round(strike * 1000):08d}", "side": side, "ratio": 1}
    legs = [leg(float(o["strike"]), "Buy"), leg(above[0], "Sell")]
    k = {"Spread": {"legs": legs, "qty": "1", "net": {"Debit": f"{natural:.2f}"}, "tif": "Day",
                    "exits": [{"qty": "1", "stop": {"price": f"{stop:.2f}"}}]}}
    name = f"{opt['symbol']}/{short} call vertical Debit {natural:.2f} (natural), stop {stop:.2f} (mid {mid:.3f})"
    closes = lambda: [r for r in (get(f"{R}/orders?limit=50")[1] or {}).get("rows") or []
                      if "Spread" in ((r.get("intent") or {}).get("kind") or {}) and human_exit(r)]
    try:
        st, body, new, frame = place(acct, opt, k, name, None)
        row = state_of(acct, new, ("Filled", "Rejected", "Canceled"), 60) if new else {}
        step(f"{name} on {acct}", f"place {st} {body}", f"row {show(row, 600)}", f"failed {frame}")
        check(row.get("state") == "Filled", f"the vertical reads Filled ({row.get('why') or row.get('answer') or frame})")
        if row.get("state") != "Filled": return
        check((row.get("exits") or [{}])[0].get("state") == "supervised", "its exit tranche reads supervised")
        wait_for(lambda: closes(), 15 * 60)
        sent = closes()
        tranche = ((order_row(acct, new) or {}).get("exits") or [{}])[0]
        step("the trip", f"exits {show(sent, 600)}", f"tranche {show(tranche, 400)}")
        check(len(sent) == 1, "exactly one reversed spread Exit(human)")
        if not sent: return
        close_row = state_of(acct, sent[0].get("intent_id"), ("Filled", "Rejected", "Canceled"), 60)
        flat = wait_for(lambda: not any(held(acct, n)[0] for n in names), 30)
        step("the close", f"row {show(close_row, 600)}",
             f"RECORD · stop {stop:.2f}, net judged {tranche.get('net')}, close created "
             f"{close_row.get('created_utc') or close_row.get('created')}; update→submit ms in the kernel log "
             "(`exits: spread … submitted <n> ms after the update arrived`)")
        check(close_row.get("state") == "Filled", "the reversed spread Filled within 60 s")
        check(tranche.get("state") == "sent", "the tranche reads sent")
        check(bool(flat), "both legs read flat")
    finally:
        cancel_working(acct)
        for n in names:
            symbol = held(acct, n)[0]
            if symbol: close(acct, symbol)


# Robinhood's data provider word.
RH = "robinhood-agentic"


def equity_quote(sym, provider=None):
    """(status, body, row) of a fresh `get/quotes` read of `equity:<sym>`, off `provider` where named."""
    via = f"provider={provider}&" if provider else ""
    st, body = get(f"/get/quotes?{via}refresh=true&symbols=equity:{sym}")
    return st, body, qrow(body) if st == 200 else {}


def mid_of(row):
    return (float(row["bid"]) + float(row["ask"])) / 2 if row.get("bid") and row.get("ask") else None


def rh_live(sym):
    """`live`, or why Robinhood's `sym` quotes are not: one `rows` frame carrying a bid and an ask within 5 s on
    `/ws/market`'s `quotes` stream pinned to Robinhood, else its status's or error's words."""
    sock = wslive.open(port, token(), "/ws/market")
    try:
        wslive.send(sock, json.dumps({"type": "stream", "id": "rh", "product": "quotes", "symbols": [f"equity:{sym}"],
                                      "session": "24h", "provider": RH}))
        said = "no rows in 5 s"
        for header, tail in wslive.tails(sock, 5):
            kind = header.get("type")
            if kind == "error": return f"{header.get('status')} {show(header.get('error'), 200)}"
            if kind == "status" and header.get("liveness") != "live":
                said = f"{header.get('liveness')}: {show(header.get('error'), 200)}"
            if kind == "rows" and tail:
                if any(r.get("bid") and r.get("ask") for r in Arrow(tail).rows): return "live"
                said = "rows with no bid and ask"
        return said
    finally:
        sock.close()


def equity_hours():
    et = datetime.now(ZoneInfo("America/New_York"))
    return et.weekday() < 5 and 4 * 60 <= et.hour * 60 + et.minute < 20 * 60


def cross_entry_phase():
    """An MNQ entry held by Taji on SPY's quote mid, then its stop judged on QQQ's; see the header."""
    acct, inst = row_of("futures"), mnq()
    P, R = f"/verb/trading/{acct}", f"/read/trading/{acct}"
    since = int(time.time())  # an earlier phase's exit on the same contract is not this one's
    why = {sym: rh_live(sym) for sym in ("SPY", "QQQ")}
    for sym, said in why.items(): print(f"    RECORD · robinhood {sym}: {said}")
    reason = "; ".join(f"{s} {w}" for s, w in why.items() if w != "live")
    prior = ((get("/read/link")[1].get("prefer") or {}).get("data") or {}).get("equity") or []
    mode = None
    if not reason:
        pst, pbody = post("/verb/link/prefer", {"kind": "data", "class": "equity", "value": [RH]})
        if pst == 200: mode = "robinhood"
        else: reason = f"prefer {pst} {show(pbody, 200)}"
    if not mode:
        if not equity_hours():
            print(f"\n    SKIP · cross_entry: robinhood SPY/QQQ not live overnight ({reason}); "
                  "no linked provider streams overnight equities")
            return
        mode = "fallback"
        print(f"    RECORD · robinhood not live ({reason}); judged on the hub's ranking")
    provider = RH if mode == "robinhood" else None
    mid = lambda sym: mid_of(equity_quote(sym, provider)[2])
    entries, symbol, item, armed = [], None, None, False
    plan = lambda: get(f"{R}/plans/{q(item)}")
    sl1 = lambda: next((l for l in ((plan()[1] or {}).get("legs") or [] if plan()[0] == 200 else [])
                        if l.get("label") == "SL1"), None)
    exits_rows = lambda: (get("/read/trading/exits")[1] or {}).get("rows") or []
    exits_row = lambda: next((r for r in exits_rows() if r.get("symbol") == symbol), None)
    activation = lambda id_: next(((r, a) for r in exits_rows() for a in r.get("activations") or []
                                   if a.get("intent_id") == id_), (None, None))
    held_ids = lambda: {o.get("intent_id") for o in (get(f"{R}/orders?limit=50")[1] or {}).get("rows") or []
                        if o.get("state") == "held"}
    state = lambda id_: (order_row(acct, id_) or {}).get("state") if id_ else None

    def fresh(feed):
        return feed.get("last_utc") is not None and abs(time.time() - float(feed["last_utc"])) <= 5

    def entry(level):
        rule = {"symbol": "SPY", "predicate": "Gte", "price": f"{level:.2f}", "judge": {"quote": "mid"}}
        k = kind(inst, "Buy", "Market")
        k["Order"]["constraints"] = {"activate": [rule]}
        last = last_of(inst["cls"], inst["symbol"])
        return place(acct, inst, k, f"Buy 1 Market when SPY mid >= {level:.2f}", last)

    try:
        spy = mid("SPY")
        check(bool(spy), f"SPY reads a mid ({mode})")
        if not spy: return
        before = held_ids()
        st, body, new, frame = entry(spy - 0.50)
        if new and state(new) == "held": entries.append(new)
        words = f"{show(body, 300)} {frame or ''}"
        step(f"entry trap: SPY mid >= {spy - 0.50:.2f} under SPY mid {spy:.3f}", f"place {st} {words}")
        check("already past" in words, "the hold is refused, already past")
        check(not (held_ids() - before), "nothing held")

        level = round(math.ceil((mid("SPY") or spy) * 100) / 100 + HOLD_MARGIN, 2)
        st, body, new, frame = entry(level)
        if new: entries.append(new)
        row = order_row(acct, new) if new else {}
        step(f"hold: SPY mid >= {level:.2f}", f"place {st} {show(body, 300)}", f"row {show(row, 600)}",
             f"failed {frame}")
        check(row.get("state") == "held" and row.get("held_by") == "taji", "held by Taji")
        if not new or row.get("state") != "held": return
        wait_for(lambda: (activation(new)[1] or {}).get("feed", {}) and
                 (activation(new)[1]["feed"].get("state") == "live"), 10)
        on, a = activation(new)
        feed = (a or {}).get("feed") or {}
        step("the exits read", f"row {(on or {}).get('symbol')}", f"activation {show(a, 600)}",
             f"RECORD · provider {feed.get('provider')}")
        check(bool(on) and on.get("symbol") in inst["names"], f"the activation sits on {inst['symbol']}'s row")
        check(feed.get("product") == "quotes" and feed.get("state") == "live" and fresh(feed),
              "its feed: quotes, live, fresh")
        if mode == "robinhood": check(feed.get("provider") == RH, "judged on robinhood's quotes")

        deadline, moved_at, current = time.time() + 15 * 60, time.time(), new
        fired = lambda: next((i for i in entries if state(i) not in ("held", "cancelled")), None)
        while time.time() < deadline and not fired():
            if time.time() - moved_at >= 60:
                moved_at = time.time()
                now = mid("SPY")
                if now and current and state(current) == "held" and level - now > 0.02:
                    post(f"{P}/orders/{current}/cancel")
                    if not wait_for(lambda: state(current) == "cancelled", 10):
                        print(f"    {current} reads {state(current)} after its cancel: not placed again")
                        moved_at = float("inf")
                        continue
                    current = None
                if now and current is None:
                    level = now + 0.02
                    _, body, current, frame = entry(level)
                    # Kept whatever it reads: a hold that fired before this read is the fill.
                    if current: entries.append(current)
                    print(f"    re-placed at {level:.2f} (SPY mid {now:.3f}): {current or show(body, 200)} {frame or ''}")
            time.sleep(1)
        filled = [i for i in entries if state_of(acct, i, ("Filled", "cancelled"), 60).get("state") == "Filled"]
        ends = {i: state(i) for i in entries}
        sent = order_row(acct, filled[0]) if filled else {}
        kind_ = next(iter(((sent.get("intent") or {}).get("kind") or {}).values()), {})
        step("the fire", f"entries {ends}", f"RECORD · level {level:.2f}, SPY mid {mid('SPY')}, "
             f"sent {sent.get('created_utc') or sent.get('created')}; the send's kernel log line, if any")
        check(len(filled) == 1 and all(s == "cancelled" for i, s in ends.items() if i not in filled),
              "exactly one entry Filled, every other cancelled")
        check(kind_.get("side") == "Buy" and str(kind_.get("qty")) in ("1", "1.0"), "a Buy 1")
        got = wait_for(lambda: held(acct, inst["names"])[0] and held(acct, inst["names"]), 30)
        symbol, net = got or (None, 0.0)
        check(net == 1, f"the book holds +1 {inst['symbol']}")
        check(activation(new)[1] is None and activation(current)[1] is None, "no activation in the exits read")
        if not symbol: return
        item = item_of(acct, symbol)

        qqq = mid("QQQ")
        check(bool(qqq), "QQQ reads a mid")
        if not qqq: return
        stop = lambda le: {"on": "equity:QQQ", "le": f"{le:.2f}", "judge": {"quote": "mid"}}
        st, body = post(f"{P}/plans/open", {"symbol": item, "stop": stop(qqq + 0.50), "live": False})
        ast, abody = arm_plan(acct, item, live=False, held=True)
        step(f"exit trap: le {qqq + 0.50:.2f} over QQQ mid {qqq:.3f}", f"open {st} {show(body, 300)}",
             f"arm {ast} {show(abody, 300)}")
        check(ast == 409 and isinstance(abody, dict) and abody.get("error") == "declined"
              and "already past" in (abody.get("reason") or ""), "the arm is 409 declined, already past")
        post(f"{P}/plans/discard", {"symbol": item})

        for tries in range(3):
            if tries: post(f"{P}/plans/discard", {"symbol": item})
            qqq = mid("QQQ") or qqq
            level = round(math.floor(qqq * 100) / 100 - CROSS_MARGIN, 2)
            st, body = post(f"{P}/plans/open", {"symbol": item, "stop": stop(level), "live": False})
            ast, abody = arm_plan(acct, item, live=False, held=True)
            if not (ast == 409 and isinstance(abody, dict) and abody.get("error") == "declined"): break
            print(f"    arm declined at {level:.2f} under QQQ mid {qqq:.3f}: {show(abody, 300)}")
        armed = ast == 202
        wait_for(lambda: leg_feed(exits_row()).get("state") == "live", 10)
        feed = leg_feed(exits_row())
        step(f"plans/open le {level:.2f} under QQQ mid {qqq:.3f}, armed held", f"open {st} {show(body, 300)}",
             f"arm {ast} {show(abody, 300)}", f"feed {feed}")
        check(armed, "the arm is 202")
        check(feed.get("product") == "quotes" and feed.get("state") == "live" and fresh(feed),
              "its feed: quotes, live, fresh")
        if mode == "robinhood": check(feed.get("provider") == RH, "judged on robinhood's quotes")
        else: print(f"    RECORD · provider {feed.get('provider')}")
        if not armed: return

        exits_of = lambda: [o for o in (get(f"{R}/orders?limit=50")[1] or {}).get("rows") or []
                            if ((o.get("intent") or {}).get("kind") or {}).get("Order", {}).get("instrument") == inst["instrument"]
                            and human_exit(o) and (o.get("at_utc") or 0) >= since]
        deadline, moved_at = time.time() + 15 * 60, time.time()
        while time.time() < deadline and not exits_of():
            if time.time() - moved_at >= 60:
                moved_at = time.time()
                now = mid("QQQ")
                if sl1() and now and now - level > 0.10:
                    level = now - 0.02
                    rst, _ = post(f"{P}/orders/{(sl1() or {}).get('id')}/reprice", {"price": f"{level:.2f}", "live": False})
                    print(f"    moved SL1 to {level:.2f} (QQQ mid {now:.3f}): {rst}")
            time.sleep(1)
        sent = exits_of()
        step("the trip", f"exits {show(sent, 600)}")
        check(len(sent) == 1, f"exactly one Exit(human) order on {inst['symbol']}")
        if not sent: return
        armed = False
        row = state_of(acct, sent[0].get("intent_id"), ("Filled", "Rejected", "Canceled"), 60)
        kind_ = next(iter(((row.get("intent") or {}).get("kind") or {}).values()), {})
        flat = wait_for(lambda: not positions(acct).get(symbol), 10)
        gone = wait_for(lambda: exits_row() is None and plan()[0] == 404, 10)
        step("the close", f"row {show(row, 600)}", f"RECORD · level {level:.2f}, QQQ mid {mid('QQQ')}")
        check(kind_.get("side") == "Sell" and str(kind_.get("qty")) in ("1", "1.0"), "a Sell 1")
        check(row.get("state") == "Filled", "Filled within 60 s")
        check(bool(flat), f"{inst['symbol']} reads flat")
        check(bool(gone), "the exits row and the plan are gone")
    finally:
        for i in entries:
            if state(i) == "held" or state(i) in WORKING: post(f"{P}/orders/{i}/cancel")
        filled = not symbol and any(state_of(acct, i, ("Filled", "cancelled", "Canceled", "Rejected"), 30).get("state")
                                    == "Filled" for i in entries)
        unwind(acct, inst, item, armed, symbol, filled)
        if mode == "robinhood": post("/verb/link/prefer", {"kind": "data", "class": "equity", "value": prior})


def vertical_phase(acct):
    opt = spy_call()
    o = opt["instrument"]["Option"]
    above = sorted(k for k in (float(r["strike"]) for r in opt["chain"].rows) if k > float(o["strike"]))
    if not above:
        print(f"no strike above {o['strike']} on {o['expiry']}: nothing was placed."); sys.exit(1)
    y, m, d = o["expiry"].split("-")
    short = f"SPY{y[2:]}{m}{d}C{round(above[0] * 1000):08d}"
    quote = lambda sym: qrow(data("quotes", "option", f"symbols=option:{q(sym)}")[1])
    natural = float((quote(opt["symbol"]).get("ask") or 0) - (quote(short).get("bid") or 0))
    debit = snap(natural * 0.1, 0.01)
    leg = lambda strike, side: {"instrument": f"option:SPY{y[2:]}{m}{d}C{round(strike * 1000):08d}", "side": side, "ratio": 1}
    legs = [leg(float(o["strike"]), "Buy"), leg(above[0], "Sell")]
    spread = lambda tif: {"Spread": {"legs": legs, "qty": "1", "net": {"Debit": f"{debit:.2f}"}, "tif": tif}}
    name = f"{opt['symbol']}/{short} call vertical Debit {debit:.2f} (0.1x natural {natural:.2f})"
    try:
        st, body, new, frame = place(acct, opt, spread("Gtc"), f"{name} Gtc", None)
        row = state_of(acct, new, ("Acked", "Rejected", "Canceled")) if new else {}
        step(f"{name} Gtc on {acct}", f"place {st} {body}", f"row {json.dumps(row)[:500]}", f"failed {frame}")
        check(row.get("state") == "Acked", f"the GTC vertical reads Working (read {row.get('state')}: "
                                           f"{row.get('why') or row.get('answer') or frame})")
        if row.get("state") == "Acked":
            cst, cbody = post(f"/verb/trading/{acct}/orders/{new}/cancel")
            row = state_of(acct, new, ("Canceled",))
            step("cancel the GTC vertical", f"cancel {cst} {cbody}", f"row {json.dumps(row)[:500]}")
            check(row.get("state") == "Canceled", "the GTC vertical reads Canceled")
        if not market_closed():
            print("\n    SKIP · DAY's closed-market refusal: the market is open")
            return
        st, body, new, frame = place(acct, opt, spread("Day"), f"{name} Day", None)
        row = state_of(acct, new, ("Acked", "Rejected", "Canceled")) if new else {}
        step(f"{name} Day on {acct}, market closed", f"place {st} {body}", f"row {json.dumps(row)[:500]}",
             f"failed {frame}")
        words = " ".join(str(w) for w in (row.get("why"), row.get("answer"), frame) if w)
        check(CLOSED_ROUTES in words or (row.get("state") == "Rejected" and "when markets are closed" in words),
              f"the DAY vertical is refused with the closed-market reason ({words[:200]})")
    finally:
        cancel_working(acct)


if phase == "link":
    names = {k: f"TRADESTATION_API_{k.upper()}" for k in ("key", "secret")}
    missing = [n for n in names.values() if not os.environ.get(n)]
    if missing:
        print(f"set {', '.join(missing)}. Nothing was called."); sys.exit(2)
    secret = {k: os.environ[n] for k, n in names.items()}
    vault = get("/read/link/vault")[1].get("state")
    password = os.environ.get("GATE_VAULT_PASSWORD")
    if vault == "unsealed":
        post("/verb/link/vault/mint", {"password": password} if password else None)
    elif vault == "locked":
        post("/verb/link/vault/unlock", {"password": password or ""})
    state = get("/read/link/vault")[1].get("state")
    step("open the vault", f"was {vault}, now {state}")
    check(state == "unlocked", "the vault is unlocked")
    if os.environ.get("TRADESTATION_REFRESH_TOKEN"):
        secret["refresh_token"] = os.environ["TRADESTATION_REFRESH_TOKEN"]
    else:
        print("    the kernel opens TradeStation's sign-in in the browser; complete it there (15 minutes at most)")
    st, body = post("/verb/link/venue/oauth", {"venue": "tradestation", **secret}, timeout=930)
    venue = (get("/read/link")[1].get("venues") or {}).get("tradestation") or {}
    bound = [r for r in wslive.linked(port, token(), body) if r.get("bound")]
    step("sign in", f"status {st} error {body.get('error') if isinstance(body, dict) else body}",
         f"venues.tradestation {json.dumps(venue)}",
         f"sim rows {[(r['id'], r.get('kind')) for r in sim_rows()]}")
    check(st == 200, "venue/oauth answers 200")
    check(any(r["id"].startswith("tradestation_paper_") for r in bound), "a tradestation_paper_ row is bound")
    check({"futures", "margin"} <= {r.get("kind") for r in sim_rows()}, "SIM lists a futures and a margin row")

elif phase == "data":
    future = mnq()
    for name, words in (("bars D", f"symbols=future:{future['symbol']}&timeframe=D&from={NOW - 14 * 86400}&to={NOW}"),
                        ("quote", f"symbols=future:{future['symbol']}"), ("search", "contracts=MNQ")):
        product = {"bars D": "bars", "quote": "quotes"}.get(name, name)
        st, body = data(product, "future", words, 300)
        step(f"future {future['symbol']} {name}", f"{st} {show(body)}")
        check(st == 200 and isinstance(body, (dict, Arrow)), f"future {name}: a 200")
        if name == "search":
            check(any(r.get("symbol") == future["symbol"] for r in body.get("rows") or []), f"lists {future['symbol']}")
    opt = spy_call()
    step(f"option chain SPY: {len(opt['expiries'])} expiries; "
         f"{opt['instrument']['Option']['expiry']}: {len(opt['chain'])} strikes", f"picked {opt['symbol']}")
    check(bool(opt["chain"].rows), "the SPY chain lists strikes")
    fop = nq_call()
    step(f"future-option chain {front('NQ')}: {len(fop['chain'])} rows", f"picked {fop['symbol']}")
    check(bool(fop["chain"].rows), "the NQ chain lists rows")
    for inst in (opt, fop):
        st, body = data("quotes", inst["cls"], f"symbols={inst['cls']}:{q(inst['symbol'])}")
        step(f"{inst['cls']} {inst['symbol']} quote", f"{st} {show(body)}")
        check(st == 200 and (qrow(body).get("bid") is not None or qrow(body).get("ask") is not None),
              f"{inst['cls']} quote: a 200")
        st, body = data("bars", inst["cls"], f"symbols={inst['cls']}:{q(inst['symbol'])}&timeframe=D&from={NOW - 14 * 86400}&to={NOW}", 300)
        step(f"{inst['cls']} {inst['symbol']} bars D", f"{st} {show(body)}")
        if inst["cls"] == "future_option" and st != 200:
            print(f"    RECORD · future-option bars refused {st}: TradeStation's source reads none")
        else:
            check(st == 200 and isinstance(body, Arrow), f"{inst['cls']} bars: a 200")

elif phase == "future":
    order_phase(row_of("futures"), mnq())

elif phase == "option":
    order_phase(row_of("margin"), spy_call())

elif phase == "fop":
    fop_phase(row_of("futures"), nq_call())

elif phase == "plan":
    plan_phase(row_of("futures"), mnq())
    plan_phase(row_of("margin"), spy_call())
    plan_phase(row_of("futures"), nq_call())

elif phase == "vertical":
    vertical_phase(row_of("margin"))

elif phase == "spx_stop":
    spx_stop_phase()

elif phase == "own_stop":
    if not market_on:
        print("\n    SKIP · own_stop: needs WALK_MARKET=1")
    else:
        if globex_closed():
            print("\n    SKIP · own_stop on MNQ: Globex is closed")
        else:
            own_stop_phase(row_of("futures"), mnq())
        if market_closed():
            print("\n    SKIP · own_stop on SPXW: needs 09:30-16:00 ET on a weekday")
        else:
            own_stop_phase(row_of("margin"), spxw_call())

elif phase == "spread_stop":
    if not market_on or market_closed():
        print("\n    SKIP · spread_stop: needs WALK_MARKET=1 and 09:30-16:00 ET on a weekday")
    else:
        spread_stop_phase(row_of("margin"))

elif phase == "cross_entry":
    if not market_on or globex_closed():
        print("\n    SKIP · cross_entry: needs WALK_MARKET=1 while Globex trades")
    else:
        cross_entry_phase()

elif phase == "cleanup":
    # Only what this walk trades closes: a SIM row may hold other positions.
    WALKED = re.compile(rf"{front('MNQ')}$|SPY ?\d{{6}}[CP]|SPXW ?\d{{6}}[CP]|NQ[FGHJKMNQUVXZ]\d\d [CP]")
    for acct in [r["id"] for r in sim_rows()]:
        for plan in get(f"/read/trading/{acct}/plans")[1] or []:
            post(f"/verb/trading/{acct}/plans/disarm", {"symbol": plan["symbol"]})
        st, body = post(f"/verb/trading/{acct}/orders/cancel_all")
        idle = wait_for(lambda: not [o for o in orders(acct) if o.get("state") in WORKING], 30)
        ours = lambda: [s for s, v in positions(acct).items() if v and WALKED.match(s or "")]
        for symbol in ours():
            post(f"/verb/trading/{acct}/positions/{q(symbol)}/close", {"live": False})
        flat = wait_for(lambda: not ours(), 60)
        step(f"cleanup {acct}", f"cancel_all {st} {body}", f"positions {positions(acct)}",
             f"working {[o.get('intent_id') for o in orders(acct) if o.get('state') in WORKING]}")
        check(bool(idle) and bool(flat), f"{acct} ends flat and orderless")

print(f"\n{'FAIL' if fails else 'PASS'} · {phase}: {n} steps, {len(fails)} failed")
sys.exit(min(len(fails), 255))
