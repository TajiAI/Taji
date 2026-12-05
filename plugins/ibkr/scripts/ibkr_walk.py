#!/usr/bin/env python3
"""The IBKR walk, against the user's paper Gateway.

Usage: ibkr_walk.py <port> link|bars|data|parity|future|optdata|option|live|account|order|crypto|index|future_order|fop|cleanup.
Each phase prints numbered PASS/FAIL checkpoints and exits non-zero on a failed
check. The operator owns the kernel (see AGENTS.md); this
script never boots one. `data` reads every equity product off ibkr and lands
two fetches on a desk it makes; `parity` reads AAPL's generic-tick products off ibkr (statistics
and each `kind`, the next dividend, the instrument's shortability, status point and live, news with the providers subscribed, IB's scanner on equity and index, and its `params` read, the
now quote's exchanges by name, and 15:50–16:00 ET live imbalance), printing every field and each refusal as `RECORD ·`; `future` reads every future product off ibkr on
MNQ's front contract and `@MNQ`, fails only when search lists nothing or the
instrument lacks its point value and expiry (contract details need no data
permission), and prints every other answer, refusals included, as `RECORD ·`;
`optdata` reads every option product off ibkr
(AAPL's chain, one contract's reads, two fetches, the live quote and chain,
live bars), places nothing, fails only on a 5xx or a malformed 200 (paper's
refusals are `RECORD ·` lines), and writes its contract and anchor to
<state dir>/ibkr-walk.json; `option` refuses to start without that file and
sends every option order word to paper once off its anchor (each shape, tif,
session, VOL, word, group, a BAG vertical, two previews, a reprice), each a
Buy 1 cancelled in-phase, paper's refusals `RECORD ·` lines; `live` (RTH, else SKIP) reads live quotes, prints
and the book and holds AAPL 1m on the chart for 70 s; `account` reads the
account's Gateway reads; `future_order` sends every future order word to paper
once on MNQ's front (search row 0), 30 % off its daily close, each cancelled
in-phase, a reprice, a calendar (buy search row 1, sell row 0, one BAG, a FAIL when the gate refuses it) and, 09:30–15:00 ET, a Limit 0.7x
per algo IB lists for FUT among them, paper's refusals `RECORD ·` lines (the account's
futures permission is unknown), writing the contract to <state dir>/ibkr-walk.json
for `cleanup`, which flattens it with a market order for exactly the net if held, and in CME Globex
hours every held future option at a dollars-per-contract ref_price (a FAIL outside them); `fop`
reads the NQ front's option chain and, on the row expiring in the front's contract month
(its standard class where listed) and its first strike at least 30 % above the future's last, the
instrument, now quote, daily bars and a minute of quote history, then rests and
cancels a Limit Day at 0.3x the call's price, a bracket (tp 3x, stop 0.15x) and an OTO (each a RECORD skip
when the one-tick floor lifts 0.3x above 0.7x) on
`future_option` (at dollars per contract: the last, else the close, × its point value), 09:30–15:00 ET its Limit under AD, then reads a class other than the root's in that
month on its three-token spelling and rests and cancels its Limit Day 0.3x, failing only
when a place does not route 202 to the ibkr row. `crypto` (any hour) reads BTC/USD off ibkr
(1m and D twice, the now quote, a past minute of trades and quotes, search, instrument, live
quotes, trades and depth, the chart's 1m for 70 s), then rests, reprices 25 % under and cancels a
0.001 limit buy 30 % under the last (1000, then 990, without one) on minutes, sends an ioc one,
and a unit-sized market buy Taji refuses; `index` (any hour) reads $SPX.X the same way, placing
nothing. Both fail only on Taji's side
(a 500, `not_served` saying ibkr does not read the product, a cache miss on the second read); every
Gateway refusal, an entitlement one included, is a `RECORD ·` line with its code.

Env: TAJI_STATE_DIR (required), IBKR_PORT (required, a paper port: 4002 Gateway or 7497 TWS), IBKR_HOST
(127.0.0.1), IBKR_CLIENT_ID (17), GATE_VAULT_PASSWORD (link: seals a vault it
mints; unlocks a locked one), WALK_MARKET=1 (order, RTH only: the fills it
cannot cancel — a market round trip in AAPL with an OCO on the held share and one in each reduce mode,
a $25 notional market buy in WALK_NOTIONAL_SYMBOL (F) that fills as whole shares and is sold, a 0.5-share
buy Taji refuses unsent, a 1-share short (a bare SELL) and cover, an MTL buy and its market
sell; a MOC 15:40–15:44 ET, cancelled, or offset by a sell MOC if the cancel is unconfirmed by 15:48;
option, RTH only: a market buy of the cheapest call at or above 0.20, its do-not-exercise, an OCO on it and
its sell to flat, and the sell of the 100 shares a recorded exercise landed; future_order, in CME Globex
hours (ET Sunday 18:00 to Friday 17:00, less 17:00–18:00): a market buy of the front with an OCO over it and its close, then a bare SELL with nothing held, the net read
as the `short` record, and the buy back to flat), crypto, any hour: a $5 notional market buy on ioc, which `cleanup` sells; WALK_EXERCISE_OTM=<occ> /
WALK_EXERCISE_ITM=<occ> (option, under WALK_MARKET=1, set only after checking the candidate a dry
run printed: exercises that contract when it is still the one picked now, and records it in the state file);
fop, in CME Globex hours, under WALK_MARKET=1: a market buy of the cheapest listed call in that expiry, its
position, an OCO on it (cancelled), a do_not_exercise and its sell to flat; WALK_EXERCISE=1
adds an exercise without override (IB's refusal is the record), and each exercise step
without it is a SKIP; WALK_EXERCISE_ITM=<contract> under WALK_EXERCISE=1 buys and exercises the ITM call the
dry step printed, unless an exercise is already recorded, and records the dated NQ future it lands, which
`cleanup` flattens.

Guards: the port is checked before any call, and a live ibkr row in
link.accounts stops every phase before its first. The link posts the `paper` form,
which the kernel refuses `env` unless the Gateway's first account is `DU`, so no
row is minted on a funded login. Orders are qty 1, every resting price at least
30 % from the last close (an option's from its anchor), and each is cancelled in
the phase that placed it.
"""
import json, math, os, re, subprocess, sys, time
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "..", "engine", "crates", "taji", "scripts"))
import walklog, wslive, wirearrow
import urllib.error, urllib.parse, urllib.request
from datetime import datetime, timedelta, timezone
from decimal import Decimal
from zoneinfo import ZoneInfo

PHASES = ("link", "bars", "data", "parity", "future", "optdata", "option", "live", "account", "order", "crypto",
          "index", "future_order", "fop", "cleanup")
PAPER_PORTS = (4002, 7497)
if len(sys.argv) != 3 or sys.argv[2] not in PHASES:
    print(f"usage: ibkr_walk.py <port> {'|'.join(PHASES)}"); sys.exit(2)
port, phase = int(sys.argv[1]), sys.argv[2]
base = f"http://127.0.0.1:{port}"
state_dir = walklog.state_dir()
WORKING = ("PendingIntent", "Acked", "PartiallyFilled")
RECORD_PATH = os.path.join(state_dir, "ibkr-walk.json")


Arrow = wirearrow.Arrow


def lapsed_of(body):
    """A live read's `lapsed`: an Arrow answer's metadata's, a JSON one's field."""
    if isinstance(body, Arrow): return body.meta.get("lapsed")
    return body.get("lapsed") if isinstance(body, dict) else None


def taken_within(body, lo, hi):
    """A tick span with rows, each taken in [lo, hi) UTC seconds: a trade's `ts_init` (ns), a quote's `ts`."""
    if not isinstance(body, Arrow) or not body.rows: return False
    at = lambda r: r["ts_init"] / 1e9 if "ts_init" in r else r["ts"].timestamp()
    return all(lo <= at(r) < hi for r in body.rows)


def qrow(body):
    """A `get/quotes` now answer's first row (`bid`, `ask`, `last`, `bid_size`, …), `{}` when it has none."""
    return body.rows[0] if isinstance(body, Arrow) and body.rows else {}


def closes(body):
    """A `get/bars` answer's closes as Decimal, `[]` for any other body."""
    return body.column("close") if isinstance(body, Arrow) else []


def starts(body):
    """A `get/bars` answer's `start_dt` as epoch seconds."""
    return [int(t.timestamp()) for t in body.column("start_dt")] if isinstance(body, Arrow) else []


def provider_of(body):
    """The provider the first row names; the reference products but `search` carry no such column, and
    every read here pins `provider=ibkr`."""
    if isinstance(body, Arrow):
        if "provider" not in body.names: return "ibkr"
        return body.rows[0].get("provider") if body.rows else None
    return body.get("provider") if isinstance(body, dict) else None


def fop_classes(chain):
    """A future option chain's Arrow rows as one `{trading_class, expiry, strikes}` per (`root`, `expiry`),
    strikes ascending floats."""
    groups = {}
    for r in chain.rows if isinstance(chain, Arrow) else []:
        groups.setdefault((r["root"], r["expiry"].isoformat()), set()).add(float(r["strike"]))
    return [{"trading_class": root, "expiry": expiry, "strikes": sorted(strikes)}
            for (root, expiry), strikes in sorted(groups.items(), key=lambda g: g[0][1])]


def plain(x):
    """A number as the plain word the wire takes: `340.0000000000` is `340`."""
    return format(Decimal(str(x)).normalize(), "f")


def dump(body):
    return json.dumps(body.rows if isinstance(body, Arrow) else body, default=str)


def show(body, n=400):
    return dump(body)[:n]


def rows_of(body):
    """A body's rows: an Arrow answer's, a JSON one's `rows`."""
    if isinstance(body, Arrow): return body.rows
    return (body.get("rows") or []) if isinstance(body, dict) else []


def row_of(body):
    """A body's first row, `{}` when it has none."""
    return (rows_of(body) or [{}])[0]


def walk_record():
    try:
        with open(RECORD_PATH) as f: return json.load(f)
    except (OSError, ValueError):
        return {}


def save_record(record):
    with open(RECORD_PATH, "w") as f: json.dump(record, f, indent=2)


if phase == "option" and not all(k in walk_record().get("optdata", {})
                                 for k in ("occ", "expiry", "strike", "anchor", "strikes", "spot")):
    print(f"no contract in {RECORD_PATH}: run optdata first. Nothing was called."); sys.exit(1)
gw_port = int(os.environ.get("IBKR_PORT", "0"))
if gw_port not in PAPER_PORTS:
    print(f"IBKR_PORT must be a paper port {PAPER_PORTS}; got {gw_port or 'nothing'}. Nothing was called."); sys.exit(2)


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


live_rows = [r["id"] for r in (get("/read/link/accounts")[1] or [])
             if r.get("brokerage") == "ibkr" and r.get("live")]
if live_rows:
    print(f"a live ibkr row is linked ({live_rows}); this walk runs on paper alone. Nothing was called."); sys.exit(2)


n, fails = 0, []
def spelled(f):
    """A fill row's instrument as `Instrument::id` spells it."""
    (kind, i), = (f.get("instrument") or {"": {}}).items()
    if kind == "Option":
        y, m, d = i["expiry"].split("-")
        return f"{i['underlying']}{y[2:]}{m}{d}{i['right'][0]}{int(float(i['strike']) * 1000):08}"
    return i.get("symbol") or i.get("contract") or i.get("pair")


def tick_at(inst, px, default):
    """The increment of an `instrument` row at `px`: its `tick_schedule` rung (empty where one increment
    holds at every price), else its `tick_size`."""
    rungs = [r for r in inst.get("tick_schedule") or [] if abs(px or 0) >= r["from"]]
    if rungs: return float(rungs[-1]["increment"])
    return float(inst["tick_size"]) if inst.get("tick_size") is not None else default


def multiplier(inst):
    return inst.get("multiplier")


def step(what, *lines):
    global n; n += 1
    print(f"\nSTEP {n} · {what}", flush=True)
    for line in lines: print("   ", line, flush=True)


def check(ok, what):
    print(f"    {'PASS' if ok else 'FAIL'} · {what}", flush=True)
    if not ok: fails.append(what)


def wait_for(pred, secs):
    deadline = time.time() + secs
    while time.time() < deadline:
        # A slow or restarting kernel is "not yet": only the deadline gives up.
        try:
            got = pred()
        except (TimeoutError, ConnectionError, urllib.error.URLError):
            got = None
        if got: return got
        time.sleep(1)
    return None


def ibkr_rows():
    return [r for r in (get("/read/link/accounts")[1] or []) if re.match(r"ibkr_paper_\d{4}", r["id"]) and not r.get("live")]


def account():
    rows = ibkr_rows()
    if not rows:
        print("no ibkr paper row: run `link` first"); sys.exit(1)
    return rows[0]["id"]


def orders(acct):
    """The working orders: the list drops a row once it is terminal. A non-200 read
    (an unbound row answers 404) FAILs once rather than reading as no order."""
    st, rows = get(f"/read/trading/{acct}/orders?working=1")
    if st != 200:
        what = f"trading/{acct}/orders reads 200 (read {st}: {rows})"
        if what not in fails: check(False, what)
        return []
    return rows["rows"] if isinstance(rows, dict) else []


def order_row(acct, intent_id):
    """One order of ours by its node, terminal or not."""
    st, body = get(f"/read/trading/{acct}/orders/{intent_id}")
    return body if st == 200 and isinstance(body, dict) else None


def new_order(conn, acct, before, secs):
    """The first intent id of `acct` framed on `/ws/live` that is not in
    `before`: every place lands an `orders/<id>` frame, refused or not."""
    path = re.compile(rf"trading/{re.escape(acct)}/orders/([0-9a-f-]{{36}})")
    for header in wslive.changes(conn, secs):
        found = path.fullmatch(header.get("path") or "")
        if found and found.group(1) not in before: return found.group(1)
    return None


NOW = int(time.time())
WEEK = 7 * 86400
ET = ZoneInfo("America/New_York")


def bars(tf, session=None, to=NOW):
    """AAPL over the last week, which holds the last five sessions."""
    words = f"&session={session}" if session else ""
    return get(f"/get/bars?provider=ibkr&symbols=equity:AAPL&timeframe={tf}"
               f"&from={NOW - WEEK}&to={to}{words}", timeout=300)


def sessions(first, last):
    """The kernel's equity session days over `[first, last]` (epoch seconds): `{date, open_utc, ...}`."""
    day = lambda t: datetime.fromtimestamp(t, ET).strftime("%Y-%m-%d")
    st, body = get(f"/read/calendar/equity?from={day(first)}&to={day(last)}")
    return (body.get("sessions") or []) if st == 200 and isinstance(body, dict) else []


def eleven(session):
    """11:00 ET of a session day: 90 minutes past its 09:30 open."""
    return session["open_utc"] + 90 * 60


def count(body):
    if isinstance(body, Arrow): return len(body)
    return body.get("count", 0) if isinstance(body, dict) else 0


def src(body):
    """An answer's `source`; an Arrow answer's from its schema metadata."""
    if isinstance(body, Arrow): return body.source
    return body.get("source") if isinstance(body, dict) else body


def last_close():
    st, body = bars("D")
    got = closes(body)
    if st != 200 or not got:
        print(f"no AAPL daily close ({st}): run `bars` first"); sys.exit(1)
    return float(got[-1])


def et_minute(t):
    at = datetime.fromtimestamp(t, ET)
    return at.hour * 60 + at.minute


def in_rth():
    return datetime.now(ET).weekday() < 5 and 570 <= et_minute(time.time()) < 960


def globex_open(t):
    """CME Globex, ET Sunday 18:00 through Friday 17:00, less the daily 17:00–18:00 break."""
    day, m = datetime.fromtimestamp(t, ET).weekday(), et_minute(t)
    if 1020 <= m < 1080 or day == 5:
        return False
    return m >= 1080 if day == 6 else m < 1020 if day == 4 else True


def bar_frames(item, seconds):
    """`item`'s (`kind:text`) 1m live `rows` frames off `/ws/market` for `seconds`, each with its second since the ask."""
    return wslive.live_bars(port, token(), item, "1m", seconds, "extended")


def exec_word(o):
    return json.dumps(((o.get("intent") or {}).get("kind") or {}).get("Order", {}).get("entry"))


def order(instrument, side, qty="1", tif="Day", entry=None, exits=None, **more):
    """An `Order` kind on `instrument`: an entry, exit tranches, or both."""
    body = {"instrument": instrument, "side": side, "qty": qty, "tif": tif, **more}
    if entry is not None: body["entry"] = entry
    if exits: body["exits"] = exits
    return {"Order": body}


def tranche(take, stop, qty="1"):
    """One exit tranche: a take-profit limit (none for an OTO's) and a stop."""
    return {"qty": qty, **({"take": take} if take is not None else {}), "stop": {"price": stop}}


def FUTURE(contract):
    """`ESZ26` (or `ESZ6`, this decade's, the next once past) as the kernel's `Future`."""
    root, code, yy = re.fullmatch(r"([A-Z0-9]{1,3})([FGHJKMNQUVXZ])(\d{1,2})", contract).groups()
    this = datetime.now().year
    year = 2000 + int(yy) if len(yy) == 2 else this - this % 10 + int(yy)
    return {"Future": {"root": root, "year": year + (10 if year < this else 0), "month": "FGHJKMNQUVXZ".index(code) + 1}}


def ITEM(instrument):
    """A spread leg's `instrument`, its item (`option:AAPL261218C00190000`, `future:ESZ26`), off the kernel's
    `Instrument`."""
    (kind, o), = instrument.items()
    if kind == "Future":
        return f"future:{o['root']}{'FGHJKMNQUVXZ'[o['month'] - 1]}{o['year'] % 100:02d}"
    return f"option:{o['root']}{o['expiry'][2:4]}{o['expiry'][5:7]}{o['expiry'][8:10]}{o['right'][0]}{round(float(o['strike']) * 1000):08d}"


EQUITY = lambda symbol: {"Equity": {"symbol": symbol}}
FOP = lambda contract: {"FutureOption": {"contract": contract}}


class Done(Exception):
    """Ends a phase early; its cleanup still runs."""


def cancel_working(acct, placed=()):
    """Cancels each intent in `placed` still working or not yet listed, then
    every working ibkr order, group members the venue lists alone included."""
    for intent_id in placed:
        o = order_row(acct, intent_id)
        if o is None or o.get("state") in WORKING:
            st, body = post(f"/verb/trading/{acct}/orders/{intent_id}/cancel")
            print("    cancel", intent_id, st, body)
    for o in orders(acct):
        if o.get("state") in WORKING:
            st, body = post(f"/verb/trading/{acct}/orders/{o['intent_id']}/cancel")
            print("    cancel", o["intent_id"], exec_word(o), st, body)
        # A group member the venue lists alone, under its `:tp`/`:sl` key.
        elif o.get("venue_held") and o.get("cancelable") and ":" in str(o.get("order_id")):
            st, body = post(f"/verb/trading/{acct}/orders/{o['order_id']}/cancel")
            print("    cancel", o["order_id"], st, body)
    return wait_for(lambda: not [o for o in orders(acct) if o.get("state") in WORKING
                                 or (o.get("venue_held") and o.get("cancelable"))], 30)


PACE = 2.5  # seconds between places: 24 a minute, under Taji's 30 intents/minute
last_place = 0.0


def place_on(acct, placed, cls, name, kind, ref_price=None, at=None):
    """The new row once IB (or `at`, another row) answers it, found by its
    `/ws/live` frame (a row terminal at once never lists); a row still
    PendingIntent is answered as it stands, so the caller cancels it too.
    `ref_price` None lets the kernel price it. Places are paced `PACE` apart."""
    global last_place
    time.sleep(max(0.0, last_place + PACE - time.time()))
    last_place = time.time()
    at = at or acct
    before = set(placed) | {o.get("intent_id") for o in orders(at)}
    conn = wslive.open(port, token())
    try:
        st, body = post(f"/verb/trading/orders/{cls}/place", {
            "kind": kind, "account": at, "live": False, "ref_price": ref_price})
        intent_id = new_order(conn, at, before, 30) if st == 202 else None
    finally:
        conn.close()
    # `/ws/live` can miss the frame (walk 3c's cleanup sell, acked, read `row null`): the orders list is
    # the second place a working one shows.
    if st == 202 and not intent_id:
        intent_id = wait_for(lambda: next((o["intent_id"] for o in orders(at)
                                           if o.get("intent_id") and o["intent_id"] not in before), None), 15)
    if not intent_id:
        return st, body, None
    if at == acct:
        placed.append(intent_id)
    new = wait_for(lambda: next((o for o in [order_row(at, intent_id)]
                                 if o and o.get("state") != "PendingIntent"), None), 30)
    new = new or order_row(at, intent_id) or {"intent_id": intent_id}
    if "RateLimited" in json.dumps(new):
        check(False, f"{name} refused RateLimited at a pace of one place per {PACE} s: {new.get('answer')}")
    return st, body, new


def ended_on(acct, new, states=("Canceled", "Rejected", "Filled")):
    """The row's last state once IB is done with it, and IB's words on a refusal (`why`), else its answer."""
    if not new:
        return None, None
    wait_for(lambda: (order_row(acct, new["intent_id"]) or {}).get("state") in states, 30)
    last_row = order_row(acct, new["intent_id"]) or new
    return last_row.get("state"), last_row.get("why") or last_row.get("answer")


REPO = os.path.join(os.path.dirname(os.path.abspath(__file__)), "../../..")


def build_echo():
    """Built before the first order rests, so each read is the call alone."""
    subprocess.run(["cargo", "test", "-p", "taji-ibkr", "--test", "live", "--no-run"], cwd=REPO,
                   capture_output=True)


def echo_rows(intent_id, listed=True):
    """IB's open-order read of the rows keyed `intent_id` and its members (`<id>:tp`, `<id>:sl`,
    `<id>:hedge`): {order_ref: line}, and the read's whole stderr. `listed` reads again, up to
    three times 2 s apart, until a row lists; after a cancel it is False, one read."""
    for attempt in range(3 if listed else 1):
        if attempt: time.sleep(2)
        ran = subprocess.run(["cargo", "test", "-p", "taji-ibkr", "--test", "live", "open_rows_echo",
                              "--", "--ignored", "--nocapture"], cwd=REPO, capture_output=True,
                             text=True, env={**os.environ, "IBKR_ORDER_REF": intent_id})
        rows = {l.split(" ", 2)[1]: l for l in ran.stdout.splitlines() if l.startswith(f"open {intent_id}")}
        if rows: break
    return rows, ran.stderr


def words_of(line):
    return line.split(" echo ", 1)[1].split(" ", 1)[0].split(",")


# The order phases' own: `acct`, `placed` and `last` are the running phase's globals.
DOORS = {"Equity": "equity", "Option": "option", "Future": "future", "FutureOption": "future_option",
         "Crypto": "crypto"}


def place(name, kind, at=None, ref_price=None):
    """`kind` on its instrument's door (a `Spread`'s first leg's); `ref_price` else the phase's last
    close, a future option's or one in a phase without `last` the kernel's price."""
    if "Order" in kind:
        cls = DOORS[next(iter(kind["Order"]["instrument"]))]
    else:
        cls = kind["Spread"]["legs"][0]["instrument"].split(":")[0]
    if cls == "future_option":
        return place_on(acct, placed, cls, name, kind, ref_price, at)
    close = globals().get("last")
    return place_on(acct, placed, cls, name, kind, ref_price or (close is not None and f"{close:.2f}" or None), at)


def row(intent_id):
    return order_row(acct, intent_id)


def cancel(new):
    """Cancel the order a step placed, whatever its state; a terminal one answers its refusal."""
    return post(f"/verb/trading/{acct}/orders/{new['intent_id']}/cancel") if new else (None, None)


def ended(new):
    return ended_on(acct, new)


def rest_and_cancel(name, kind, measured=False, expect="Acked", basis=None, ref_price=None):
    """Place, read, cancel. A step expects a rest (a refusal FAILs) or, `measured`, records IB's
    refusal; never both. `expect` None checks the final state alone. `basis` names the price the
    order was set off, else the last close."""
    st, body, new = place(name, kind, ref_price=ref_price)
    state = (new or {}).get("state")
    cst, cbody = cancel(new)
    final, words = ended(new)
    close = globals().get("last")
    step(f"{name}: place, read, cancel", f"{basis or (close is not None and f'last close {close:.2f}') or 'kernel price'}, "
         f"kind {json.dumps(kind)}",
         f"place {st} {body}", f"row {json.dumps(new)[:500]}", f"cancel {cst} {cbody}",
         f"final {final}: {words}")
    check(st == 202, f"{name} is routed to {acct}")
    # None: no `/ws/live` frame named the order in 30 s.
    if measured and (state in ("Rejected", None) or final == "Rejected"):
        print(f"    RECORD · {name} refused: {words or body}")
        return new
    if expect is not None:
        expect = expect if isinstance(expect, tuple) else (expect,)
        check(state in expect, f"{name} reads {' or '.join(expect)} (read {state}: {words})")
    check(final == "Canceled", f"{name} ends Canceled (ended {final}: {words})")
    return new


def algo_hour():
    """Now, inside 09:30–15:00 ET alone: an algo's hour never wraps past midnight or the close, and
    an off-hours refusal is not paper's answer."""
    now = datetime.now(ET)
    return now if 9 * 60 + 30 <= now.hour * 60 + now.minute < 15 * 60 else None


def algos(now):
    """Each algo over the hour from `now`, its members Taji's; the adapter spells the times in the form
    IB takes on the order's class."""
    start = int(now.timestamp())
    window = {"start_utc": start, "end_utc": start + 3600}
    pieces = {"component_size": "1", "interval_secs": 60, **window}
    return {s: {"strategy": s, **m} for s, m in {
        "adaptive": {"priority": "normal"},
        "vwap": window,
        "twap": window,
        "percent_of_volume": {"volume_share": "0.1", **window},
        # IB requires maxPctVol on these two (441, 2026-09-30).
        "arrival_price": {"max_volume_share": "0.1", **window},
        "close_price": {"max_volume_share": "0.1", "start_utc": start},
        "dark_ice": {"display_size": "1", **window},
        "ad": pieces,
        "accu_distr": pieces,
        # Each share inside IB's 10–50 % range.
        "pct_vol_px": {"volume_share": "0.1", "volume_share_change": "0.1", "min_volume_share": "0.1",
                       "max_volume_share": "0.2", **window},
        "pct_vol_sz": {"start_volume_share": "0.1", "end_volume_share": "0.2", **window},
        "pct_vol_tm": {"start_volume_share": "0.1", "end_volume_share": "0.2", **window}}.items()}


# The algos IB lists for FUT (interactivebrokers.com/en/trading/ordertypes.php, 2026-09-30); FOP takes `ad`.
FUTURE_ALGOS = ("ad", "adaptive", "dark_ice", "percent_of_volume", "pct_vol_px", "pct_vol_sz", "pct_vol_tm", "twap", "vwap")


def held_net(symbol):
    """`symbol`'s net on the book, 0 when flat."""
    return next((float(p.get("net") or 0) for p in get(f"/read/trading/{acct}/account")[1].get("positions") or []
                 if p.get("symbol") == symbol), 0.0)


def fop_read(product, words, timeout=120):
    return get(f"/get/{product}?provider=ibkr&{words}", timeout=timeout)


def is_fop(symbol):
    """A future option's spelling: a dated future, a C/P strike, an optional class token."""
    return bool(re.fullmatch(r"[A-Z0-9]+[FGHJKMNQUVXZ]\d{1,2} [CP]\d+(\.\d+)?( [A-Z0-9]+)?", symbol or ""))


def per_contract(contract, inst=None, quote=None):
    """The gate prices a future option off its bid and ask alone, which after hours are gone: dollars
    per contract here, the last trade, else the last daily close, times the instrument's point value;
    None when neither reads."""
    sym = "future_option:" + urllib.parse.quote(contract)
    if inst is None:
        body = fop_read("instrument", f"symbols={sym}")[1]
        inst = row_of(body)
    if quote is None:
        quote = fop_read("quotes", f"symbols={sym}")[1]
    price = qrow(quote).get("last")
    if not price:
        got = closes(fop_read("bars", f"symbols={sym}&timeframe=D&from={NOW - WEEK}&to={NOW}", 300)[1])
        price = got[-1] if got else None
    point = multiplier(inst)
    return f"{Decimal(price) * Decimal(point):.2f}" if price and point else None


def fop_held():
    """Every future option the book holds, symbol -> net."""
    return {p["symbol"]: float(p.get("net") or 0) for p in get(f"/read/trading/{acct}/account")[1].get("positions") or []
            if is_fop(p.get("symbol")) and float(p.get("net") or 0) != 0}


def bind(mint=True):
    """Opens the vault (minting it only when `mint`) and links the paper Gateway, so the
    row is bound: the link's answer, and the bound rows."""
    vault = get("/read/link/vault")[1].get("state")
    password = os.environ.get("GATE_VAULT_PASSWORD")
    if vault == "unsealed" and not mint:
        check(False, "the vault is minted: run `link` first"); sys.exit(1)
    if vault == "unsealed":
        post("/verb/link/vault/mint", {"password": password} if password else None)
    elif vault == "locked":
        post("/verb/link/vault/unlock", {"password": password or ""})
    step("open the vault", f"was {vault}, now {get('/read/link/vault')[1]}")
    check(get("/read/link/vault")[1].get("state") == "unlocked", "the vault is unlocked")
    host = os.environ.get("IBKR_HOST", "127.0.0.1")
    st, body = post("/verb/link/venue/link", {"venue": "ibkr", "env": "paper", "key": f"{host}:{gw_port}",
                                              "secret": os.environ.get("IBKR_CLIENT_ID", "17")}, timeout=120)
    # The 200 names the row `connecting`; the boot it started binds it behind the answer.
    return st, body, [r for r in wslive.linked(port, token(), body) if r.get("bound")]

def answered(name, st, body):
    """One read's answer: a 500, or a `not_served` saying ibkr does not read the product, is Taji's
    failure; any other, an entitlement refusal (tier refused, or delayed that does not stream) included,
    is paper's, recorded."""
    text = dump(body)
    step(name, f"{st} source {src(body)} {text[:400]}")
    refusal = body if isinstance(body, dict) else {}
    reason = str(refusal.get("reason") or "")
    entitlement = ("market data" in reason or "does not stream" in reason or "no_market_data" in text
                   or "delayed" in reason.lower())
    served = not (st == 500 or (refusal.get("error") == "not_served" and "ibkr" in [s.get("provider") for s in refusal.get("skipped") or []]
                                and not entitlement))
    check(served, f"{name}: Taji serves it ({st})")
    if served and st != 200:
        print(f"    RECORD · {name} refused {st}: {text[:300]}")
    return st, body if isinstance(body, (dict, Arrow)) else {}


def twice_off(name, product, words, timeout=300):
    """`product` off ibkr twice: the second read of a 200 is the store, a tick
    span's (never stored) the vendor again."""
    st1, b1 = answered(f"{name} off ibkr", *get(f"/get/{product}?provider=ibkr&{words}", timeout))
    st2, b2 = get(f"/get/{product}?provider=ibkr&{words}", timeout)
    step(f"{name}, again", f"{st2} source {src(b2)} count {count(b2)}")
    if st1 == 200:
        again = "vendor" if product in ("trades", "quotes") else "store"
        check(st2 == 200 and src(b2) == again, f"{name} answers source {again} the second time")
    return st1, b1


def dict_of(x):
    return x if isinstance(x, dict) else {}


def chart_of(cls):
    """The active desk's chart pane 1, a desk made first when the root has none; None when none can be made."""
    desk = dict_of(dict_of(get("/")[1]).get("desk")).get("desk")
    if not desk:
        st, body = post("/verb/desks/new", {"name": f"ibkr {cls} {NOW}"})
        desk = dict_of(body).get("desk")
        step("a desk for the chart", f"{st} {body}")
    return f"desk/{desk}/chart/1" if desk else None


def chart_minute(cls, symbol, seconds=70):
    """`symbol` 1m on the chart off ibkr for `seconds`, the prefer and pane restored. A root with no
    desk gets one first."""
    link = dict_of(get("/read/link")[1])
    prior = dict_of(dict_of(link.get("prefer")).get("data")).get(cls) or []
    chart = chart_of(cls)
    item = f"{cls}:{symbol}"
    if not chart:
        print(f"    RECORD · {symbol} chart skipped: no desk")
        return
    view = dict_of(get(f"/read/{chart}/view")[1])
    frames, ours = [], []
    try:
        post("/verb/link/prefer", {"kind": "data", "class": cls, "value": ["ibkr"]})
        post(f"/verb/{chart}/set_symbol", {"pane_id": 1, "symbol": item})
        post(f"/verb/{chart}/set_timeframe", {"pane_id": 1, "timeframe": "1m"})
        frames = bar_frames(item, seconds)
        hub = get("/read/data/hub")[1]
        hub = hub.get("hub") if isinstance(hub, dict) else hub
        ours = [r for r in hub if isinstance(r, dict) and r.get("provider") == "ibkr"] if isinstance(hub, list) else []
    finally:
        post("/verb/link/prefer", {"kind": "data", "class": cls, "value": prior})
        if view.get("symbol"):
            post(f"/verb/{chart}/set_symbol", {"pane_id": 1, "symbol": view["symbol"]})
        if view.get("timeframe"):
            post(f"/verb/{chart}/set_timeframe", {"pane_id": 1, "timeframe": view["timeframe"]})
    first_s = next((at for at, _ in frames), None)
    step(f"{symbol} 1m on the chart, {seconds} s", f"frames {len(frames)}, first live rows at {first_s} s",
         f"restored prefer {prior}, pane 1 {view.get('symbol')} {view.get('timeframe')}")
    print(f"    RECORD · {symbol} {len(frames)} frames; data/hub ibkr rows {json.dumps(ours)[:400]}")


def reads(cls, symbol, search, live_products):
    """The class's reads off ibkr on `symbol`: the tier, bars twice (D to the last UTC midnight; 1m over
    the last UTC day for a pair, which never closes, and the last NYSE session for an index), the point
    quote, search, the instrument and each live product."""
    tier = dict_of(dict_of(dict_of(dict_of(get("/read/link")[1]).get("venues")).get("ibkr")).get("tier")).get(cls)
    step(f"link.venues.ibkr.tier.{cls}", f"{tier}")
    q = urllib.parse.quote(f"{cls}:{symbol}", safe="/:")
    to = NOW - NOW % 86400
    minute = (to - 86400, to)
    if cls == "index":
        # The last weekday session already closed (a holiday is not skipped).
        day = datetime.now(ET).date() - timedelta(days=0 if et_minute(time.time()) >= 960 else 1)
        while day.weekday() >= 5: day -= timedelta(days=1)
        minute = (int(datetime(day.year, day.month, day.day, tzinfo=ET).timestamp()),
                  int(datetime(day.year, day.month, day.day, 16, 0, tzinfo=ET).timestamp()))
    for tf, (lo, hi) in (("1m", minute), ("D", (to - WEEK, to))):
        st, body = twice_off(f"{symbol} {tf}", "bars", f"symbols={q}&timeframe={tf}&from={lo}&to={hi}")
        times = starts(body)
        volume = sum(body.column("volume")) if isinstance(body, Arrow) else 0
        print(f"    RECORD · {symbol} {tf}: {count(body)} bars, first {times[:1]} last {times[-1:]}, "
              f"volume {volume} ({'coins' if cls == 'crypto' else 'as IB sends it'})")
    st, quote = answered(f"the {symbol} now quote", *get(f"/get/quotes?provider=ibkr&symbols={q}"))
    print(f"    RECORD · quote {qrow(quote)}")
    st, found = answered(f"search {search}", *get(f"/get/search?class={cls}&provider=ibkr&search={search}"))
    print(f"    RECORD · rows {json.dumps(rows_of(found)[:5], default=str)[:400]}")
    st, body = answered(f"the {symbol} instrument", *get(f"/get/instrument?provider=ibkr&symbols={q}"))
    inst = row_of(body)
    print(f"    RECORD · conid {wirearrow.props(inst).get('conid')} multiplier {inst.get('multiplier')} "
          f"tick_size {inst.get('tick_size')} tick_schedule {json.dumps(inst.get('tick_schedule'), default=str)}")
    for product in live_products:
        st, body = answered(f"{symbol} {product} hold=5000",
                            *get(f"/get/{product}?provider=ibkr&symbols={q}&hold=5000&limit=5&session=24h", 30))
        print(f"    RECORD · {len(rows_of(body))} rows, lapsed {lapsed_of(body)}")
    chart_minute(cls, symbol)
    return quote, inst


def crypto_phase():
    """BTC/USD's reads, then its orders on the `crypto` door: every rest cancelled in-phase."""
    global acct, placed, last
    acct, placed = account(), []
    PAIR = "BTC/USD"
    quote, inst = reads("crypto", PAIR, "BTC", ("quotes", "trades", "depth"))
    at = NOW - NOW % 86400 - 3600
    for product in ("trades", "quotes"):
        twice_off(f"{PAIR} {product} {at}–{at + 60}", product, f"symbols=crypto:BTC/USD&from={at}&to={at + 60}", 600)
    row = qrow(quote)
    last = row.get("last") or row.get("bid")
    last = float(last) if last else None
    # No last (paper has no PAXOS data): a fixed $1,000 limit, far under any BTC print, on the 0.25
    # tick, and the order's reference price besides.
    fixed = not last
    if fixed:
        print("    no last on BTC/USD: limits at 1000")
        last = 1000.0
    last = float(last)
    tick = tick_at(inst, last, 0.01)
    px = lambda k: f"{math.floor(last * k / tick) * tick:.2f}"
    rest, moved_to = ("1000.00", "990.00") if fixed else (px(0.7), px(0.75))
    at_word, to_word = ("1000", "990") if fixed else ("0.7x", "0.75x")
    basis = "fixed 1000, no last" if fixed else f"last {last}"
    crypto = lambda exec_, tif, side="Buy", qty="0.001", **more: order(
        {"Crypto": {"pair": PAIR}}, side, qty, tif, exec_, **more)
    try:
        st, body, new = place(f"{PAIR} Limit {at_word} Minutes", crypto({"Limit": rest}, "Minutes"))
        state = (new or {}).get("state")
        rst = rbody = moved = None
        if state == "Acked":
            rst, rbody = post(f"/verb/trading/{acct}/orders/{new['intent_id']}/reprice", {"price": moved_to, "live": False})
            moved = wait_for(lambda: float((row(new["intent_id"]) or {}).get("limit_now") or 0) == float(moved_to), 30)
        cancel(new)
        final, words = ended(new)
        step(f"{PAIR} Limit Minutes {at_word}: place, reprice -> {to_word}, cancel", basis, f"place {st} {body}",
             f"row {json.dumps(new)[:500]}", f"reprice {rst} {rbody}", f"final {final}: {words}")
        check(st == 202, f"Limit Minutes is routed to {acct}")
        print(f"    RECORD · supports_replace(Crypto): read {state}, reprice {rst} {rbody}, moved {bool(moved)}, "
              f"final {final}: {words}")
        rest_and_cancel(f"{PAIR} Limit {at_word} Ioc", crypto({"Limit": rest}, "Ioc"), measured=True, expect=None,
                        basis=basis)
        st, body, new = place(f"{PAIR} Market Buy 0.001 (units)", crypto("Market", "Ioc"))
        final, words = ended(new)
        step(f"{PAIR} Market Buy 0.001 in units", f"place {st} {body}", f"final {final}: {words}")
        check(st == 422 or (final == "Rejected" and "notional" in str(words)),
              "a unit-sized market buy is refused before IB")
        if os.environ.get("WALK_MARKET") == "1":
            st, body, new = place(f"{PAIR} Market Buy $5", crypto("Market", "Ioc", qty="0", notional="5"))
            final, words = ended(new)
            step(f"{PAIR} Market Buy $5 Ioc", f"place {st} {body}", f"final {final}: {words}",
                 f"net now {held_net(PAIR)}")
            print(f"    RECORD · $5 market buy: {final} {words}; run cleanup to sell what it holds")
    finally:
        step("crypto phase exit: cancel what it placed")
        check(bool(cancel_working(acct, placed)), "no ibkr order is left working")


def index_phase():
    """$SPX.X's reads; an index takes no order."""
    quote, _ = reads("index", "$SPX.X", "SPX", ("quotes",))
    if quote:
        print(f"    RECORD · the index quote's bid/ask: {qrow(quote) or None} (IB's page: none)")


def parity():
    """AAPL's generic-tick products, news, the scanner and the quote's exchange names off
    ibkr, each field printed so the vendor doc lists what a delayed paper account answers; a refusal is a `RECORD ·` by
    product, never a measured cell."""
    read = lambda product, words, timeout=60: get(
        f"/get/{product}?provider=ibkr&symbols=equity:AAPL&refresh=1&{words}", timeout=timeout)

    def record(name, st, body):
        print(f"    RECORD · {name} {st}: {show(body, 600)}")

    st, body = read("statistics", "")
    rows = rows_of(body)
    step("AAPL statistics (generic ticks)", f"{st}",
         *[f"{r.get('stat')} price {r.get('price')} quantity {r.get('quantity')}" for r in rows])
    record("statistics", st, body)
    check(st == 200 and any(r.get("stat") in ("high_52w", "low_52w", "hv", "iv") for r in rows),
          "statistics answers a 52-week extreme or a volatility")
    for kind in ("hv", "iv", "fee_rate"):
        st, body = read("statistics", f"kind={kind}&from={NOW - 30 * 86400}&to={NOW}", 120)
        step(f"AAPL statistics kind={kind}, 30 days", f"{st} rows {len(rows_of(body))}",
             f"first {json.dumps(rows_of(body)[:1], default=str)}")
        record(f"statistics kind={kind}", st, body)
        check((st == 200 and bool(rows_of(body))) or st in (501, 502), f"kind={kind} answers rows or IB's refusal")
    st, body = read("statistics", "kind=histogram&period=week", 120)
    step("AAPL statistics kind=histogram period=week", f"{st} rows {len(rows_of(body))}")
    record("statistics kind=histogram", st, body)
    check(st in (200, 501, 502), "kind=histogram answers or IB refuses (it states no statistic, so no row)")
    # IB answers the next dividend alone, so the span starts now: an older
    # `from` would store the span as covered with no past rows.
    st, body = read("corporate_actions", f"from={NOW}&to={NOW + 120 * 86400}")
    step("AAPL corporate_actions now to today+120 d", f"{st} rows {dump(body)}")
    record("corporate_actions", st, body)
    check(st in (200, 501, 502), "corporate_actions answers or IB refuses")
    st, body = read("instrument", "")
    row = row_of(body)
    props = wirearrow.props(row)
    step("AAPL instrument shortability", f"{st} shortable {row.get('shortable')} easy_to_borrow "
         f"{props.get('easy_to_borrow')} shortable_shares {props.get('shortable_shares')} halted {row.get('halted')}")
    check(st == 200 and row.get("shortable") is not None, "the instrument reads shortable")
    st, body = read("status", "")
    step("AAPL status point", f"{st} {json.dumps(rows_of(body), default=str)}")
    record("status", st, body)
    check(st in (200, 501, 502), "status answers or IB refuses")
    news_parity()
    screener_parity()
    exchange_parity()
    st, body = get("/get/status?provider=ibkr&symbols=equity:AAPL&hold=20000&limit=100", timeout=60)
    lapsed = lapsed_of(body)
    step("AAPL status hold=20000",
         f"{st} source {src(body)} lapsed {lapsed} rows {json.dumps(rows_of(body), default=str)[:400]}")
    record("status live", st, body)
    check(st == 200 and src(body) == "live" and not lapsed, "live status opens with no refusal")
    minute = et_minute(NOW)
    if 15 * 60 + 50 <= minute < 16 * 60:
        st, body = read("imbalance", "hold=20000&limit=100", 60)
        lapsed = lapsed_of(body)
        step("AAPL imbalance hold=20000", f"{st} source {src(body)} lapsed {lapsed}",
             f"rows {json.dumps(rows_of(body), default=str)[:400]}")
        record("imbalance live", st, body)
    else:
        step("AAPL imbalance live", "SKIP · outside 15:50–16:00 ET")


def news_parity():
    """AAPL's last 7 days of news off ibkr and the providers the account subscribes to."""
    st, body = get(f"/get/news?provider=ibkr&symbols=equity:AAPL&refresh=1"
                   f"&from={NOW - 7 * 86400}&to={NOW}&limit=5", timeout=120)
    rows = rows_of(body)
    step("AAPL news, 7 days, limit 5", f"{st} rows {len(rows)}",
         *[f"{r['id']} {wirearrow.props(r).get('article_type')} {r['headline']!r} body "
           f"{json.dumps((r.get('body') or '')[:200])}" for r in rows])
    if st != 200: print(f"    RECORD · news {st}: {show(body, 600)}")
    elif not rows: print("    RECORD · news: no rows (the answer does not say whether the account subscribes to a provider)")
    check(st in (200, 501, 502), "news answers or IB refuses")


def screener_parity():
    """IB's scanner on equity and index, a filter on one, and `params`."""
    scan = lambda cls, words: get(f"/get/screener?class={cls}&provider=ibkr&refresh=1&{words}", timeout=60)
    asks = (("equity", "scan=gainers"), ("equity", "scan=most_active"),
            ("equity", "scan=most_active&filter=" + urllib.parse.quote("abovePrice=10;aboveVolume=100000")),
            ("index", "scan=most_active"))
    for cls, words in asks:
        st, body = scan(cls, words)
        rows = rows_of(body)
        step(f"{cls} screener {urllib.parse.unquote(words)}", f"{st} rows {len(rows)}",
             *[json.dumps(r, default=str) for r in rows[:5]])
        if st != 200: print(f"    RECORD · {cls} screener {st}: {show(body, 600)}")
        check((st == 200 and bool(rows)) or st in (501, 502), f"{cls} {words} answers rows or IB's refusal")
    st, body = scan("equity", "scan=params")
    step("scanner params", f"{st} rows {len(rows_of(body))}")
    print("    RECORD · the params XML names no symbol, so the screener's schema has no column for it")
    if st != 200: print(f"    RECORD · screener params {st}: {show(body, 600)}")
    check(st in (200, 501, 502), "params answers or IB refuses")


def exchange_parity():
    """AAPL's now quote with its exchanges by name, off IB's SMART components."""
    st, body = get("/get/quotes?provider=ibkr&symbols=equity:AAPL&refresh=1")
    row = qrow(body)
    facts = json.loads(row["facts"]) if row.get("facts") else {}
    book, trade = facts.get("quote") or {}, facts.get("trade") or {}
    delayed = row.get("delayed")
    step("AAPL now quote exchanges", f"{st} delayed {delayed}",
         f"bid_exchanges {book.get('bid_exchanges')} ask_exchanges {book.get('ask_exchanges')}",
         f"last_exchange {trade.get('last_exchange')}")
    named = book.get("bid_exchanges") is not None or book.get("ask_exchanges") is not None
    if st == 200 and not named:
        print(f"    RECORD · no exchange ticks on a {'delayed' if delayed else 'real-time'} quote")
    check(st == 200, "the now quote answers")


if phase == "link":
    st, body, rows = bind()
    link = get("/read/link")[1]
    step("link the paper Gateway", f"status {st} {body}", f"venues.ibkr {json.dumps(link['venues'].get('ibkr'))}",
         f"rows {json.dumps(ibkr_rows())}", f"last {link.get('last')}")
    check(st == 200, "venue/link answers 200")
    check((link["venues"].get("ibkr") or {}).get("method") == "gateway", "venues.ibkr reads method gateway")
    check(isinstance((link["venues"].get("ibkr") or {}).get("tier"), dict), "venues.ibkr reads a tier per class")
    check(len(rows) >= 1 and rows[0]["id"].startswith("ibkr_paper_"), "an ibkr_paper_<last4> row is bound")
    print("\nNext: ui/quit, relaunch on the same state dir, then `link` again reads the row bound after relaunch.")

elif phase == "bars":
    # The hub never stores an open session: in RTH the span ends at today's ET midnight, the last closed one.
    to = int(datetime.now(ET).replace(hour=0, minute=0, second=0, microsecond=0).timestamp()) if in_rth() else NOW
    for tf in ("1m", "D"):
        st1, b1 = bars(tf, to=to)
        st2, b2 = bars(tf, to=to)
        step(f"AAPL {tf} off ibkr, twice", f"first {st1} source {src(b1)} count {count(b1)}",
             f"second {st2} source {src(b2)} count {count(b2)}",
             f"last close {(closes(b1) or [None])[-1]}")
        check(st1 == 200 and src(b1) == "vendor" and count(b1) > 0, f"{tf} answers source vendor with rows")
        check(st2 == 200 and src(b2) == "store", f"{tf} answers source store the second time")

elif phase == "data":
    read = lambda product, words, timeout=60: get(
        f"/get/{product}?provider=ibkr&{words}", timeout=timeout)

    def twice(name, product, words, ok, timeout=60, window=None, stored=True):
        """`window`: a point's freshness in seconds; a second read past it
        is refetched, which is right. Ticks are not `stored`: both reads
        answer off the vendor. A list read is judged on its first part."""
        st1, b1 = read(product, words, timeout)
        st2, b2 = read(product, words, timeout)
        b1, b2 = [b if isinstance(b, Arrow) else dict_of(b) for b in (b1, b2)]
        fetched = lambda b: (b.get("fetched_at_utc") or 0) if isinstance(b, dict) else 0
        step(f"{name} off ibkr, twice", f"first {st1} source {src(b1)} {show(b1)}",
             f"second {st2} source {src(b2)}, {fetched(b2) - fetched(b1)} s after the first fetch")
        check(st1 == 200 and provider_of(b1) == "ibkr" and ok(b1), f"{name} answers off ibkr")
        if not stored:
            check(st2 == 200 and src(b2) == "vendor" and count(b2) == count(b1), f"{name} answers off ibkr again, as many")
            return b1
        check(st2 == 200 and (src(b2) == "store" or (window is not None and fetched(b2) - fetched(b1) >= window)),
              f"{name} answers source store the second time" + (f" (or past its {window} s window)" if window else ""))
        return b1

    twice("the AAPL now quote", "quotes", "symbols=equity:AAPL",
          lambda b: bool(b.rows), stored=False)
    # Past days alone: the hub stores a range only up to the last complete
    # instant, so a span reaching past now is asked of the vendor every read.
    days = sessions(NOW - 2 * WEEK, NOW - 86400)
    step("the calendar, the last two weeks", f"{len(days)} session days")
    check(len(days) > 0, "the calendar lists session days")
    past = [r for r in days if eleven(r) + 60 < NOW]
    if not past:
        print("no past session on the calendar"); sys.exit(1)
    # 11:00–11:01 ET of the last session: the opening minute prints over 1000
    # trades in one second, past IB's paging, and over the quote cap.
    at = eleven(past[-1])
    span = f"symbols=equity:AAPL&from={at}&to={at + 60}"
    twice(f"AAPL quotes {past[-1]['date']} 11:00–11:01 ET", "quotes", span,
          lambda b: count(b) > 0 and all(at * 10**9 <= r["ts_init"] < (at + 60) * 10**9 for r in b.rows),
          timeout=600, stored=False)
    twice(f"AAPL trades {past[-1]['date']} 11:00–11:01 ET", "trades", span,
          lambda b: count(b) > 0 and all(r.get("price") for r in b.rows), timeout=600, stored=False)
    twice("search AAPL", "search", "class=equity&search=AAPL",
          lambda b: any(r.get("symbol") == "AAPL" for r in b.rows))
    twice("the AAPL instrument", "instrument", "symbols=equity:AAPL",
          lambda b: wirearrow.props(row_of(b)).get("conid") is not None and row_of(b).get("tick_size") is not None)
    day = lambda t: 240 <= et_minute(t) < 1200
    for session, holds, says in (
            ("extended", lambda ts: all(day(t) for t in ts), "extended bars lie in 04:00–20:00 ET"),
            ("24h", lambda ts: any(not day(t) for t in ts), "24h bars reach the night, before 04:00 or from 20:00 ET")):
        st, body = bars("1m", session)
        times = starts(body)
        step(f"AAPL 1m session={session}", f"{st} source {src(body)} count {count(body)}",
             f"first {times[:1]} last {times[-1:]}")
        check(st == 200 and count(body) > 0 and holds(times), says)

    st, body = post("/verb/desks/new", {"name": f"ibkr walk {NOW}"})
    desk = body.get("desk") if isinstance(body, dict) else None
    step("a desk", f"{st} {body}")
    check(bool(desk), "a desk is made")
    name = "daily split-dividend-spinoff, a year"
    st, body = post("/fetch", {"desk_id": desk, "symbols": "equity:AAPL", "provider": "ibkr", "timeframe": "D",
                                         "from": NOW - 365 * 86400, "adjustment": "split-dividend-spinoff"},
                    timeout=600)
    step(f"fetch AAPL {name}", f"{st} {json.dumps(body)[:400]}")
    landed = isinstance(body, dict) and (body.get("cached") or (body.get("provider") == "ibkr"
                                                               and body.get("rows", 0) > 0))
    check(st == 200 and bool(landed), f"{name} lands off ibkr (or is already cached)")

elif phase == "parity":
    parity()

elif phase == "future":
    ibkr_tier = lambda: (((get("/read/link")[1].get("venues") or {}).get("ibkr") or {}).get("tier"))
    step("link.venues.ibkr.tier before", f"{ibkr_tier()}")
    read = lambda product, words, timeout=120: get(
        f"/get/{product}?provider=ibkr&{words}", timeout=timeout)

    def record(name, st, body):
        """Any answer but the hard checks' is paper's: a 162/354/10089
        refusal in IB's words, never a failure."""
        print(f"    RECORD · {name} {st} source {src(body)}: {show(body)}")

    st, body = read("search", "class=future&search=MNQ")
    rows = rows_of(body)
    step("search MNQ off ibkr", f"{st} {json.dumps(rows[:3], default=str)[:600]}")
    check(st == 200 and len(rows) >= 1, "search lists MNQ's contracts")
    if not rows:
        print(f"\nFAIL · future: no contract listed"); sys.exit(1)
    FRONT = rows[0]["symbol"]
    st, body = read("instrument", f"symbols=future:{FRONT}")
    inst = row_of(body)
    step(f"the {FRONT} instrument", f"{st} multiplier {multiplier(inst)} expiry_date {inst.get('expiry_date')} "
         f"exchange {inst.get('exchange')} trading_class {wirearrow.props(inst).get('trading_class')}")
    check(st == 200 and multiplier(inst) == Decimal("2") and bool(inst.get("expiry_date")),
          f"{FRONT} reads multiplier 2 and an expiry")

    def future_bars(symbol, tf):
        return read("bars", f"symbols=future:{urllib.parse.quote(symbol)}&timeframe={tf}&from={NOW - WEEK}&to={NOW}", 300)

    for symbol, tf in ((FRONT, "D"), (FRONT, "1m")):
        st1, b1 = future_bars(symbol, tf)
        st2, b2 = future_bars(symbol, tf)
        step(f"{symbol} {tf} off ibkr, twice", f"first {st1} source {src(b1)} count {count(b1)}",
             f"second {st2} source {src(b2)} count {count(b2)}")
        record(f"{symbol} {tf} first", st1, b1)
        record(f"{symbol} {tf} second", st2, b2)
    st, body = future_bars("@MNQ", "D")
    step("@MNQ D off ibkr", f"{st} source {src(body)} count {count(body)}")
    record("@MNQ D", st, body)
    st, body = read("quotes", f"symbols=future:{FRONT}")
    step(f"the {FRONT} now quote", f"{st}")
    record("quotes", st, body)
    st, body = read("statistics", f"symbols=future:{FRONT}")
    step(f"{FRONT} statistics (open interest)", f"{st}")
    record("statistics", st, body)
    day = datetime.now(ET).date() - timedelta(days=1)
    while day.weekday() >= 5: day -= timedelta(days=1)
    at = int(datetime(day.year, day.month, day.day, 11, 0, tzinfo=ET).timestamp())
    st, body = read("trades", f"symbols=future:{FRONT}&from={at}&to={at + 60}", 600)
    step(f"{FRONT} trades {day} 11:00–11:01 ET", f"{st} count {count(body)}")
    record("trades", st, body)
    st, body = read("quotes", f"symbols=future:{FRONT}&hold=5000&limit=5", 30)
    step(f"{FRONT} quotes hold=5000", f"{st} lapsed {lapsed_of(body)}")
    record("quotes live", st, body)

    link = get("/read/link")[1]
    prior = ((link.get("prefer") or {}).get("data") or {}).get("future") or []
    chart = chart_of("future")
    view = get(f"/read/{chart}/view")[1]
    view = view if isinstance(view, dict) else {}
    try:
        post("/verb/link/prefer", {"kind": "data", "class": "future", "value": ["ibkr"]})
        post(f"/verb/{chart}/set_symbol", {"pane_id": 1, "symbol": f"future:{FRONT}"})
        post(f"/verb/{chart}/set_timeframe", {"pane_id": 1, "timeframe": "1m"})
        frames = bar_frames(f"future:{FRONT}", 15)
        hub = get("/read/data/hub")[1]
        hub = hub.get("hub") if isinstance(hub, dict) else hub
        ours = [r for r in hub or [] if isinstance(r, dict) and r.get("provider") == "ibkr"]
    finally:
        post("/verb/link/prefer", {"kind": "data", "class": "future", "value": prior})
        if view.get("symbol"):
            post(f"/verb/{chart}/set_symbol", {"pane_id": 1, "symbol": view["symbol"]})
        if view.get("timeframe"):
            post(f"/verb/{chart}/set_timeframe", {"pane_id": 1, "timeframe": view["timeframe"]})
    step(f"{FRONT} 1m on the chart, 15 s", f"frames {len(frames)}",
         f"restored prefer {prior}, pane 1 {view.get('symbol')} {view.get('timeframe')}")
    print(f"    RECORD · {len(frames)} frames; data/hub ibkr rows {json.dumps(ours)[:400]}")
    if (ibkr_tier() or {}).get("future") in ("delayed", "refused"):
        check(not ours, f"tier {ibkr_tier()['future']}: no ibkr upstream is opened")
    step("link.venues.ibkr.tier after", f"{ibkr_tier()}")

elif phase == "optdata":
    def opt(name, product, words, shape, timeout=120):
        """One read off ibkr: a 5xx or a malformed 200 fails; any other
        answer is paper's, recorded."""
        st, body = get(f"/get/{product}?provider=ibkr&{words}", timeout=timeout)
        step(name, f"{st} source {src(body)} {show(body)}")
        if st >= 500 or st == 200:
            check(st == 200 and isinstance(body, (dict, Arrow)) and shape(body), f"{name}: a well-formed 200")
        else:
            print(f"    RECORD · {name} refused {st}: {show(body, 300)}")
        return st, body if isinstance(body, (dict, Arrow)) else {}

    rows = lambda b: isinstance(b, Arrow) or isinstance(b.get("rows"), list)
    st, found = opt("search AAPL, class option", "search", "class=option&search=AAPL", rows)
    aapl = wirearrow.props(next((r for r in rows_of(found) if r.get("symbol") == "AAPL"), {}))
    step("AAPL lists options", f"derivative_security_types {aapl.get('derivative_security_types')}")
    if st == 200:
        check("OPT" in (aapl.get("derivative_security_types") or []), "AAPL reads OPT")

    frame = lambda b: isinstance(b, Arrow) and isinstance((b.meta.get("expiries") or {}).get("equity:AAPL"), list)
    st, chain = opt("the AAPL chain frame", "chains", "symbols=equity:AAPL&dte_from=30&strikes=1&right=call", frame)
    st2, again = opt("the AAPL chain frame, again", "chains", "symbols=equity:AAPL&dte_from=30&strikes=1&right=call",
                     frame)
    if st2 == 200:
        check(src(again) == "cache", "the frame answers source cache the second time")
    later = [e["expiry"] for e in (chain.meta.get("expiries") or {}).get("equity:AAPL", [])] if isinstance(chain, Arrow) else []
    if len(later) < 3:
        print(f"no three expiries 30 days out ({later}); nothing further to read"); sys.exit(1 if fails else 0)
    first, expiry = later[0], later[2]

    st, calls = opt(f"AAPL calls {expiry}", "chains", f"symbols=equity:AAPL&expiry={expiry}&right=call", frame,
                    timeout=300)
    contracts = calls.rows if isinstance(calls, Arrow) else []
    step(f"AAPL calls {expiry}: {len(contracts)} rows",
         f"quoted {sum(1 for c in contracts if c.get('ts'))}, with delta {sum(1 for c in contracts if c.get('delta'))}")
    if st == 200:
        check(len(contracts) <= 20, "at most 20 contracts without a strikes word")
    spot = ((calls.meta.get("spot") or {}).get("equity:AAPL") if isinstance(calls, Arrow) else None)
    last = float(spot) if spot else None
    pick = min(contracts, key=lambda c: abs(float(c["strike"]) - last), default=None) if last else None
    if not pick:
        print(f"no contract near the spot ({last}); nothing further to read"); sys.exit(1 if fails else 0)
    occ, anchor = pick["contract"], pick.get("mid")
    record = walk_record()
    record["optdata"] = {"occ": occ, "expiry": expiry, "strike": float(pick["strike"]),
                         "anchor": float(anchor) if anchor else None, "spot": last,
                         "strikes": sorted(float(c["strike"]) for c in contracts), "at_utc": NOW}
    save_record(record)
    step(f"the contract: {occ}", f"mid {anchor}, written to {RECORD_PATH}")

    opt(f"{occ} now quote", "quotes", f"symbols=option:{occ}",
        lambda b: isinstance(b, Arrow) and any(r["symbol"] == occ and (r["bid"] is not None or r["ask"] is not None)
                                               for r in b.rows))
    st, inst = opt(f"{occ} instrument", "instrument", f"symbols=option:{occ}", rows)
    if st == 200:
        check(multiplier(row_of(inst)) == Decimal("100"), "multiplier 100")

    past = [r for r in sessions(NOW - 2 * WEEK, NOW - 86400) if eleven(r) + 60 < NOW]
    if past:
        at = eleven(past[-1])
        for product in ("quotes", "trades"):
            opt(f"{occ} {product} {past[-1]['date']} 11:00–11:01 ET", product,
                f"symbols=option:{occ}&from={at}&to={at + 60}",
                lambda b: taken_within(b, at, at + 60), timeout=600)
        st, body = post("/verb/desks/new", {"name": f"ibkr optdata {NOW}"})
        desk = body.get("desk") if isinstance(body, dict) else None
        step("a desk", f"{st} {body}")
        check(bool(desk), "a desk is made")
        session = past[-1]["open_utc"]
        for name, ask in (("1m, the last session", {"timeframe": "1m", "from": session, "to": session + 390 * 60}),
                          ("D, a month", {"timeframe": "D", "from": NOW - 30 * 86400})):
            st, body = post("/fetch", {"desk_id": desk, "symbols": f"option:{occ}",
                                                 "provider": "ibkr", **ask}, timeout=600)
            step(f"fetch {occ} {name}", f"{st} {json.dumps(body)[:400]}")
            if st >= 500 or st == 200:
                check(st == 200 and isinstance(body, dict), f"{name}: a well-formed 200")
            else:
                print(f"    RECORD · /fetch {name} refused {st}: {json.dumps(body)[:300]}")
    else:
        step("tick history and fetches", "no past session on the calendar: RECORD · skipped")

    live = lambda b: src(b) == "live" and bool(rows_of(b))
    for name, words in ((f"{occ} quotes hold=5000", f"symbols=option:{occ}&hold=5000&limit=5"),
                        (f"AAPL calls {expiry} hold=5000",
                         f"symbols=equity:AAPL&expiry={expiry}&right=call&hold=5000&limit=100")):
        product = "quotes" if name.startswith(occ) else "chains"
        st, body = opt(name, product, words, live, timeout=30)
        if st == 200:
            print(f"    RECORD · {len(rows_of(body))} rows")

    st, wide = opt(f"AAPL chain {first}..{expiry}", "chains",
                   f"symbols=equity:AAPL&expiry_from={first}&expiry_to={expiry}&strikes=all", frame, timeout=600)
    step(f"AAPL chain {first}..{expiry}", f"{count(wide)} rows" if st == 200
         else f"refused {st}: {show(wide, 300)}")
    if st == 200:
        check(count(wide) <= 200, "at most the 200 budget")
    elif st == 400:
        check("200 budget" in json.dumps(wide), "an over-budget range is refused by name")

    # The kernel reads an unset class as `[]`, so restoring the value
    # read restores the file's meaning exactly; no value read, nothing is set.
    option_prefer = lambda: ((get("/read/link")[1].get("prefer") or {}).get("data") or {}).get("option")
    prior = option_prefer()
    if prior is None:
        step(f"/ws/market {occ}:1m", "link.prefer.data.option unread: RECORD · skipped, prefer untouched")
    else:
        try:
            post("/verb/link/prefer", {"kind": "data", "class": "option", "value": ["ibkr"]})
            frames = bar_frames(f"option:{occ}", 30)
        finally:
            post("/verb/link/prefer", {"kind": "data", "class": "option", "value": prior})
        step(f"/ws/market {occ}:1m, 30 s", f"frames {len(frames)} {json.dumps(frames[:2])[:300]}",
             f"prefer option was {prior}, now {option_prefer()}")
        check(option_prefer() == prior, "link.prefer.data.option is restored to its prior value")
        print(f"    RECORD · {occ} live bars: {len(frames)} frames in 30 s"
              + (" (paper streams no option bars on an unprobed tier)" if not frames else ""))

elif phase == "option":
    acct, record = account(), walk_record()
    opt = record["optdata"]
    occ, expiry, strike, anchor, under = (opt["occ"], opt["expiry"], opt["strike"], opt["anchor"],
                                          float(opt["spot"]))
    market_on = os.environ.get("WALK_MARKET") == "1"
    today = datetime.now(ET).date().isoformat()
    placed = []  # every intent this phase placed, cancelled on any exit

    def held(symbol):
        return next((p for p in get(f"/read/trading/{acct}/account")[1].get("positions") or []
                     if p.get("symbol") == symbol and float(p.get("net") or 0) != 0), None)

    def filled_at(symbol):
        fills = get(f"/read/trading/{acct}/fills")[1]
        return next((float(f["price"]) for f in reversed(fills if isinstance(fills, list) else [])
                     if spelled(f) == symbol and f.get("price")), None)

    try:
        # A past run's exercise lands 100 shares at IB's cutoff: exactly those are sold, never the row's size.
        done = record.get("exercised")
        if done and not market_on:
            step("the exercise record", f"{done}: WALK_MARKET unset, nothing sold")
        elif done and not in_rth():
            step("the exercise record", f"{done}: SKIP · outside 09:30–16:00 ET, the record stays")
        elif done:
            net = float((held("AAPL") or {}).get("net") or 0)
            if done["date"] >= today or net < 100:
                step("the exercise record", f"RECORD · exercised {done['date']}, AAPL net {net}: "
                                            "the shares have not landed, nothing sold, the record stays")
            else:
                sell = order(EQUITY("AAPL"), "Sell", "100", entry="Market")
                st, body, new = place_on(acct, placed, "equity", "Market Sell 100 AAPL (the exercise)", sell)
                final, why = ended_on(acct, new)
                step(f"Market Sell the 100 AAPL {done['occ']} landed", f"AAPL net before {net}", f"place {st} {body}",
                     f"final {final}: {why}", f"fill {filled_at('AAPL')}")
                check(st == 202 and final == "Filled", "the exercise's 100 shares sell")
                if final == "Filled":
                    del record["exercised"]
                    save_record(record)

        if anchor is None:
            step(f"the contract {occ}", "RECORD · no price anchor"); raise Done
        build_echo()

        def tick(p):
            """AAPL options quote in pennies under $3, nickels at or above."""
            unit = 0.01 if p < 3 else 0.05
            return max(0.01, round(round(p / unit) * unit, 2))

        px = lambda k: f"{tick(anchor * k):.2f}"
        at_ref = f"{anchor:.2f}"
        iso = lambda t: t.strftime("%Y-%m-%dT%H:%M:%SZ")
        now = datetime.now(timezone.utc)

        def leg_of(k, side="Buy", effect="Open"):
            return {"instrument": {"Option": {"root": "AAPL", "expiry": expiry, "strike": plain(k), "right": "Call"}},
                    "side": side, "effect": effect, "ratio": 1}

        def single(exec_, tif="Day", leg=None, **more):
            leg = leg or leg_of(strike)
            return order(leg["instrument"], leg["side"], "1", tif, exec_, effect=leg["effect"], **more)

        def rest(name, kind, echo=False, after=None, ref=at_ref, door=False):
            """Place, read (IB's open-order echo when `echo`, then every member gone after the cancel),
            `after(new, rows)` while it rests, cancel. Paper's refusal is a RECORD line; `door`, a hedged
            or active-window step, also records a 409/422 at the door or a 202 whose row lists Rejected
            by the gate (no venue `why`)."""
            st, body, new = place_on(acct, placed, "option", name, kind, ref)
            if door and st in (409, 422) and new is None:
                step(f"{name}: place", f"anchor {anchor}, kind {json.dumps(kind)}", f"place {st} {body}")
                print(f"    RECORD · {name} refused at the door: {body}")
                return None
            if door and st == 202 and (new or {}).get("state") == "Rejected" and not new.get("why"):
                step(f"{name}: place", f"anchor {anchor}, kind {json.dumps(kind)}", f"place {st} {body}",
                     f"row {json.dumps(new)[:500]}")
                print(f"    RECORD · {name} refused at the gate: {new.get('answer')}")
                return "Rejected"
            state = (new or {}).get("state")
            rows = echo_rows(new["intent_id"])[0] if echo and state == "Acked" else {}
            more = after(new, rows) if after and state == "Acked" else []
            cst, cbody = post(f"/verb/trading/{acct}/orders/{new['intent_id']}/cancel") if new else (None, None)
            final, why = ended_on(acct, new)
            left, until = {}, time.time() + 5
            while echo and new:
                left = echo_rows(new["intent_id"], listed=False)[0]
                if not left or time.time() > until:
                    break
                time.sleep(1)
            step(f"{name}: place, read, cancel", f"anchor {anchor}, kind {json.dumps(kind)}", f"place {st} {body}",
                 f"row {json.dumps(new)[:500]}", *rows.values(), *more, f"cancel {cst} {cbody}",
                 f"final {final}: {why}", *([f"open after the cancel {list(left)}"] if echo else []))
            check(st == 202, f"{name} is routed to {acct}")
            if state in ("Rejected", None) or final == "Rejected":
                print(f"    RECORD · {name} refused: {why or body}")
            check(final in ("Canceled", "Rejected"), f"{name} ends Canceled or Rejected (ended {final}: {why})")
            if echo:
                check(not left, f"{name}: no member left open on IB ({list(left)})")
            return state

        def preview(name, kind, ref=at_ref):
            st, body = post("/verb/trading/orders/option/preview",
                            {"kind": kind, "account": acct, "live": False, "ref_price": ref})
            venue = body.get("venue") if isinstance(body, dict) else None
            venue = venue if isinstance(venue, dict) else {}
            step(f"preview {name} (what_if)", f"{st} commission {venue.get('commission')} warnings {venue.get('warnings')}",
                 f"raw {json.dumps(venue.get('raw'))[:800]}")
            check(st == 200 and bool(venue), f"preview {name} answers")
            if venue.get("error") or venue.get("unsupported"):
                print(f"    RECORD · preview {name} refused: {venue.get('error') or venue.get('unsupported')}")

        lim = {"Limit": px(0.5)}
        preview("Limit 0.5x", single(lim))

        # Taji's own guard: a word IB takes on STK alone, or an equity algo, never reaches IB.
        for name, c, words in [
                ("discretionary_price 0.05", {"discretionary_price": "0.05"}, "STK"),
                ("show_only 1", {"show_only": "1"}, "STK"),
                ("algo adaptive", {"algo": {"strategy": "adaptive", "priority": "normal"}},
                 "equities")]:
            st, body, new = place_on(acct, placed, "option", name, single(lim, constraints=c), at_ref)
            step(f"Limit 0.5x {name}: refused by Taji, never sent", f"place {st} {body}")
            check(st in (409, 422) and new is None and words in json.dumps(body),
                  f"{name} is refused at the door naming {words}")

        def reprice(new, rows):
            to = px(0.55)
            rst, rbody = post(f"/verb/trading/{acct}/orders/{new['intent_id']}/reprice", {"price": to, "live": False})
            moved = wait_for(lambda: float((order_row(acct, new["intent_id"]) or {}).get("limit_now") or 0)
                             == float(to), 30)
            print(f"    RECORD · supports_replace(Option): reprice {rst} {rbody}, limit_now "
                  f"{'moved to ' + to if moved else 'unmoved'}")
            check(bool(moved), f"the Gtc reprices to {to} in place")
            return [f"reprice {rst} {rbody}"]

        for name, kind, after in [
                ("Limit Day 0.5x", single(lim), None),
                ("Limit Gtc 0.6x, reprice to 0.55x", single({"Limit": px(0.6)}, "Gtc"), reprice),
                ("Stop 1.5x", single({"Stop": px(1.5)}), None),
                ("StopLimit 1.5x/1.55x", single({"StopLimit": {"stop": px(1.5), "limit": px(1.55)}}), None),
                ("TrailingStop percent 50", single({"TrailingStop": {"Percent": "50"}}), None),
                (f"Limit 0.5x Gtd {iso(now + timedelta(hours=2))}",
                 single(lim, {"Gtd": iso(now + timedelta(hours=2))}), None),
                ("Limit 0.5x Ioc", single(lim, "Ioc"), None),
                ("Limit 0.5x Fok", single(lim, "Fok"), None),
                ("Limit 0.5x Dtc", single(lim, "Dtc"), None),
                ("Limit 0.5x session extended", single(lim, session="extended"), None)]:
            rest(name, kind, after=after)

        def vol_rule(new, rows):
            line = rows.get(new["intent_id"], "")
            lmt = re.search(r" lmt Some\(([-\d.e]+)\)", line)
            lmt = float(lmt.group(1)) if lmt else None
            vol = re.search(r" vol (\S+)", line)
            print(f"    RECORD · IB echoes volatility {vol.group(1) if vol else None} for 0.01")
            if lmt is not None and lmt > 0.7 * anchor:
                post(f"/verb/trading/{acct}/orders/{new['intent_id']}/cancel")
                print(f"    RECORD · VOL limit {lmt} above the resting rule")
            return [f"IB's computed limit {lmt} (resting rule ≤ {0.7 * anchor:.2f})"]

        hedge_range = {"lower": f"{under * 0.5:.2f}", "upper": f"{under * 1.5:.2f}"}
        for name, vol in [
                ("VOL 0.01 annual", {"volatility": "0.01", "per": "annual"}),
                ("VOL 0.01 annual continuous nbbo range hedge market",
                 {"volatility": "0.01", "per": "annual", "continuous": True, "reference": "nbbo",
                  "stock_range": hedge_range, "hedge": {"exec": "Market"}})]:
            kind = single({"Vol": vol})
            if rest(name, kind, echo=True, after=vol_rule, door="hedge" in vol) in ("Rejected", None):
                preview(f"{name}, the unit off the what-if", kind)

        activate = [{"symbol": "AAPL", "predicate": "Gte", "price": f"{under * 2:.2f}", "join": "And"}]
        for name, c, tif in [
                ("block", {"block": True}, "Day"),
                ("delta_hedge", {"delta_hedge": True}, "Day"),
                ("algo balance_impact_risk", {"algo": {"strategy": "balance_impact_risk", "max_volume_share": "0.1",
                                                      "risk_aversion": "neutral", "force_completion": False}}, "Day"),
                ("algo min_impact", {"algo": {"strategy": "min_impact", "max_volume_share": "0.1"}}, "Day"),
                ("activate AAPL gte 2x last", {"activate": activate}, "Day"),
                (f"activate_at {iso(now + timedelta(hours=1))}", {"activate_at": iso(now + timedelta(hours=1))}, "Day"),
                ("trigger last", {"trigger": "last"}, "Day"),
                ("rules_cancel rules_outside_rth on AAPL gte 2x last",
                 {"activate": activate, "rules_cancel": True, "rules_outside_rth": True}, "Day"),
                ("peg best offset amount 0.05", {"peg": "best", "peg_offset": {"Amount": "0.05"}}, "Day"),
                ("min_qty 1", {"min_qty": 1}, "Day"),
                ("not_held", {"not_held": True}, "Day"),
                ("Gtc active now +1 h", {"active": {"start": iso(now), "end": iso(now + timedelta(hours=1))}}, "Gtc"),
                ("inactive", {"inactive": True}, "Day"),
                ("randomize_size randomize_price", {"randomize_size": True, "randomize_price": True}, "Day"),
                ("sweep_to_fill", {"sweep_to_fill": True}, "Day"),
                ("scale level 1 increment 0.05", {"scale": {"level_size": 1, "increment": "0.05"}}, "Day")]:
            rest(f"Limit 0.5x {name}", single(lim, tif, constraints=c), echo=True,
                 door=bool(c.get("delta_hedge") or c.get("active")))

        rest("option bracket (entry 0.5x, tp 2x, stop 0.25x)", single(lim, exits=[tranche(px(2), px(0.25))]), echo=True)
        rest("option OTO (entry 0.5x, stop 0.25x)", single(lim, exits=[tranche(None, px(0.25))]), echo=True)

        above = [k for k in opt["strikes"] if k > strike]
        other = min(above) if above else max(k for k in opt["strikes"] if k < strike)
        width = abs(other - strike)
        bag = lambda net: {"Spread": {"legs": [{**leg, "instrument": ITEM(leg["instrument"])}
                                               for leg in (leg_of(strike), leg_of(other, "Sell"))],
                                      "qty": "1", "net": net, "tif": "Day"}}

        def one_row(new, rows):
            line = rows.get(new["intent_id"], "")
            check(" legs 2" in line, f"the BAG reads as one row with 2 combo legs ({line[-120:]})")
            return []

        rest(f"BAG vertical {strike}/{other} Debit 0.01 (cannot fill)", bag({"Debit": "0.01"}),
             echo=True, after=one_row, ref=None)
        preview(f"BAG vertical {strike}/{other} Debit 0.01", bag({"Debit": "0.01"}), ref=None)

        if not market_on:
            step("WALK_MARKET", "SKIP · unset: no fill, no exercise"); raise Done
        if not in_rth():
            step("WALK_MARKET", "SKIP · outside 09:30–16:00 ET"); raise Done

        chain = lambda words: get(f"/get/chains?provider=ibkr&symbols=equity:AAPL&expiry={expiry}"
                                  f"&right=call{words}", timeout=300)
        ask_of = lambda c: float(c["ask"]) if c.get("ask") else None
        st, body = chain("")
        near = body.rows if isinstance(body, Arrow) and st == 200 else []
        spot_now = (body.meta.get("spot") or {}).get("equity:AAPL") if near else None
        last_now = float(spot_now) if spot_now else under
        far = [c for c in near if float(c["strike"]) >= last_now]
        step(f"AAPL calls {expiry} now", f"near {st}: {len(near)} rows, spot {last_now}",
             f"at or above the spot: {len(far)} rows")

        def sell_flat(occ_now, k):
            st, body, new = place_on(acct, placed, "option", f"Market Sell 1 {occ_now}",
                                     single("Market", leg=leg_of(k, "Sell", "Close")))
            gone = wait_for(lambda: not held(occ_now), 60)
            step(f"Market Sell 1 {occ_now} to flat", f"place {st} {body}", f"row {json.dumps(new)[:300]}",
                 f"held now {json.dumps(held(occ_now))}")
            check(st == 202 and bool(gone), f"{occ_now} sells to flat")

        def buy(occ_now, k):
            """A market buy of one contract, which the kernel prices at its ask: the fill, or None."""
            st, body, new = place_on(acct, placed, "option", f"Market Buy 1 {occ_now}", single("Market", leg=leg_of(k)))
            final, why = ended_on(acct, new)
            fill = filled_at(occ_now) if final == "Filled" else None
            step(f"Market Buy 1 {occ_now}", f"place {st} {body}", f"row {json.dumps(new)[:300]}",
                 f"final {final}: {why}", f"fill {fill}")
            check(st == 202 and final == "Filled", f"the market buy of {occ_now} fills")
            return fill

        def gated(word, occ_now, ask):
            """True only when WALK_EXERCISE_<word> names exactly the contract picked now."""
            said = os.environ.get(f"WALK_EXERCISE_{word}")
            if not said:
                step(f"{word} exercise, dry", f"{word} candidate {occ_now} ask {ask}")
                return False
            if said != occ_now:
                step(f"{word} exercise", f"RECORD · WALK_EXERCISE_{word}={said} is not the candidate {occ_now} "
                                        f"ask {ask}: nothing sent")
                return False
            if record.get("exercised"):
                step(f"{word} exercise", f"RECORD · an exercise is already recorded ({record['exercised']}): "
                                        "nothing sent")
                return False
            return True

        def exercise(word, occ_now):
            st, body = post(f"/verb/trading/{acct}/positions/{occ_now}/exercise", {"action": "exercise", "live": False})
            step(f"{word} exercise {occ_now}", f"{st} {body}")
            print(f"    RECORD · {word} exercise answered {st}: {body}")
            if st == 200:
                record["exercised"] = {"occ": occ_now, "qty": 1, "date": today, "shares": 100}
                save_record(record)
                print(f"    RECORD · written to {RECORD_PATH}; IB books it at its cutoff, the 100 shares land after "
                      "17:30 ET and the next `option` run under WALK_MARKET=1 sells them")
            return st == 200

        cheap = min(((a, c) for c in far if (a := ask_of(c)) and a >= 0.20),
                    key=lambda t: t[0], default=None)
        if not cheap:
            step("the cheapest call", "RECORD · no contract at or above 0.20")
        else:
            ask, c = cheap
            otm = c["contract"]
            fill = buy(otm, c["strike"])
            pos = held(otm)
            step(f"positions {otm}", f"{json.dumps(pos)}", f"fill {fill}")
            check(bool(pos) and fill is not None and abs(float(pos.get("basis") or 0) - fill) <= 0.05,
                  f"{otm} reads a per-share basis near the fill {fill}")
            if pos:
                st, body = post(f"/verb/trading/{acct}/positions/{otm}/exercise",
                                {"action": "do_not_exercise", "live": False})
                step(f"do_not_exercise {otm}", f"{st} {body}")
                print(f"    RECORD · DNE answered {st}: {body}")
                paid = fill or ask
                rest(f"option OCO on {otm} (tp 3x, stop 0.5x the fill)",
                     single(None, leg=leg_of(c["strike"], "Sell", "Close"),
                            exits=[tranche(f"{tick(paid * 3):.2f}", f"{tick(paid * 0.5):.2f}")]),
                     echo=True, ref=f"{paid:.2f}")
                if not (gated("OTM", otm, ask) and exercise("OTM", otm)):
                    sell_flat(otm, c["strike"])

        itm = max((c for c in near if float(c["strike"]) < last_now),
                  key=lambda c: float(c["strike"]), default=None)
        if not itm:
            step("the ITM call", f"RECORD · no call strike below the spot {last_now}")
        elif gated("ITM", itm["contract"], ask_of(itm)):
            if buy(itm["contract"], itm["strike"]) is not None and not exercise("ITM", itm["contract"]):
                sell_flat(itm["contract"], itm["strike"])
    except Done:
        pass
    finally:
        step("option phase exit: cancel what it placed")
        check(bool(cancel_working(acct, placed)), "no ibkr order is left working")

elif phase == "live":
    if not in_rth():
        print("SKIP · live: outside 09:30–16:00 ET"); sys.exit(0)
    link = get("/read/link")[1]
    tier = (((link.get("venues") or {}).get("ibkr") or {}).get("tier") or {}).get("equity")
    step("the equity tier", f"link.venues.ibkr.tier.equity {tier}")

    def live(product):
        st, body = get(f"/get/{product}?provider=ibkr&symbols=equity:AAPL&hold=5000&limit=5&session=24h", timeout=30)
        rows, lapsed = rows_of(body), lapsed_of(body)
        step(f"AAPL {product} hold=5000 ({tier})", f"status {st} source {src(body)}", f"lapsed {lapsed}",
             f"rows {json.dumps(rows, default=str)[:400]}",
             *([] if st == 200 else [f"body {json.dumps(body, default=str)[:300]}"]))
        return st, body, rows, lapsed

    if tier in ("realtime", "delayed"):
        st, body, rows, _ = live("quotes")
        check(st == 200 and src(body) == "live" and bool(rows), "quotes stream rows, source live")
    else:
        step("quotes", f"SKIP · tier {tier}")
    if tier == "realtime":
        st, body, rows, _ = live("trades")
        check(st == 200 and src(body) == "live" and bool(rows), "trades stream prints, source live")
        # Without an L2 subscription the book lapses in IB's words: record them.
        st, body, rows, lapsed = live("depth")
        check(st == 200 and src(body) == "live" and (bool(rows) or bool(lapsed)), "depth streams rows or lapses")
    else:
        step("trades and depth", f"SKIP · tier {tier}")

    prior = ((link.get("prefer") or {}).get("data") or {}).get("equity") or []
    chart = chart_of("equity")
    view = get(f"/read/{chart}/view")[1]
    view = view if isinstance(view, dict) else {}
    try:
        post("/verb/link/prefer", {"kind": "data", "class": "equity", "value": ["ibkr"]})
        post(f"/verb/{chart}/set_symbol", {"pane_id": 1, "symbol": "equity:AAPL"})
        post(f"/verb/{chart}/set_timeframe", {"pane_id": 1, "timeframe": "1m"})
        frames = bar_frames("equity:AAPL", 70)
        hub = get("/read/data/hub")[1]
        hub = hub.get("hub") if isinstance(hub, dict) else hub
        ours = [r for r in hub or [] if isinstance(r, dict) and r.get("provider") == "ibkr"]
    finally:
        post("/verb/link/prefer", {"kind": "data", "class": "equity", "value": prior})
        if view.get("symbol"):
            post(f"/verb/{chart}/set_symbol", {"pane_id": 1, "symbol": view["symbol"]})
        if view.get("timeframe"):
            post(f"/verb/{chart}/set_timeframe", {"pane_id": 1, "timeframe": view["timeframe"]})
    first_s = next((at for at, _ in frames), None)
    step("AAPL 1m on the chart, 70 s", f"frames {len(frames)}, first live rows at {first_s} s",
         f"data/hub {json.dumps(hub)[:400]}",
         f"restored prefer {prior}, pane 1 {view.get('symbol')} {view.get('timeframe')}")
    if tier == "realtime":
        check(bool(ours), "data/hub holds an ibkr upstream")
        check(first_s is not None, "a live bar off ibkr")
    elif tier in ("delayed", "refused"):
        # The hub refuses bars on these tiers; the chart reads a delayed
        # refusal as Delayed, and no upstream opens.
        check(not ours, f"tier {tier}: no ibkr upstream is opened")

elif phase == "account":
    acct = account()
    for read, ok in (("activities", lambda b: isinstance(b.get("rows"), list)),
                     ("configurations", lambda b: "AccountType" in b),
                     ("realized_pnl", lambda b: isinstance(b.get("positions"), list))):
        st, body = get(f"/read/trading/{acct}/{read}")
        step(f"trading/{acct}/{read}", f"{st} {json.dumps(body)[:400]}")
        # Paper sent no P&L frame in 10 s after 17:00 ET (502, 2026-09-30); in RTH it is a FAIL.
        if read == "realized_pnl" and st == 502 and "no frame" in json.dumps(body) and not in_rth():
            print(f"    RECORD · {read} outside 09:30–16:00 ET: {st} {body}")
        else:
            check(st == 200 and isinstance(body, dict) and ok(body), f"{read} reads off the Gateway")
        check(not re.search(r"\bDU\d{5,}\b", json.dumps(body)), f"{read} carries no account number")
    node = get(f"/read/trading/{acct}/account")[1]
    step("account.clock and account.routes", f"clock {node.get('clock')}", f"routes {json.dumps(node.get('routes'))[:300]}")
    check(isinstance(node.get("clock"), dict) and "is_open" in node["clock"], "account.clock reads the venue's clock")
    check(any(r.get("id") == "SMART" for r in node.get("routes") or []), "account.routes leads with SMART")

elif phase == "order":
    acct, last = account(), last_close()
    placed = []  # every intent this phase placed, cancelled on any exit
    try:
        px = lambda k: f"{last * k:.2f}"
        ET_NOW = datetime.now(ET)

        def equity(exec_, tif="Day", side="Buy", qty="1", **more):
            return order(EQUITY("AAPL"), side, qty, tif, exec_, **more)

        def undeclared(name, at, c, words):
            """A constraint word the row's adapter does not declare: Taji refuses it by
            name before any venue call, so the row reads Rejected with Taji's words
            and never works; one that did is cancelled here and FAILs."""
            st, body, new = place(name, equity({"Limit": px(0.5)}, constraints=c), at)
            state, answer = (new or {}).get("state"), (new or {}).get("answer") or ""
            if state in WORKING:
                post(f"/verb/trading/{at}/orders/{new['intent_id']}/cancel")
            step(f"{name}: refused by Taji, never sent", f"place {st} {body}", f"row {json.dumps(new)[:500]}")
            check(st == 202, f"{name} is routed to {at}")
            check(state == "Rejected" and f"{at} does not hold {words}" in answer,
                  f"{name} reads Rejected, `{at} does not hold {words}` (read {state}: {answer})")

        # The declaration guard, before any venue step.
        undeclared("Limit 0.5x all_or_none on taji_sim", "taji_sim", {"all_or_none": True}, "all_or_none")
        undeclared("Limit 0.5x add_liquidity book_only", acct, {"add_liquidity": True, "book_only": True},
                   "add_liquidity, book_only")

        # The base shapes.
        for name, exec_, tif in [("Limit Day", {"Limit": px(0.5)}, "Day"),
                                 ("Limit Gtc", {"Limit": px(0.6)}, "Gtc"),
                                 ("Stop Day", {"Stop": px(1.5)}, "Day"),
                                 ("StopLimit Day", {"StopLimit": {"stop": px(1.5), "limit": px(1.55)}}, "Day")]:
            rest_and_cancel(name, equity(exec_, tif))

        # Every equity shape Taji has a word for.
        rest_and_cancel("TrailingStop amount 50 % Sell", equity({"TrailingStop": {"Amount": px(0.5)}}, side="Sell"))
        rest_and_cancel("TrailingStop percent 50 % Sell", equity({"TrailingStop": {"Percent": "50"}}, side="Sell"))
        rest_and_cancel("Loc 0.5x", equity({"Loc": px(0.5)}), measured=True)
        if et_minute(time.time()) >= 9 * 60 + 28:
            step("Loo 0.5x", "SKIP · after 09:28 ET")
        else:
            rest_and_cancel("Loo 0.5x", equity({"Loo": px(0.5)}), measured=True)
        tomorrow = (ET_NOW.date() + timedelta(days=1)).isoformat()
        rest_and_cancel(f"Limit Gtd {tomorrow}", equity({"Limit": px(0.5)}, {"Gtd": tomorrow}))
        # IB acks an IOC, then cancels it unfilled (or off hours holds it for the open): the final alone.
        rest_and_cancel("Limit Ioc", equity({"Limit": px(0.5)}, "Ioc"), expect=None)
        rest_and_cancel("Limit session extended", equity({"Limit": px(0.5)}, session="extended"))
        # Paper may refuse the 24h session; that refusal is the measurement.
        rest_and_cancel("Limit session 24h", equity({"Limit": px(0.5)}, session="24h"), measured=True)
        activate_at = datetime.fromtimestamp(time.time() + 3600, timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
        for name, c, measured in [
                ("all_or_none", {"all_or_none": True}, False),
                ("activate AAPL gte 1.5x", {"activate": [{"symbol": "AAPL", "predicate": "Gte", "price": px(1.5),
                                                          "join": "And"}]}, False),
                (f"activate_at {activate_at}", {"activate_at": activate_at}, False),
                ("route NYSE", {"route": "NYSE"}, True),
                # IB's display size is a multiple of the lot (201 at 1) and at most the order's (10020 at
                # 100), 2026-09-30: qty 1's refusal is the measurement.
                ("show_only 1", {"show_only": "1"}, True),
                ("non_display on ISLAND", {"non_display": True, "route": "ISLAND"}, True),
                ("discretionary_price 0.05", {"discretionary_price": "0.05"}, True),
                ("peg mid (cap 0.5x)", {"peg": "mid"}, True),
                ("peg best (cap 0.5x)", {"peg": "best"}, True)]:
            rest_and_cancel(f"Limit 0.5x {name}", equity({"Limit": px(0.5)}, constraints=c), measured)

        # The IB durations and the touched, trail-limit and auction shapes.
        def rest_reprice_cancel(name, kind, to, field):
            """Place, reprice `field` (`stop_now` or `limit_now`) through the wire's verb, cancel."""
            st, body, new = place(name, kind)
            state = (new or {}).get("state")
            rst = rbody = None
            if state == "Acked":
                rst, rbody = post(f"/verb/trading/{acct}/orders/{new['intent_id']}/reprice", {"price": to, "live": False})
            moved = state == "Acked" and wait_for(lambda: (row(new["intent_id"]) or {}).get(field) == to, 30)
            cancel(new)
            final, words = ended(new)
            step(f"{name}: place, reprice {field} -> {to}, cancel", f"last close {last:.2f}, kind {json.dumps(kind)}",
                 f"place {st} {body}", f"row {json.dumps(new)[:500]}", f"reprice {rst} {rbody}",
                 f"final {final}: {words}")
            check(st == 202, f"{name} is routed to {acct}")
            check(state == "Acked", f"{name} reads Acked (read {state}: {words})")
            check(bool(moved), f"{name} reprices {field} in place")
            check(final == "Canceled", f"{name} ends Canceled (ended {final}: {words})")

        rest_and_cancel("Limit 0.5x Dtc", equity({"Limit": px(0.5)}, "Dtc"), measured=True)
        # IB refuses an instant before the next open ("Order will be expired before market opens"):
        # noon ET of the next weekday session at least an hour off (a holiday is not skipped).
        noon = ET_NOW.replace(hour=12, minute=0, second=0, microsecond=0)
        while noon.weekday() >= 5 or noon < ET_NOW + timedelta(hours=1):
            noon += timedelta(days=1)
        at_noon = noon.astimezone(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
        rest_and_cancel(f"Limit 0.5x Gtd {at_noon}", equity({"Limit": px(0.5)}, {"Gtd": at_noon}), measured=True)
        rest_reprice_cancel("TrailingStopLimit percent 50 % offset 0.05 Buy",
                            equity({"TrailingStopLimit": {"trail": {"Percent": "50"}, "limit_offset": "0.05"}}),
                            px(1.55), "stop_now")
        rest_reprice_cancel("Mit 0.5x", equity({"Mit": px(0.5)}), px(0.45), "stop_now")
        rest_reprice_cancel("Lit trigger 0.5x limit 0.55x", equity({"Lit": {"trigger": px(0.5), "limit": px(0.55)}}),
                            px(0.52), "limit_now")

        # The conditions, triggers and flags, each read back off IB's own
        # open-order read (the reads-only gateway test). Every order is a buy limit 0.5x
        # or a sell stop 0.5x, so no condition holding can fill it.
        build_echo()

        def echo_of(intent_id):
            """IB's open-order read of the row keyed `intent_id`: its line and the words it echoes."""
            rows, err = echo_rows(intent_id)
            line = rows.get(intent_id)
            return (line, words_of(line)) if line else (err, [])

        # Paper's openOrder reads these back as defaults though they are sent (2026-09-30;
        # imbalance_only 2026-10-01).
        unechoed = ("randomize_size", "randomize_price", "discretionary_to_limit", "post_to_ats", "imbalance_only")

        def conditioned(name, kind, words, measured=False, unechoed=unechoed, door=False):
            """Place, read IB's echo, cancel. A rest expects each of `words` echoed (a refusal FAILs),
            but one of `unechoed` is a RECORD; `measured` records IB's refusal instead; never both.
            `door`, the active-window step, also records a 409/422 at the door."""
            st, body, new = place(name, kind)
            if door and st in (409, 422) and new is None:
                step(f"{name}: place", f"last close {last:.2f}, kind {json.dumps(kind)}", f"place {st} {body}")
                print(f"    RECORD · {name} refused at the door: {body}")
                return
            state = (new or {}).get("state")
            echo, got = echo_of(new["intent_id"]) if state == "Acked" else (None, [])
            cst, cbody = cancel(new)
            final, why = ended(new)
            step(f"{name}: place, read IB's echo, cancel", f"last close {last:.2f}, kind {json.dumps(kind)}",
                 f"place {st} {body}", f"row {json.dumps(new)[:500]}", f"echo {echo}", f"cancel {cst} {cbody}",
                 f"final {final}: {why}")
            check(st == 202, f"{name} is routed to {acct}")
            if measured and (state in ("Rejected", None) or final == "Rejected"):
                print(f"    RECORD · {name} refused: {why or body}")
                return
            check(state == "Acked", f"{name} reads Acked (read {state}: {why})")
            for w in [w for w in words if w in unechoed and w not in got]:
                print(f"    RECORD · {name}: {w} sent, not echoed")
            echoed = [w for w in words if w not in unechoed]
            check(all(w in got for w in echoed), f"{name}: IB echoes {', '.join(echoed)} (echoed {got})")
            check(final == "Canceled", f"{name} ends Canceled (ended {final}: {why})")

        lim = {"Limit": px(0.5)}
        never = {"symbol": "AAPL", "predicate": "Gte", "volume": 1_000_000_000}
        now = datetime.now(timezone.utc)
        iso = lambda t: t.strftime("%Y-%m-%dT%H:%M:%SZ")
        for name, kind, words, measured in [
                ("Limit 0.5x AAPL volume gte 10^9", equity(lim, constraints={"activate": [never]}),
                 ["activate_volume"], False),
                ("Limit 0.5x AAPL change gte 50", equity(lim, constraints={"activate": [
                    {"symbol": "AAPL", "predicate": "Gte", "percent": "50"}]}), ["activate_change"], False),
                ("Limit 0.5x margin lte 1", equity(lim, constraints={"activate": [{"predicate": "Lte", "cushion": 1}]}),
                 ["activate_margin"], False),
                ("Limit 0.5x fill AAPL equity", equity(lim, constraints={"activate": [
                    {"symbol": "AAPL", "class": "Equity"}]}), ["activate_fill"], False),
                ("Limit 0.5x AAPL gte 1.5x trigger last", equity(lim, constraints={"activate": [
                    {"symbol": "AAPL", "predicate": "Gte", "price": px(1.5), "trigger": "last"}]}),
                 ["activate", "trigger"], False),
                ("Sell Stop 0.5x trigger last", equity({"Stop": px(0.5)}, side="Sell", constraints={"trigger": "last"}),
                 ["trigger"], False),
                ("Limit 0.5x rules_cancel rules_outside_rth on volume gte 10^9", equity(lim, constraints={
                    "activate": [never], "rules_cancel": True, "rules_outside_rth": True}),
                 ["activate_volume", "rules_cancel", "rules_outside_rth"], False),
                ("Limit 0.5x min_qty 1", equity(lim, constraints={"min_qty": 1}), ["min_qty"], True),
                ("Limit 0.5x sweep_to_fill", equity(lim, constraints={"sweep_to_fill": True}), ["sweep_to_fill"], True),
                ("Limit 0.5x not_held", equity(lim, constraints={"not_held": True}), ["not_held"], True),
                # IB takes an active window on a scale or AD order alone (201, 2026-09-30):
                # Taji refuses a plain limit's at the door.
                (f"Limit 0.5x Gtc active {iso(now)} +1 h", equity(lim, "Gtc", constraints={"active": {
                    "start": iso(now), "end": iso(now + timedelta(hours=1))}}), ["active"], True),
                ("Limit 0.5x inactive", equity(lim, constraints={"inactive": True}), ["inactive"], False),
                ("Limit 0.5x randomize_size randomize_price", equity(lim, constraints={
                    "randomize_size": True, "randomize_price": True}), ["randomize_size", "randomize_price"], True),
                ("Limit 0.5x discretionary_to_limit", equity(lim, constraints={"discretionary_to_limit": True}),
                 ["discretionary_to_limit"], True),
                ("Limit 0.5x price_mgmt", equity(lim, constraints={"price_mgmt": True}), ["price_mgmt"], True),
                ("Limit 0.5x marketable_to_bbo", equity(lim, constraints={"marketable_to_bbo": True}),
                 ["marketable_to_bbo"], True),
                ("Limit 0.5x post_to_ats 5", equity(lim, constraints={"post_to_ats": 5}), ["post_to_ats"], True),
                # IB keeps a duration on a GTD alone (10272); Taji refuses it on any other tif.
                (f"Limit 0.5x Gtd {tomorrow} duration_secs 60",
                 equity(lim, {"Gtd": tomorrow}, constraints={"duration_secs": 60}), ["duration_secs"], True)]:
            conditioned(name, kind, words, measured, door="active" in words)
        # IB takes no closing-auction order after 15:50 ET.
        if et_minute(time.time()) >= 15 * 60 + 50:
            step("Loc 0.5x imbalance_only", "SKIP · after 15:50 ET")
        else:
            conditioned("Loc 0.5x imbalance_only", equity({"Loc": px(0.5)}, constraints={"imbalance_only": True}),
                        ["imbalance_only"], measured=True)

        # The pegs, each a buy capped at a limit 0.5x, so no peg can fill.
        cent = {"Amount": "0.01"}
        pegs = [("peg best", {"peg": "best"}, ["peg"]),
                ("peg best offset amount 0.01", {"peg": "best", "peg_offset": cent}, ["peg", "peg_offset"]),
                ("peg best offset percent 1", {"peg": "best", "peg_offset": {"Percent": "1"}}, ["peg", "peg_offset"]),
                ("peg mid", {"peg": "mid"}, ["peg"]),
                ("peg mid offset amount 0.01", {"peg": "mid", "peg_offset": cent}, ["peg", "peg_offset"]),
                # Paper takes no peg-to-market (plugins/ibkr/README.md): its refusal is the measurement.
                ("peg market offset amount 0.01", {"peg": "market", "peg_offset": cent}, ["peg", "peg_offset"]),
                ("peg best_passive offset amount 0.01", {"peg": "best_passive", "peg_offset": cent},
                 ["peg", "peg_offset"]),
                # IB refuses a min trade qty on these (10302, 2026-09-30): none is sent.
                ("route IBKRATS peg best compete 1 offset 0.01",
                 {"route": "IBKRATS", "peg": "best", "peg_compete_size": 1, "peg_offset": cent},
                 ["peg", "peg_offset", "peg_compete_size", "not_held"]),
                ("route IBKRATS peg mid offset 0.01 half 0.005",
                 {"route": "IBKRATS", "peg": "mid", "peg_offset": cent, "peg_offset_half": "0.005"},
                 ["peg", "peg_offset", "peg_offset_half", "not_held"])]
        st, spy = get(f"/get/bars?provider=ibkr&symbols=equity:SPY&timeframe=D"
                      f"&from={NOW - WEEK}&to={NOW}", timeout=300)
        spy_close = (closes(spy) or [None])[-1]
        if spy_close:
            pegs.append(("peg bench on SPY", {"peg": {"bench": {
                "symbol": "SPY", "start": px(0.5), "reference": f"{float(spy_close):.2f}", "change": "0.01",
                "reference_change": "1"}}}, ["peg"]))
        else:
            step("Limit 0.5x peg bench on SPY", f"no SPY daily close ({st}); SKIP")
        for name, c, words in pegs:
            # SMART PEG MID's offset is sent as aux_price and reads back 0; a bench peg reads back
            # nothing (2026-09-30).
            conditioned(f"Limit 0.5x {name}", equity(lim, constraints=c), words, measured=True,
                        unechoed=("peg_offset",) if c.get("peg") == "mid"
                        else ("peg",) if isinstance(c.get("peg"), dict) else unechoed)
        conditioned("Limit 0.5x scale level 1 increment 0.01",
                    equity(lim, constraints={"scale": {"level_size": 1, "increment": "0.01"}}), ["scale"],
                    measured=True)

        # Every IB algo on a buy limit 0.5x, its tags IB's own. Paper's support is
        # unknown per algo (plugins/ibkr/README.md: no VWAP), so each refusal is the measurement.
        # Inside 09:30–15:00 ET alone: the hour's window never wraps past midnight or the close,
        # and an off-hours refusal is not paper's answer.
        algo_now = algo_hour()
        if not algo_now:
            step("Limit 0.5x algo (all twelve)", "SKIP · outside 09:30–15:00 ET")
        else:
            for strategy, body in algos(algo_now).items():
                conditioned(f"Limit 0.5x algo {strategy}",
                            equity(lim, constraints={"algo": body}), ["algo"],
                            measured=True)

        st, body = post("/verb/trading/orders/equity/preview", {"kind": equity({"Limit": px(0.5)}), "account": acct})
        venue = body.get("venue") if isinstance(body, dict) else None
        step("preview Limit 0.5x", f"{st} {json.dumps(body)[:600]}")
        check(st == 200 and isinstance(venue, dict)
              and (venue.get("commission") is not None or bool(venue.get("warnings"))), "the preview answers IB's what-if")

        st, body, new = place("replace", equity({"Limit": px(0.5)}))
        rst = rbody = None
        if new and new.get("state") == "Acked":
            rst, rbody = post(f"/verb/trading/{acct}/orders/{new['intent_id']}/reprice", {"price": px(0.55), "live": False})
        moved = new and wait_for(lambda: (row(new["intent_id"]) or {}).get("limit_now") == px(0.55), 30)
        cancel(new)
        done = new and wait_for(lambda: (row(new["intent_id"]) or {}).get("state") == "Canceled", 30)
        step("replace Limit 0.5x -> 0.55x", f"place {st} {body}", f"reprice {rst} {rbody}",
             f"row {json.dumps(row(new['intent_id']) if new else None)[:400]}")
        check(bool(moved), "the reprice moves the limit in place")
        check(bool(done), "the replaced order ends Canceled")

        pair = tranche(px(2), px(0.4))
        for name, kind in [
                ("bracket", equity({"Limit": px(0.5)}, exits=[pair])),
                ("oto", equity({"Limit": px(0.5)}, exits=[tranche(None, px(0.4))]))]:
            group = rest_and_cancel(f"{name} (entry 0.5x, tp 2x, sl 0.4x)", kind)
            print(f"    legs held {json.dumps((row(group['intent_id']) or {}).get('held') if group else None)}")
        # The session rides the entry and the take-profit; the stop rests for the regular session.
        rest_and_cancel("bracket session 24h (entry 0.5x, tp 2x, sl 0.4x)",
                        equity({"Limit": px(0.5)}, session="24h", exits=[pair]), measured=True)

        # The adjusted stop on a bracket's `:sl` and the OCA reduce modes, each
        # read back member by member off IB's open-order read, then the entry cancelled.
        def grouped(name, kind, read):
            """Place a group, read each member's echo, cancel the group, read every member gone from
            IB's open list within 5 s; `read(rows)` checks the members. A refusal is recorded with IB's words."""
            st, body, new = place(name, kind)
            state = (new or {}).get("state")
            rows = echo_rows(new["intent_id"])[0] if state == "Acked" else {}
            cst, cbody = cancel(new)
            final, why = ended(new)
            left, until = {}, time.time() + 5
            while new:
                left = echo_rows(new["intent_id"], listed=False)[0]
                if not left or time.time() > until:
                    break
                time.sleep(1)
            step(f"{name}: place, read each member, cancel", f"last close {last:.2f}, kind {json.dumps(kind)}",
                 f"place {st} {body}", f"row {json.dumps(new)[:400]}", *rows.values(),
                 f"cancel {cst} {cbody}", f"final {final}: {why}", f"open after the cancel {list(left)}")
            check(st == 202, f"{name} is routed to {acct}")
            if state in ("Rejected", None) or final == "Rejected":
                print(f"    RECORD · {name} refused: {why or body}")
                return
            check(state == "Acked", f"{name} reads Acked (read {state}: {why})")
            read(rows)
            check(final == "Canceled" and not left, f"{name}: every member Canceled (ended {final}, open {list(left)})")

        def adjusted(rows):
            sl = next((l for r, l in rows.items() if r.endswith(":sl")), "")
            unit = re.search(r" unit (\d+) ", sl)
            print(f"    RECORD · adjustable_trailing_unit on a percent trail: {unit.group(1) if unit else None}")
            check("adjust" in words_of(sl) if sl else False, f"the :sl member echoes adjust ({sl[:300]})")
            check("TRAIL" in sl, "the :sl member's adjusted type is TRAIL")

        adjust = {"at": px(0.45), "to": {"TrailingStop": {"stop": px(0.4), "trail": {"Percent": "10"}}}}
        grouped("bracket sl adjust at 0.45x to trail 10 % (entry 0.5x, tp 2x, sl 0.4x)",
                equity({"Limit": px(0.5)}, exits=[{**pair, "stop": {**pair["stop"], "adjust": adjust}}]),
                adjusted)

        def oca_read(mode):
            def read(rows):
                kids = [l for r, l in rows.items() if r.endswith((":tp", ":sl"))]
                check(len(kids) == 2, f"both exits listed ({len(kids)})")
                check(all(re.search(r' oca "[^"]+" ' + mode + " ", l) for l in kids),
                      f"both exits name the group, oca type {mode}")
            return read

        for mode, ib in (("reduce_with_block", "ReduceWithBlock"), ("reduce_non_block", "ReduceWithoutBlock")):
            grouped(f"bracket oca {mode} (entry 0.5x, tp 2x, sl 0.4x)",
                    equity({"Limit": px(0.5)}, exits=[{**pair, "oca": mode}]), oca_read(ib))

        # The vendor fact the adapter's ownership rule leans on: does a completed
        # row carry the client id that placed it, or 0? Read through the reads-only
        # gateway test, which refuses any port but a paper one before a call.
        ran = subprocess.run(["cargo", "test", "-p", "taji-ibkr", "--test", "live", "completed_rows",
                              "--", "--ignored", "--nocapture"], cwd=REPO, capture_output=True, text=True)
        rows = [line for line in ran.stdout.splitlines() if line.startswith("completed client_id")]
        ours = [line for line in rows if any(intent_id in line for intent_id in placed)]
        step("the completed rows' client_id (record it)", *(ours or rows or [ran.stderr[-400:]]))
        check(ran.returncode == 0 and bool(ours), "the walk's cancelled orders list as completed rows")
        reach = [line for line in ran.stdout.splitlines() if line.startswith("executions today")]
        step("executions a 7-day filter time returns (record its reach)", *(reach or [ran.stderr[-400:]]))
        check(bool(reach) and "Err" not in reach[0], "executions read today and reaching back 7 days")
        positions = get(f"/read/trading/{acct}/account")[1].get("positions")
        step("the book", f"positions {json.dumps(positions)[:300]}")
        check(isinstance(positions, list), "positions reads a book")

        if os.environ.get("WALK_MARKET") == "1":
            if not in_rth():
                print("SKIP · WALK_MARKET: outside 09:30–16:00 ET"); raise Done
            if 15 * 60 + 40 <= et_minute(time.time()) < 15 * 60 + 45:
                # IB takes no MOC cancel after 15:50 ET; an unconfirmed one by
                # 15:48 is offset by a sell MOC so the auction nets flat.
                st, body, new = place("Moc", equity("Moc"))
                cancel(new)
                by = datetime.now(ET).replace(hour=15, minute=48, second=0, microsecond=0)
                gone = new and wait_for(lambda: (row(new["intent_id"]) or {}).get("state") in ("Canceled", "Rejected"),
                                        max(1, (by - datetime.now(ET)).total_seconds()))
                step("Moc: place, read, cancel", f"place {st} {body}", f"row {json.dumps(new)[:300]}",
                     f"final {json.dumps(row(new['intent_id']) if new else None)[:300]}")
                check(st == 202 and (new or {}).get("state") == "Acked", "Moc reads Acked")
                if new and not gone:
                    # Left to the auction: cancelling it would re-open what it offsets.
                    ost, obody, offset = place("Moc offset", equity("Moc", side="Sell"))
                    print(f"    RECORD · Moc cancel unconfirmed by 15:48 ET; offset sell MOC {ost} {obody} "
                          f"{json.dumps(offset)[:200]}")
                final, words = ended(new)
                check(final == "Canceled", f"Moc ends Canceled by 15:48 ET (ended {final}: {words})")
            else:
                step("Moc", "SKIP · outside 15:40–15:44 ET")

            def held(symbol):
                return next((p for p in get(f"/read/trading/{acct}/account")[1].get("positions") or []
                             if p.get("symbol") == symbol and float(p.get("net") or 0) != 0), None)

            def market(name, kind, filled):
                st, body, new = place(name, kind)
                ok = wait_for(filled, 60)
                cancel(new)
                step(name, f"place {st} {body}", f"row {json.dumps(new)[:300]}", f"final {json.dumps(held(sym))[:200]}")
                check(st == 202 and bool(ok), f"{name} fills")
                return bool(ok)

            sym = "AAPL"
            market("Market Buy 1 AAPL", equity("Market"), lambda: held("AAPL"))
            rest_and_cancel("OCO on the AAPL held (tp 2x, sl 0.4x)",
                            equity(None, side="Sell", exits=[pair]))
            for mode in ("reduce_with_block", "reduce_non_block"):
                rest_and_cancel(f"OCO {mode} on the AAPL held (tp 2x, sl 0.4x)",
                                equity(None, side="Sell", exits=[{**pair, "oca": mode}]), measured=True)
            fills = get(f"/read/trading/{acct}/fills")[1]
            fills = fills if isinstance(fills, list) else []
            step("fills carry IB's commission", f"{json.dumps(fills[-2:])[:500]}")
            check(any(spelled(f) == "AAPL" and f.get("fee") is not None for f in fills), "an AAPL fill carries fee")
            market("Market Sell 1 AAPL", equity("Market", side="Sell"), lambda: not held("AAPL"))

            sym = os.environ.get("WALK_NOTIONAL_SYMBOL", "F")
            st, daily = get(f"/get/bars?provider=ibkr&symbols=equity:{sym}&timeframe=D"
                            f"&from={NOW - WEEK}&to={NOW}", timeout=300)
            got = closes(daily)
            if got:
                # IB refuses `cashQty` on a stock (10244), so Taji sends whole shares at the ref price.
                close = float(got[-1])
                whole = math.floor(25 / close)
                notional = order(EQUITY(sym), "Buy", "0", entry="Market", notional="25")
                name = f"notional Buy $25 {sym} at {close}"
                st, body, new = place(name, notional, ref_price=f"{close:.2f}")
                got = wait_for(lambda: held(sym), 60)
                cancel(new)
                step(name, f"place {st} {body}", f"row {json.dumps(new)[:300]}", f"held {json.dumps(got)[:200]}")
                check(st == 202 and bool(got) and float(got["net"]) == whole,
                      f"notional $25 {sym} fills as {whole} whole shares")
                if got:
                    lot = str(abs(float(got["net"]))).rstrip("0").rstrip(".")
                    sell = order(EQUITY(sym), "Sell", str(lot), entry="Market")
                    market(f"Market Sell the {sym} lot ({lot})", sell, lambda: not held(sym))
            else:
                step(f"notional {sym}", f"no daily close ({st}); SKIP")

            sym = "AAPL"
            # IB refuses a fractional stock size (10243): the route (`no fractional shares`) or the
            # adapter (`fractional qty 0.5 on an equity`) refuses it first.
            st, body, new = place("fractional Market Buy 0.5 AAPL", equity("Market", qty="0.5"))
            final, why = ended(new)
            got = held("AAPL")
            step("fractional Market Buy 0.5 AAPL", f"place {st} {body}", f"row {json.dumps(new)[:300]}",
                 f"final {final}: {why}", f"held {json.dumps(got)}")
            check(final == "Rejected" and "fractional" in str(why) and not got,
                  "fractional is refused by Taji, never sent")

            net = lambda symbol: float((held(symbol) or {}).get("net") or 0)
            net_before = net("AAPL")
            if net_before > 0:
                step("Market Sell 1 AAPL short", f"SKIP · AAPL held long ({net_before}); a sell would not open a short")
            else:
                st, body, new = place("Market Sell 1 AAPL short", equity("Market", side="Sell", effect="Open"))
                short = wait_for(lambda: net("AAPL") == net_before - 1, 30)
                cancel(new)
                step("Market Sell 1 AAPL short", f"AAPL net before {net_before}", f"place {st} {body}",
                     f"row {json.dumps(new)[:300]}", f"net now {net('AAPL')}")
                check(bool(short), "a bare SELL opens the short")
                if short:
                    market("Buy 1 AAPL to cover", equity("Market", effect="Close"), lambda: net("AAPL") == net_before)

            net_before = net("AAPL")
            if market("Mtl Buy 1 AAPL", equity("Mtl"), lambda: net("AAPL") == net_before + 1):
                market("Market Sell 1 AAPL after the Mtl", equity("Market", side="Sell"), lambda: net("AAPL") == net_before)
    except Done:
        pass
    finally:
        step("order phase exit: cancel what it placed")
        check(bool(cancel_working(acct, placed)), "no ibkr order is left working")

elif phase == "future_order":
    acct, placed = account(), []
    st, body = get("/get/search?class=future&provider=ibkr&search=MNQ", timeout=120)
    rows = rows_of(body)
    if st != 200 or not rows:
        print(f"no MNQ contract listed ({st}): run `future` first"); sys.exit(1)
    FRONT = rows[0]["symbol"]
    st, body = get(f"/get/bars?provider=ibkr&symbols=future:{FRONT}&timeframe=D"
                   f"&from={NOW - WEEK}&to={NOW}", timeout=300)
    got = closes(body)
    if st != 200 or not got:
        print(f"no {FRONT} daily close ({st}): run `future` first"); sys.exit(1)
    last = float(got[-1])
    record = walk_record()
    record["future_order"] = {"front": FRONT}
    save_record(record)
    try:
        # MNQ's tick is 0.25.
        px = lambda k: f"{math.floor(last * k / 0.25) * 0.25:.2f}"

        def future(exec_, tif="Day", side="Buy", **more):
            return order(FUTURE(FRONT), side, "1", tif, exec_, **more)

        # Paper's futures permission is unknown: every shape records IB's refusal.
        for name, kind in [("Limit Day 0.7x", future({"Limit": px(0.7)})),
                           ("Stop Sell 0.7x", future({"Stop": px(0.7)}, side="Sell")),
                           ("StopLimit Sell 0.7x/0.69x",
                            future({"StopLimit": {"stop": px(0.7), "limit": px(0.69)}}, side="Sell")),
                           ("TrailingStop amount 30 % Sell",
                            future({"TrailingStop": {"Amount": px(0.3)}}, side="Sell")),
                           ("TrailingStop percent 30 Sell", future({"TrailingStop": {"Percent": "30"}}, side="Sell"))]:
            rest_and_cancel(f"{FRONT} {name}", kind, measured=True)
        tomorrow = (datetime.now(ET).date() + timedelta(days=1)).isoformat()
        rest_and_cancel(f"{FRONT} Limit 0.7x Gtd {tomorrow} (16:00 ET)", future({"Limit": px(0.7)}, {"Gtd": tomorrow}),
                        measured=True)
        rest_and_cancel(f"{FRONT} Limit 0.7x Ioc", future({"Limit": px(0.7)}, "Ioc"), measured=True, expect=None)
        pair = tranche(px(1.3), px(0.6))
        for name, kind in [
                ("bracket (entry 0.7x, tp 1.3x, sl 0.6x)", future({"Limit": px(0.7)}, exits=[pair])),
                ("OTO (entry 0.7x, sl 0.6x)", future({"Limit": px(0.7)}, exits=[tranche(None, px(0.6))]))]:
            group = rest_and_cancel(f"{FRONT} {name}", kind, measured=True)
            print(f"    legs held {json.dumps((row(group['intent_id']) or {}).get('held') if group else None)}")

        # A calendar as one BAG: buy the next contract, sell the front, at their close difference less
        # 30 % of it (1.00 when it is under a point), on the 0.25 grid, a net no book pays. Its ref_price
        # is dollars per spread (MNQ's multiplier is 2), never under the net, the gate's floor.
        NEXT = rows[1]["symbol"] if len(rows) > 1 else None
        st, body = get(f"/get/bars?provider=ibkr&symbols=future:{NEXT}&timeframe=D"
                       f"&from={NOW - WEEK}&to={NOW}", timeout=300) if NEXT else (None, {})
        next_closes = closes(body)
        if not next_closes:
            step("future spread calendar", f"RECORD · no second MNQ contract with a daily close ({st}): nothing placed")
        else:
            diff = float(next_closes[-1]) - last
            away = 0.3 * abs(diff) if abs(diff) >= 1 else 1.0
            net = math.floor((diff - away) / 0.25) * 0.25
            price = {"Debit": f"{net:.2f}"} if net > 0 else {"Credit": f"{-net:.2f}"}
            ref = abs(net) * 2
            name = f"future spread buy {NEXT} sell {FRONT} at {json.dumps(price)}"
            spread = rest_and_cancel(
                name, {"Spread": {"legs": [{"instrument": ITEM(FUTURE(NEXT)), "side": "Buy", "ratio": 1},
                                           {"instrument": ITEM(FUTURE(FRONT)), "side": "Sell", "ratio": 1}],
                                  "qty": "1", "net": price, "tif": "Day"}},
                measured=True, basis=f"{NEXT} {next_closes[-1]} − {FRONT} {last:.2f} = {diff:.2f}, less {away:.2f}",
                ref_price=f"{ref:.2f}")
            # Rejected with no venue `why` is the gate's refusal: the BAG never reached IB.
            gated = bool(spread) and spread.get("state") == "Rejected" and not spread.get("why")
            check(bool(spread) and not gated, f"{name} passes the gate (ref_price {ref:.2f}): "
                                              f"{(spread or {}).get('answer')}")
        algo_now = algo_hour()
        if not algo_now:
            step(f"{FRONT} Limit 0.7x algo (FUT's nine)", "SKIP · outside 09:30–15:00 ET")
        else:
            for strategy in FUTURE_ALGOS:
                rest_and_cancel(f"{FRONT} Limit 0.7x algo {strategy}",
                                future({"Limit": px(0.7)}, constraints={
                                    "algo": algos(algo_now)[strategy]}),
                                measured=True)

        # 2c's replace on a future: `supports_replace(Future)` is unverified until this reads.
        st, body, new = place(f"{FRONT} Limit Gtc 0.7x", future({"Limit": px(0.7)}, "Gtc"))
        state = (new or {}).get("state")
        rst = rbody = moved = None
        if state == "Acked":
            rst, rbody = post(f"/verb/trading/{acct}/orders/{new['intent_id']}/reprice",
                              {"price": px(0.65), "live": False})
            moved = wait_for(lambda: float((row(new["intent_id"]) or {}).get("limit_now") or 0)
                             == float(px(0.65)), 30)
        cancel(new)
        final, words = ended(new)
        step(f"{FRONT} Limit Gtc 0.7x: place, reprice -> 0.65x, cancel", f"last close {last:.2f}",
             f"place {st} {body}", f"row {json.dumps(new)[:500]}", f"reprice {rst} {rbody}", f"final {final}: {words}")
        check(st == 202, f"Limit Gtc is routed to {acct}")
        print(f"    RECORD · reprice {FRONT} Limit Gtc 0.7x -> {px(0.65)}: read {state}, reprice {rst} {rbody}, "
              f"moved {bool(moved)}, final {final}: {words}")

        if os.environ.get("WALK_MARKET") == "1":
            if not globex_open(time.time()):
                print("SKIP · WALK_MARKET: outside CME Globex hours"); raise Done

            def market(name, kind, net):
                st, body, new = place(name, kind)
                ok = wait_for(lambda: held_net(FRONT) == net, 60)
                cancel(new)
                step(name, f"place {st} {body}", f"row {json.dumps(new)[:300]}", f"net now {held_net(FRONT)}")
                check(st == 202 and bool(ok), f"{name} reads net {net}")
                if not ok:
                    # A late fill after the cancel would hold the front unseen.
                    print(f"    RECORD · run cleanup: {FRONT} may be held")
                return bool(ok)

            net_before = held_net(FRONT)
            if net_before != 0:
                step(f"{FRONT} market steps", f"SKIP · {FRONT} held ({net_before}); run cleanup first")
            elif market(f"Market Buy 1 {FRONT}", future("Market"), 1):
                rest_and_cancel(f"OCO on the {FRONT} held (tp 1.3x, sl 0.6x)",
                                future(None, side="Sell", exits=[pair]), measured=True)
                st, body = post(f"/verb/trading/{acct}/positions/{FRONT}/close", {"live": False})
                flat = wait_for(lambda: held_net(FRONT) == 0, 60)
                step(f"positions/{FRONT}/close", f"{st} {body}", f"net now {held_net(FRONT)}")
                check(st == 202 and bool(flat), f"{FRONT} closes flat")
                if flat:
                    short = market(f"Market Sell 1 {FRONT} with nothing held", future("Market", side="Sell"), -1)
                    print(f"    RECORD · short: a bare SELL 1 {FRONT} with nothing held reads net {held_net(FRONT)}")
                    if short:
                        market(f"Market Buy 1 {FRONT} to flat", future("Market"), 0)
    except Done:
        pass
    finally:
        step("future_order phase exit: cancel what it placed")
        check(bool(cancel_working(acct, placed)), "no ibkr order is left working")

elif phase == "fop":
    acct, placed = account(), []
    read = fop_read

    def record_of(name, st, body):
        print(f"    RECORD · {name} {st} source {src(body)}: {show(body)}")

    st, body = get("/get/search?class=future&provider=ibkr&search=NQ", timeout=120)
    rows = rows_of(body)
    if st != 200 or not rows:
        print(f"no NQ contract listed ({st} {show(body)}): run `future` first"); sys.exit(1)
    FUT = rows[0]["symbol"]
    ROOT = re.sub(r"[FGHJKMNQUVXZ]\d{1,2}$", "", FUT)
    st, body = get(f"/get/bars?provider=ibkr&symbols=future:{FUT}&timeframe=D"
                   f"&from={NOW - WEEK}&to={NOW}", timeout=300)
    got = closes(body)
    if st != 200 or not got:
        print(f"no {FUT} daily close ({st} {show(body)}): run `future` first"); sys.exit(1)
    fut_last = float(got[-1])
    record, today = walk_record(), datetime.now(ET).date().isoformat()
    record.setdefault("fop", {})["future"] = FUT
    save_record(record)
    # A class off the root's is the spelling's third token; IB refuses the two-token one.
    fop_name = lambda right, k, cls=None: f"{FUT} {right}{k:g}" + (f" {cls}" if cls and cls != ROOT else "")
    try:
        st, chain = read("chains", f"symbols=future:{FUT}", 300)
        chain_rows = fop_classes(chain)
        step(f"{FUT} option chain off ibkr", f"{st} rows {count(chain)} classes {len(chain_rows)}",
             f"{json.dumps([{k: r.get(k) for k in ('trading_class', 'expiry')} for r in chain_rows[:8]])}")
        # The kernel spells an option by its future and resolves it in that future's contract month.
        month = f"20{FUT[-2:]}-{'FGHJKMNQUVXZ'.index(FUT[-3]) + 1:02d}"
        in_month = [r for r in chain_rows if str(r.get("expiry") or "").startswith(month)]
        standard = next((r for r in in_month if r.get("trading_class") == ROOT), in_month[0] if in_month else None)
        if not standard:
            step(f"the {month} expiry", f"RECORD · no row of {FUT}'s chain expires in {month}"); raise Done
        print(f"    RECORD · the {month} row: class {standard.get('trading_class')} expiry {standard.get('expiry')} "
              f"on {standard.get('exchange')}, {len(standard.get('strikes') or [])} strikes listed for it")
        far = min((k for k in standard.get("strikes") or [] if k >= 1.3 * fut_last), default=None)
        if far is None:
            step("the far call", f"RECORD · no {month} strike 30 % above {fut_last}"); raise Done
        CALL = fop_name("C", far, standard.get("trading_class"))
        step(f"the call {CALL}", f"{standard.get('trading_class')} {standard.get('expiry')} on "
                                 f"{standard.get('exchange')}, {FUT} last {fut_last}")

        st, body = read("instrument", f"symbols=future_option:{urllib.parse.quote(CALL)}")
        inst = row_of(body)
        trading_class = wirearrow.props(inst).get("trading_class")
        step(f"the {CALL} instrument", f"{st} multiplier {multiplier(inst)} expiry_date {inst.get('expiry_date')} "
             f"trading_class {trading_class} strike {inst.get('strike')} right {inst.get('right')}")
        record_of("instrument", st, body)
        if trading_class and trading_class != ROOT:
            print(f"    RECORD · {CALL} resolves to class {trading_class}, not the standard {ROOT}")
        st, quote = read("quotes", f"symbols=future_option:{urllib.parse.quote(CALL)}")
        step(f"the {CALL} now quote", f"{st}")
        record_of("quotes", st, quote)
        st, body = read("bars", f"symbols=future_option:{urllib.parse.quote(CALL)}&timeframe=D&from={NOW - WEEK}&to={NOW}", 300)
        step(f"{CALL} D bars", f"{st} count {count(body)}")
        record_of("bars D", st, body)
        day = datetime.now(ET).date() - timedelta(days=1)
        while day.weekday() >= 5: day -= timedelta(days=1)
        at = int(datetime(day.year, day.month, day.day, 11, 0, tzinfo=ET).timestamp())
        st, body = read("quotes", f"symbols=future_option:{urllib.parse.quote(CALL)}&from={at}&to={at + 60}", 600)
        step(f"{CALL} quotes {day} 11:00–11:01 ET", f"{st} count {count(body)}")
        record_of("quotes history", st, body)

        def rest_off(contract, inst, quote, kinds):
            """Each of `kinds(at)` (name, kind) rested and cancelled, `at(k)` k × the contract's price on its
            tick; nothing when the quote has no price, 0.3x reaches the ask, or the one-tick floor lifts 0.3x
            above 0.7x (every entry and stop here is at or under 0.3x)."""
            num = lambda v: float(v) if v else None
            row = qrow(quote)
            trade = num(row.get("last"))
            bid, ask = num(row.get("bid")), num(row.get("ask"))
            price = trade or (bid and ask and (bid + ask) / 2)
            source = "the last trade" if trade else "the bid/ask mid"
            tick = tick_at(inst, price, 0.25)
            at = lambda k: f"{max(tick, math.floor(price * k / tick) * tick):g}"
            if not price:
                step(f"{contract} at 0.3x", f"RECORD · no last and no bid/ask ({bid}/{ask}): nothing placed")
            elif ask and float(at(0.3)) >= ask:
                step(f"{contract} at 0.3x", f"RECORD · {at(0.3)} reaches the ask {ask}: nothing placed")
            elif float(at(0.3)) > 0.7 * price:
                step(f"{contract} at 0.3x", f"RECORD · the one-tick floor {at(0.3)} is above 0.7 × {price:g}: "
                                            "nothing placed")
            else:
                ref = per_contract(contract, inst, quote)
                for name, kind in kinds(at):
                    rest_and_cancel(f"{contract} {name}", kind, measured=True, basis=f"× {price:g}, {source}",
                                    ref_price=ref)

        def resting(contract):
            return lambda at: [
                (f"Limit Day {at(0.3)} (0.3x)", order(FOP(contract), "Buy", entry={"Limit": at(0.3)})),
                (f"bracket (entry {at(0.3)}, tp {at(3)}, sl {at(0.15)})",
                 order(FOP(contract), "Buy", entry={"Limit": at(0.3)}, exits=[tranche(at(3), at(0.15))])),
                (f"OTO (entry {at(0.3)}, sl {at(0.15)})",
                 order(FOP(contract), "Buy", entry={"Limit": at(0.3)}, exits=[tranche(None, at(0.15))]))]

        rest_off(CALL, inst, quote, resting(CALL))
        algo_now = algo_hour()
        if not algo_now:
            step(f"{CALL} Limit 0.3x algo ad", "SKIP · outside 09:30–15:00 ET")
        else:
            rest_off(CALL, inst, quote, lambda at: [
                (f"Limit Day {at(0.3)} (0.3x) algo ad",
                 order(FOP(CALL), "Buy", entry={"Limit": at(0.3)}, constraints={
                     "algo": algos(algo_now)["ad"]}))])

        # A weekly or serial class in the month, spelled with its class as a third token.
        weekly = next((r for r in in_month if r.get("trading_class") not in (None, ROOT)), None)
        k = weekly and min((k for k in weekly.get("strikes") or [] if k >= 1.3 * fut_last), default=None)
        if not k:
            step(f"a {month} class other than {ROOT}", f"RECORD · none with a strike 30 % above {fut_last}")
        else:
            WEEKLY = fop_name("C", k, weekly["trading_class"])
            st, body = read("instrument", f"symbols=future_option:{urllib.parse.quote(WEEKLY)}")
            w_inst = row_of(body)
            step(f"the {WEEKLY} instrument", f"{st} expiry_date {w_inst.get('expiry_date')} "
                 f"trading_class {wirearrow.props(w_inst).get('trading_class')} multiplier {multiplier(w_inst)}")
            record_of("instrument", st, body)
            st, w_quote = read("quotes", f"symbols=future_option:{urllib.parse.quote(WEEKLY)}")
            step(f"the {WEEKLY} now quote", f"{st}")
            record_of("quotes", st, w_quote)
            rest_off(WEEKLY, w_inst, w_quote, lambda at: resting(WEEKLY)(at)[:1])

        if os.environ.get("WALK_MARKET") != "1":
            step("WALK_MARKET", "SKIP · unset: no fill, no exercise"); raise Done
        if not globex_open(time.time()):
            step("WALK_MARKET", "SKIP · outside CME Globex hours"); raise Done
        exercising = os.environ.get("WALK_EXERCISE") == "1"

        def held(symbol):
            return next((p for p in get(f"/read/trading/{acct}/account")[1].get("positions") or []
                         if p.get("symbol") == symbol and float(p.get("net") or 0) != 0), None)

        def market(contract, side):
            st, body, new = place(f"Market {side} 1 {contract}",
                                  order(FOP(contract), side, entry="Market"),
                                  ref_price=per_contract(contract))
            final, why = ended(new)
            step(f"Market {side} 1 {contract}", f"place {st} {body}", f"row {json.dumps(new)[:300]}",
                 f"final {final}: {why}")
            print(f"    RECORD · market {side} {contract}: {final} {why}")
            return final == "Filled"

        def exercise(contract, action):
            """Sent and answered 200: an exercise is written to the record, the future it lands for `cleanup`."""
            st, body = post(f"/verb/trading/{acct}/positions/{urllib.parse.quote(contract)}/exercise",
                            {"action": action, "live": False})
            step(f"{action} {contract}", f"{st} {body}")
            print(f"    RECORD · {action} {contract} answered {st}: {body}")
            if st == 200 and action == "exercise":
                record["fop"]["exercised"] = {"contract": contract, "future": FUT, "date": today}
                save_record(record)
                print(f"    RECORD · written to {RECORD_PATH}: {FUT} lands after IB's cutoff; `cleanup` flattens it")
            return st == 200

        def gated(word, contract):
            """True only when WALK_EXERCISE_<word> names exactly the contract picked now."""
            said = os.environ.get(f"WALK_EXERCISE_{word}")
            if not said:
                step(f"{word} exercise, dry", f"{word} candidate {contract}")
                return False
            if said != contract:
                step(f"{word} exercise", f"RECORD · WALK_EXERCISE_{word}={said} is not the candidate {contract}: "
                                        "nothing sent")
                return False
            done = record.get("exercised") or record["fop"].get("exercised")
            if done:
                step(f"{word} exercise", f"RECORD · an exercise is already recorded ({done}): nothing sent")
                return False
            return True

        # The highest strike with nothing held and a two-sided now quote: a far OTM call already
        # held (no bid, it can sit to expiry) is left alone, the buy never stacks onto it, and the gate
        # prices a market buy off the bid and ask alone.
        held_now, tried, cheap = fop_held(), [], None
        for k in sorted(standard.get("strikes") or [far], reverse=True):
            c = fop_name("C", k, standard.get("trading_class"))
            if c in held_now:
                continue
            if len(tried) == 15:
                break
            tried.append(c)
            quote = fop_read("quotes", f"symbols=future_option:{urllib.parse.quote(c)}")[1]
            book = qrow(quote)
            if book.get("bid") and book.get("ask"):
                cheap = c
                break
        if not cheap:
            step("Market Buy 1 of the highest quoted strike",
                 f"SKIP · no unheld {month} call with a bid and an ask; tried {tried}, held {json.dumps(held_now)}")
        elif market(cheap, "Buy"):
            wait_for(lambda: held_net(cheap) == 1, 30)
            pos = held(cheap)
            fills = get(f"/read/trading/{acct}/fills")[1]
            fill = next((f.get("price") for f in reversed(fills if isinstance(fills, list) else [])
                         if spelled(f) == cheap), None)
            # A fill's price is a Decimal string.
            fill = float(fill) if fill else None
            step(f"positions {cheap}", f"{json.dumps(pos)}", f"fill {fill}")
            print(f"    RECORD · {cheap} basis {(pos or {}).get('basis')} beside the fill {fill} "
                  f"(IB's avg_cost / multiplier)")
            tick = tick_at(inst, fill, 0.25)
            at = lambda k: f"{max(tick, math.floor(fill * k / tick) * tick):g}"
            if fill and float(at(0.15)) > 0.7 * fill:
                step(f"OCO on the {cheap} held", f"RECORD · the one-tick floor {at(0.15)} is above "
                                                             f"0.7 × the fill {fill}: nothing placed")
            elif fill:
                rest_and_cancel(f"OCO on the {cheap} held (tp {at(3)}, sl {at(0.15)})",
                                order(FOP(cheap), "Sell", exits=[tranche(at(3), at(0.15))]), measured=True,
                                basis=f"fill {fill}", ref_price=per_contract(cheap))
            exercise(cheap, "do_not_exercise")
            if exercising:
                exercise(cheap, "exercise")
            else:
                step(f"exercise {cheap}", "SKIP · WALK_EXERCISE unset: no exercise")
            if held(cheap):
                market(cheap, "Sell")

        itm_k = max((k for k in standard.get("strikes") or [] if k < fut_last), default=None)
        itm = itm_k is not None and fop_name("C", itm_k, standard.get("trading_class"))
        if not itm:
            step("the ITM call", f"RECORD · no {month} strike below {fut_last}")
        elif not exercising:
            step(f"ITM exercise {itm}", "SKIP · WALK_EXERCISE unset: no exercise")
        elif gated("ITM", itm):
            if not market(itm, "Buy"):
                print(f"    RECORD · the market buy of {itm} did not fill: no exercise sent")
            elif not exercise(itm, "exercise"):
                market(itm, "Sell")
    except Done:
        pass
    finally:
        step("fop phase exit: cancel what it placed")
        check(bool(cancel_working(acct, placed)), "no ibkr order is left working")

elif phase == "crypto":
    crypto_phase()

elif phase == "index":
    index_phase()

elif phase == "cleanup":
    st, body, rows = bind(mint=False)
    step("bind the paper row", f"link {st} {body}", f"bound {[r['id'] for r in rows]}")
    check(bool(rows), "an ibkr paper row is bound")
    acct = account()
    left = cancel_working(acct)
    step("cleanup", f"working now {[o.get('intent_id') or o.get('order_id') for o in orders(acct) if o.get('state') in WORKING or o.get('venue_held')]}")
    check(bool(left), "no ibkr order is working")
    record, placed = walk_record(), []
    fop = record.get("fop") or {}
    fronts = {(record.get("future_order") or {}).get("front"), fop.get("future"),
              (fop.get("exercised") or {}).get("future")}
    # An exercise lands the future venue-held, which positions/<front>/close refuses: an explicit
    # market order for exactly the net closes it.
    for front in sorted(f for f in fronts if f):
        net = held_net(front)
        if net == 0:
            continue
        side = "Sell" if net > 0 else "Buy"
        kind = order(FUTURE(front), side, f"{abs(net):g}", entry="Market")
        st, body, new = place_on(acct, placed, "future", f"Market {side} {abs(net):g} {front}", kind)
        flat = wait_for(lambda: held_net(front) == 0, 60)
        step(f"flatten {front} (net {net:g})", f"place {st} {body}", f"row {json.dumps(new)[:300]}",
             f"net now {held_net(front)}")
        check(bool(flat), f"{front} is flat")
        if flat and front == (fop.get("exercised") or {}).get("future"):
            del fop["exercised"]
            save_record(record)
    held = next((p for p in get(f"/read/trading/{acct}/account")[1].get("positions") or []
                 if p.get("symbol") == "BTC/USD"), {})
    net = float(held.get("net") or 0)
    if net > 0:
        kind = order({"Crypto": {"pair": "BTC/USD"}}, "Sell", str(held["net"]), "Ioc", "Market")
        st, body, new = place_on(acct, placed, "crypto", f"Market Sell {held['net']} BTC/USD", kind)
        flat = wait_for(lambda: held_net("BTC/USD") == 0, 60)
        step(f"sell BTC/USD (net {held['net']})", f"place {st} {body}", f"row {json.dumps(new)[:300]}",
             f"net now {held_net('BTC/USD')}")
        check(bool(flat), "BTC/USD is flat")
    held_fop = fop_held()
    if held_fop and not globex_open(time.time()):
        step("flatten the future options", f"held {json.dumps(held_fop)}")
        check(False, "FOP held outside Globex: run cleanup in Globex hours")
    elif held_fop:
        for contract, net in sorted(held_fop.items()):
            side = "Sell" if net > 0 else "Buy"
            kind = order(FOP(contract), side, f"{abs(net):g}", entry="Market")
            st, body, new = place_on(acct, placed, "future_option", f"Market {side} {abs(net):g} {contract}", kind,
                                     per_contract(contract))
            flat = wait_for(lambda: contract not in fop_held(), 60)
            step(f"flatten {contract} (net {net:g})", f"place {st} {body}", f"row {json.dumps(new)[:300]}")
            quote = fop_read("quotes", f"symbols=future_option:{urllib.parse.quote(contract)}")[1]
            bid = qrow(quote).get("bid")
            if not flat and not bid:
                print(f"    RECORD · no bid for {contract}: held until one shows")
        left_fop = fop_held()
        step("the future options after the flatten", f"held {json.dumps(left_fop)}")
        check(not left_fop, "every future option is flat")
    if placed:
        check(bool(cancel_working(acct, placed)), "no flattening order is left working")

print(f"\n{'PASS' if not fails else 'FAIL'} · {phase}: {len(fails)} failed" + (f" ({'; '.join(fails)})" if fails else ""))
sys.exit(1 if fails else 0)
