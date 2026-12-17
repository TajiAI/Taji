#!/usr/bin/env python3
"""The Tradovate walk (unmeasured: plugins/tradovate/README.md `## Open`), against the user's demo account.

Usage: tradovate_walk.py <port> link|account|margin|order|bracket|oco|plan|multibracket|fees|reference|cleanup.
Each phase prints numbered PASS/FAIL checkpoints and exits non-zero on a failed
check. The operator owns the kernel (see AGENTS.md); this
script never boots one. `link` opens the vault and posts the demo login;
`account` reads the row's book, money and positions; `margin` reads the
venue's margin, liquidation state and auto-liq limits off the account node; `order` rests a Buy Limit
qty 1 on MNQ's front at 0.7x its last daily close (snapped to the 0.25 tick),
takes its intent id off its own `/ws/live` frame, reads it Working, cancels it
and reads it Canceled; `bracket` rests a Buy Limit at 0.7x with a take-profit
at 0.8x and a stop at 0.6x (one `order/placeoso`), reads it Working, moves the
entry up one tick, cancels the group and reads it Canceled, which the adapter
answers only once no member works; `oco` refuses unless the row holds the
contract, then rests the exit pair on the held qty (take-profit 1.3x, stop
0.7x for a long; the mirror for a short) and cancels it; `plan` stages a Buy
Limit qty 2 at 0.7x, opens an exit plan of two pairs (take-profits 0.8x and
0.85x, stops 0.6x) through `plans/open` and `plans/legs/create`, arms it as two
one-tranche bracket `Order`s, moves TP1 up one tick, cancels both and reads the plan gone;
`multibracket` arms the same plan as ONE `Order` of two tranches
(`orderStrategy/startorderstrategy`), reads a pre-fill TP1 reprice `failed`
and cancels it; then, in a CME session only, arms one at a marketable limit
(1.02x), reads the venue's four members off its own demo session and checks
each exit sits at the plan's own price (`absPrice`), whatever the fill,
reprices TP1, interrupts it and closes the position;
`fees` (CME session
only) buys one front contract at market, closes it with `positions/<c>/close`,
reads each fill's `fee`, then rests a Buy Limit qty 10000 at 0.5x and reads it
Rejected with a reason in `why` (SKIP when the demo accepts it; FAIL when Taji
refuses it before the venue); `reference` reads the front's `get/search` and
`get/instrument` off provider `tradovate`, twice, the second off the cache, then its `get/details`;
`cleanup` cancels every working order on the row.

Env: TAJI_STATE_DIR (required), TRADOVATE_NAME, TRADOVATE_PASSWORD, TRADOVATE_CID, TRADOVATE_SEC (link:
read here and posted to the kernel alone, never printed), GATE_VAULT_PASSWORD
(link: seals a vault it mints; unlocks a locked one), WALK_CONTRACT (order:
the front, else the quarterly month this script computes), WALK_LAST (order:
the price 0.7x is set off, else the contract's last daily close off whichever
bars provider is linked; Tradovate serves none). `multibracket` reads
TRADOVATE_* again for its own read-only demo session.

Guards: a live tradovate row in link.accounts stops every phase before its
first call, and every phase but `link` refuses to start unless the row it acts
on is `tradovate_paper_*`.
"""
import json, math, os, re, sys, time
from decimal import Decimal
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "..", "engine", "crates", "taji", "scripts"))
import walklog, wslive, wirearrow
import urllib.error, urllib.request
from datetime import date, datetime
from zoneinfo import ZoneInfo

PHASES = ("link", "account", "margin", "order", "bracket", "oco", "plan", "multibracket", "fees", "reference", "cleanup")
if len(sys.argv) != 3 or sys.argv[2] not in PHASES:
    print(f"usage: tradovate_walk.py <port> {'|'.join(PHASES)}"); sys.exit(2)
port, phase = int(sys.argv[1]), sys.argv[2]
base = f"http://127.0.0.1:{port}"
state_dir = walklog.state_dir()
WORKING = ("PendingIntent", "Acked", "PartiallyFilled")
TICK = 0.25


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


def rows(live):
    return [r for r in (get("/read/link/accounts")[1] or []) if r.get("brokerage") == "tradovate" and bool(r.get("live")) == live]


if rows(live=True):
    print(f"a live tradovate row is linked ({[r['id'] for r in rows(True)]}); this walk runs on demo alone. Nothing was called.")
    sys.exit(2)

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


def account():
    paper = [r for r in rows(live=False) if re.fullmatch(r"tradovate_paper_\d{4}(_\d+)?", r["id"])]
    if not paper:
        print("no tradovate_paper_ row: run `link` first. Nothing was called."); sys.exit(1)
    return paper[0]["id"]


def orders(acct):
    st, body = get(f"/read/trading/{acct}/orders?working=1")
    return body["rows"] if st == 200 and isinstance(body, dict) else []


def order_row(acct, intent_id):
    st, body = get(f"/read/trading/{acct}/orders/{intent_id}")
    return body if st == 200 and isinstance(body, dict) else None


def intent_of(conn, acct, secs):
    """The intent id of the first `orders/<id>` frame of `acct`: every place
    lands one, refused or not, and the venue holds that id as `clOrdId`."""
    path = re.compile(rf"trading/{re.escape(acct)}/orders/([0-9a-f-]{{36}})")
    for header in wslive.changes(conn, secs):
        found = path.fullmatch(header.get("path") or "")
        if found: return found.group(1)
    return None


def front():
    """MNQ's quarterly front: this quarter's month until its 10th, then the next."""
    if os.environ.get("WALK_CONTRACT"): return os.environ["WALK_CONTRACT"]
    today = date.today()
    year, month = today.year, ((today.month - 1) // 3 + 1) * 3
    if month == today.month and today.day >= 10:
        month += 3
    if month > 12:
        year, month = year + 1, month - 12
    return f"MNQ{'HMUZ'[month // 3 - 1]}{year % 100:02d}"


def last_close(contract):
    if os.environ.get("WALK_LAST"): return float(os.environ["WALK_LAST"])
    now = int(time.time())
    st, body = get(f"/get/bars?symbols=future:{contract}&timeframe=D&from={now - 14 * 86400}&to={now}",
                   timeout=300)
    closes = body.column("close") if isinstance(body, wirearrow.Arrow) else None
    if st != 200 or not closes:
        print(f"no {contract} daily close ({st}: {json.dumps(body, default=str)[:200]}); set WALK_LAST. Nothing was placed.")
        sys.exit(1)
    return float(closes[-1])


def snap(px):
    return math.floor(px / TICK) * TICK


def rest_reprice_cancel(acct, contract, name, kind, last, move_to=None):
    """Place `kind`, read it Working, move its entry to `move_to` when given,
    cancel it, read it Canceled."""
    placed = []
    conn = wslive.open(port, token())
    try:
        st, body = post("/verb/trading/orders/future/place", {
            "kind": kind, "account": acct, "live": False, "ref_price": f"{last:.2f}"})
        intent_id = intent_of(conn, acct, 30) if st == 202 else None
        if intent_id: placed.append(intent_id)
        working = wait_for(lambda: (order_row(acct, intent_id) or {}).get("state") == "Acked", 30) if intent_id else None
        step(f"{contract} {name}", f"kind {json.dumps(kind)}", f"place {st} {body}",
             f"row {json.dumps(order_row(acct, intent_id) if intent_id else None)[:500]}")
        check(st == 202 and bool(intent_id), f"the {name} is routed to {acct}")
        check(bool(working), f"the {name} reads Working (Acked)")
        if move_to is not None and working:
            rst, rbody = post(f"/verb/trading/{acct}/orders/{intent_id}/reprice",
                              {"price": f"{move_to:.2f}", "live": False})
            moved = wait_for(lambda: float((order_row(acct, intent_id) or {}).get("limit_now") or 0) == move_to, 30)
            step(f"move the entry to {move_to:.2f}", f"reprice {rst} {rbody}",
                 f"row {json.dumps(order_row(acct, intent_id))[:500]}")
            check(bool(moved), "the entry reprices in place (order/modifyorder)")
        cst, cbody = post(f"/verb/trading/{acct}/orders/{intent_id}/cancel") if intent_id else (None, None)
        ended = wait_for(lambda: (order_row(acct, intent_id) or {}).get("state") == "Canceled", 30) if intent_id else None
        step(f"cancel the {name}", f"cancel {cst} {cbody}",
             f"row {json.dumps(order_row(acct, intent_id) if intent_id else None)[:500]}")
        check(bool(ended), f"the {name} reads Canceled: no member works")
    finally:
        conn.close()
        cancel_working(acct, placed)


REJECT_REASONS = (
    "AccountClosed", "AdvancedTrailingStopUnsupported", "AnotherCommandPending", "BackMonthProhibited",
    "ExecutionProviderNotConfigured", "ExecutionProviderUnavailable", "InvalidContract", "InvalidPrice",
    "LiquidationOnly", "LiquidationOnlyBeforeExpiration", "MaxOrderQtyIsNotSpecified", "MaxOrderQtyLimitReached",
    "MaxPosLimitMisconfigured", "MaxPosLimitReached", "MaxTotalPosLimitReached", "MultipleAccountPlanRequired",
    "NoQuote", "NotEnoughLiquidity", "OtherExecutionRelated", "ParentRejected", "RiskCheckTimeout",
    "SessionClosed", "TooLate", "TradingLocked", "TrailingStopNonOrderQtyModify", "Unauthorized",
    "UnknownReason", "Unsupported")


def cme_open():
    """Globex equity-index hours: Sunday 17:00 to Friday 16:00 Central, less the 16:00-17:00 break."""
    now = datetime.now(ZoneInfo("America/Chicago"))
    day, hour = now.weekday(), now.hour
    if day == 5 or (day == 6 and hour < 17) or (day == 4 and hour >= 16):
        return False
    return hour != 16


def place(acct, kind, last, name):
    """Place `kind`; its intent id off `/ws/live`, or None."""
    conn = wslive.open(port, token())
    try:
        st, body = post("/verb/trading/orders/future/place", {
            "kind": kind, "account": acct, "live": False, "ref_price": f"{last:.2f}"})
        return st, body, intent_of(conn, acct, 30) if st == 202 else None
    finally:
        conn.close()


def fills_of(acct, pred):
    st, body = get(f"/read/trading/{acct}/fills")
    return [f for f in (body if st == 200 and isinstance(body, list) else []) if pred(f)]


def decimal_text(v):
    return isinstance(v, str) and re.fullmatch(r"-?\d+(\.\d+)?", v) is not None


def held(acct, contract):
    return next((float(p.get("net") or 0) for p in get(f"/read/trading/{acct}/account")[1].get("positions") or []
                 if p.get("symbol") == contract), 0.0)


def plan_of(acct, contract):
    """The position management on `contract`, else None (its node 404s)."""
    st, body = get(f"/read/trading/{acct}/plans/future:{contract}")
    return body if st == 200 else None


def discard(acct, contract):
    post(f"/verb/trading/{acct}/plans/discard", {"symbol": f"future:{contract}"})


def two_pairs(acct, contract, entry, last, tp1, tp2, sl):
    """Stage a Buy Limit qty 2 at `entry`, open a plan of one pair and add a
    second through `plans/legs/create`; the stage answer's `rev`, which the arm names."""
    P = f"/verb/trading/{acct}"
    st, body = post(f"{P}/draft/stage", {"symbol": f"future:{contract}", "price": f"{entry:.2f}", "spot": f"{last:.2f}",
                                        "side": "buy", "qty": "2", "order_type": "limit", "live": False})
    rev = body.get("rev") if isinstance(body, dict) else None
    draft = get(f"/read/trading/{acct}/draft")[1] or {}
    step(f"stage {contract} Buy Limit {entry:.2f} qty 2 (last {last:.2f})", f"stage {st} {json.dumps(body)[:200]}",
         f"draft {json.dumps(draft)[:300]}")
    check(st == 200 and draft.get("qty") == "2" and draft.get("order_type") == "limit", "the draft stages qty 2 as a limit")
    st, body = post(f"{P}/plans/open", {"symbol": f"future:{contract}", "pairs": [{"take": f"{tp1:.2f}", "stop": f"{sl:.2f}"}]})
    lst, lbody = post(f"{P}/plans/legs/create", {"symbol": f"future:{contract}", "take": f"{tp2:.2f}", "stop": f"{sl:.2f}"})
    plan = (plan_of(acct, contract) or {})
    tranches = [t for t in plan.get("tranches") or [] if t.get("qty") != "0"]
    step("plans/open one pair, plans/legs/create the second", f"open {st} {json.dumps(body)[:200]} create {lst} {json.dumps(lbody)[:200]}",
         f"tranches {json.dumps(tranches)}")
    check(st == 200 and lst == 200, "the plan opens and takes a second pair")
    check([t.get("qty") for t in tranches] == ["1", "1"], "two tranches of one contract each")
    return rev


def future_of(contract):
    """`ESZ26` (or `ESZ6`, this decade's, the next once past) as the kernel's `Future`."""
    root, code, yy = re.fullmatch(r"([A-Z0-9]{1,3})([FGHJKMNQUVXZ])(\d{1,2})", contract).groups()
    this = datetime.now().year
    year = 2000 + int(yy) if len(yy) == 2 else this - this % 10 + int(yy)
    return {"Future": {"root": root, "year": year + (10 if year < this else 0), "month": "FGHJKMNQUVXZ".index(code) + 1}}


def future_order(contract, side, qty, tif="Day", entry=None, exits=()):
    """The `Order` kind on a dated future: an entry, exit tranches, or both."""
    body = {"instrument": future_of(contract), "side": side, "qty": qty, "tif": tif}
    if entry is not None: body["entry"] = entry
    if exits: body["exits"] = list(exits)
    return {"Order": body}


def exits_on(o, contract):
    """An order row's exit tranches when it is an `Order` on `contract`, else None."""
    body = ((o.get("intent") or {}).get("kind") or {}).get("Order") or {}
    if body.get("instrument") != future_of(contract): return None
    return body.get("exits") or []


def multibrackets(acct, contract):
    return [o for o in orders(acct) if len(exits_on(o, contract) or []) > 1]


def arm_one(acct, contract, state, rev):
    """`plans/arm` naming the staged entry's `rev` and the plan's, then the one multibracket row once it reads `state`."""
    st, body = post(f"/verb/trading/{acct}/plans/arm", {"symbol": f"future:{contract}", "rev": rev, "plan_rev": (plan_of(acct, contract) or {}).get("rev"), "live": False}, timeout=120)
    def one():
        rows = [o for o in multibrackets(acct, contract) if o.get("state") in WORKING + ("Filled",)]
        return rows if len(rows) == 1 and rows[0].get("state") == state else None
    got = wait_for(one, 60 if state == "Filled" else 30)
    plan = (plan_of(acct, contract) or {})
    legs = plan.get("legs") or []
    rows = [o for o in multibrackets(acct, contract) if o.get("state") in WORKING + ("Filled",)]
    step("plans/arm", f"arm {st} {json.dumps(body)[:200]}",
         f"orders {json.dumps([(o.get('intent_id'), o.get('state'), o.get('held')) for o in rows])[:900]}",
         f"legs {json.dumps([(l.get('label'), l.get('price'), l.get('qty'), l.get('state')) for l in legs])}")
    return (got[0] if got else None), rows, plan, legs


def reprice_tp1(acct, contract, legs, conn):
    """TP1 up one tick: the reprice's status and every `failed` frame on the plan for 10 s."""
    tp_leg = next((l for l in legs if l.get("label") == "TP1"), None)
    if not tp_leg: return None, None, ""
    to = float(tp_leg["price"]) + TICK
    st, body = post(f"/verb/trading/{acct}/orders/{tp_leg['id']}/reprice", {"price": f"{to:.2f}", "live": False}, timeout=60)
    plan_failed = [json.dumps({k: v for k, v in header.items() if k not in ("type", "seq")})
                   for header in wslive.changes(conn, 10)
                   if header.get("type") == "failed" and header.get("path") == f"trading/{acct}/plans/future:{contract}"]
    return (tp_leg["price"], to), (st, body), plan_failed


class Demo:
    """A read-only session of the walk's own on the demo host: the venue's
    record of the strategy's members, which Taji's book does not carry."""
    URL = "https://demo.tradovateapi.com/v1"

    def __init__(self):
        import uuid
        body = {"name": os.environ["TRADOVATE_NAME"], "password": os.environ["TRADOVATE_PASSWORD"],
                "appId": "Taji walk", "appVersion": "1", "deviceId": str(uuid.uuid4()),
                "cid": os.environ["TRADOVATE_CID"], "sec": os.environ["TRADOVATE_SEC"]}
        answer = self.call("POST", "/auth/accesstokenrequest", body, auth=False)
        self.token = answer.get("accessToken") if isinstance(answer, dict) else None
        if not self.token:
            raise RuntimeError(f"demo login: {', '.join(sorted(answer)) if isinstance(answer, dict) else answer}")

    def call(self, method, path, body=None, auth=True):
        headers = {"content-type": "application/json"}
        if auth: headers["authorization"] = f"Bearer {self.token}"
        req = urllib.request.Request(self.URL + path, data=None if body is None else json.dumps(body).encode(),
                                     method=method, headers=headers)
        with urllib.request.urlopen(req, timeout=30) as r:
            return json.loads(r.read().decode())

    def strategy(self, uuid_):
        return next((s for s in self.call("GET", "/orderStrategy/list") if s.get("uuid") == uuid_), None)

    def members(self, strategy_id):
        """(label, order id, ordStatus, action, orderType, price, stopPrice) per
        member, in three calls: the venue answers 429 past roughly two a second
        across the user's sessions, the kernel's own included."""
        links = self.call("GET", f"/orderStrategyLink/deps?masterid={strategy_id}")
        orders = {o["id"]: o for o in self.call("GET", "/order/list")}
        versions = {}
        for v in self.call("GET", "/orderVersion/list"):
            if v.get("id", 0) >= versions.get(v["orderId"], {}).get("id", 0):
                versions[v["orderId"]] = v
        out = []
        for link in links:
            o, v = orders.get(link["orderId"], {}), versions.get(link["orderId"], {})
            out.append((link.get("label"), link["orderId"], o.get("ordStatus"), o.get("action"),
                        v.get("orderType"), v.get("price"), v.get("stopPrice")))
        return out


def cancel_working(acct, placed=()):
    for intent_id in list(placed) + [o["intent_id"] for o in orders(acct) if o.get("state") in WORKING]:
        o = order_row(acct, intent_id)
        if o is None or o.get("state") in WORKING:
            st, body = post(f"/verb/trading/{acct}/orders/{intent_id}/cancel")
            print("    cancel", intent_id, st, body)
    return wait_for(lambda: not [o for o in orders(acct) if o.get("state") in WORKING], 30)


if phase == "link":
    names = {k: f"TRADOVATE_{k.upper()}" for k in ("name", "password", "cid", "sec")}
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
    st, body = post("/verb/link/venue/link", {"venue": "tradovate", "env": "paper", **secret}, timeout=120)
    bound = [r for r in wslive.linked(port, token(), body) if r.get("bound")]
    link = get("/read/link")[1]
    venue = (link.get("venues") or {}).get("tradovate") or {}
    step("link the demo login", f"status {st} error {body.get('error') if isinstance(body, dict) else body}",
         f"venues.tradovate {json.dumps(venue)}", f"rows {json.dumps(rows(live=False))}")
    check(st == 200, "venue/link answers 200")
    check(venue.get("method") == "login", "venues.tradovate reads method login")
    check(venue.get("sealed", {}).get("paper") is True, "the demo record is sealed")
    check(bool(bound) and bound[0]["id"].startswith("tradovate_paper_"), "a tradovate_paper_<last4> row is bound")
    print("\nNext: ui/quit, relaunch on the same state dir, then `account` reads the row bound after relaunch.")

elif phase == "account":
    acct = account()
    st, node = get(f"/read/trading/{acct}/account")
    node = node if isinstance(node, dict) else {}
    money = node.get("money")
    step(f"trading/{acct}/account", f"{st} money {json.dumps(money)}", f"positions {json.dumps(node.get('positions'))[:400]}")
    check(st == 200, "the account reads 200")
    check(isinstance(money, dict) and money.get("equity") is not None, "money reads the venue's netLiq as equity")
    check(isinstance(node.get("positions"), list), "positions read as a list")
    check(not re.search(r"\bDEMO\d{5,}\b", json.dumps(node)), "the account carries no account number")

elif phase == "margin":
    acct = account()
    st, node = get(f"/read/trading/{acct}/account")
    node = node if isinstance(node, dict) else {}
    margin = node.get("margin")
    step(f"trading/{acct}/account margin", f"{st} margin {json.dumps(margin)}")

    def number(v):
        try: return isinstance(v, str) and math.isfinite(float(v))
        except ValueError: return False

    check(isinstance(margin, dict), "margin reads as an object")
    margin = margin if isinstance(margin, dict) else {}
    check(number(margin.get("initial")), "initial parses as a number (marginSnapshot)")
    check(number(margin.get("maintenance")), "maintenance parses as a number (marginSnapshot)")
    check(isinstance(margin.get("liquidation_only"), bool), "liquidation_only is a bool (accountRiskStatus)")
    check(isinstance(margin.get("limits"), dict), "limits read as an object (userAccountAutoLiq)")
    check(not re.search(r"DEMO\d{5,}", json.dumps(node)), "the account carries no account number")

elif phase == "order":
    acct, contract = account(), front()
    last = last_close(contract)
    limit = snap(last * 0.7)
    kind = future_order(contract, "Buy", "1", entry={"Limit": f"{limit:.2f}"})
    rest_reprice_cancel(acct, contract, f"Buy Limit {limit:.2f} (0.7x {last:.2f}) Day", kind, last)

elif phase == "bracket":
    acct, contract = account(), front()
    last = last_close(contract)
    entry = snap(last * 0.7)
    kind = future_order(contract, "Buy", "1", entry={"Limit": f"{entry:.2f}"},
                        exits=[{"qty": "1", "take": f"{snap(last * 0.8):.2f}", "stop": {"price": f"{snap(last * 0.6):.2f}"}}])
    rest_reprice_cancel(acct, contract, f"bracket Buy Limit {entry:.2f} (0.7x {last:.2f})", kind, last,
                        move_to=entry + TICK)

elif phase == "oco":
    acct, contract = account(), front()
    held = next((float(p.get("net") or 0) for p in get(f"/read/trading/{acct}/account")[1].get("positions") or []
                 if p.get("symbol") == contract), 0.0)
    if not held:
        print(f"no {contract} position on {acct}: an OCO exits a held position. Nothing was placed."); sys.exit(1)
    last = last_close(contract)
    long = held > 0
    tp, sl = (snap(last * 1.3), snap(last * 0.7)) if long else (snap(last * 0.7), snap(last * 1.3))
    kind = future_order(contract, "Sell" if long else "Buy", f"{abs(held):g}",
                        exits=[{"qty": f"{abs(held):g}", "take": f"{tp:.2f}", "stop": {"price": f"{sl:.2f}"}}])
    rest_reprice_cancel(acct, contract, f"OCO on {held:g} held (tp {tp:.2f}, stop {sl:.2f})", kind, last)

elif phase == "plan":
    acct, contract = account(), front()
    last = last_close(contract)
    entry, tick = snap(last * 0.7), TICK
    P = f"/verb/trading/{acct}"
    discard(acct, contract); post(f"{P}/draft/clear")
    placed = []
    try:
        rev = two_pairs(acct, contract, entry, last, snap(last * 0.8), snap(last * 0.85), snap(last * 0.6))
        conn = wslive.open(port, token())
        try:
            st, body = post(f"{P}/plans/arm", {"symbol": f"future:{contract}", "rev": rev, "plan_rev": (plan_of(acct, contract) or {}).get("rev"), "live": False}, timeout=120)
            def brackets():
                rows = [o for o in orders(acct) if len(exits_on(o, contract) or []) == 1
                        and o.get("state") in WORKING]
                placed[:] = [o["intent_id"] for o in rows]
                return rows if len(rows) == 2 and all(o.get("state") == "Acked" for o in rows) else None
            acked = wait_for(brackets, 30)
            plan = (plan_of(acct, contract) or {})
            legs = plan.get("legs") or []
            step("plans/arm", f"arm {st} {json.dumps(body)[:200]}",
                 f"orders {json.dumps([(o.get('intent_id'), o.get('state'), o.get('held')) for o in brackets() or []])[:700]}",
                 f"legs {json.dumps([(l.get('label'), l.get('price'), l.get('qty'), l.get('state')) for l in legs])}")
            check(bool(acked), "two bracket intents read Acked (two order/placeoso)")
            check(plan.get("armed") is True and len(legs) == 4 and all(l.get("state") == "WORKING" for l in legs),
                  "plan.legs reads four WORKING legs")
        finally:
            conn.close()
        tp_leg = next((l for l in legs if l.get("label") == "TP1"), None)
        if tp_leg:
            to = float(tp_leg["price"]) + tick
            st, body = post(f"{P}/orders/{tp_leg['id']}/reprice", {"price": f"{to:.2f}", "live": False}, timeout=60)
            def moved():
                pl = (plan_of(acct, contract) or {})
                held = [h for o in orders(acct) if o.get("intent_id") in placed for h in (o.get("held") or [])
                        if h.get("leg") == "take"]
                on_plan = any(l.get("label") == "TP1" and float(l.get("price") or 0) == to for l in pl.get("legs") or [])
                return (pl, held) if on_plan and any(float(h.get("price") or 0) == to for h in held) else None
            got = wait_for(moved, 30)
            step(f"TP1 {tp_leg['price']} -> {to:.2f}", f"reprice {st} {json.dumps(body)[:200]}",
                 f"answers {[ (order_row(acct, i) or {}).get('answer') for i in placed]}",
                 f"held {json.dumps(got[1] if got else None)}")
            check(bool(got), "TP1 moves up one tick at the venue (order/modifyorder) and on the plan")
        for intent_id in placed:
            post(f"{P}/orders/{intent_id}/cancel")
        ended = wait_for(lambda: all((order_row(acct, i) or {}).get("state") == "Canceled" for i in placed) or None, 30)
        plan = plan_of(acct, contract)
        step("cancel both brackets", f"states {[ (order_row(acct, i) or {}).get('state') for i in placed]}",
             f"plan {json.dumps(plan)[:200]}",
             f"working {[o.get('intent_id') for o in orders(acct) if o.get('state') in WORKING]}")
        check(bool(placed) and bool(ended), "both brackets read Canceled: no member works")
        check(plan is None, "the plan folds with its entries")
    finally:
        cancel_working(acct, placed)
        discard(acct, contract); post(f"{P}/draft/clear")

elif phase == "multibracket":
    acct, contract = account(), front()
    last = last_close(contract)
    P = f"/verb/trading/{acct}"
    discard(acct, contract); post(f"{P}/draft/clear")
    placed = []
    try:
        entry = snap(last * 0.7)
        rev = two_pairs(acct, contract, entry, last, snap(last * 0.8), snap(last * 0.85), snap(last * 0.6))
        row, rows, plan, legs = arm_one(acct, contract, "Acked", rev)
        placed[:] = [o["intent_id"] for o in rows]
        check(bool(row) and len(rows) == 1, "ONE two-tranche intent reads Acked (orderStrategy/startorderstrategy)")
        check(plan.get("armed") is True and len(legs) == 4 and all(l.get("state") == "WORKING" for l in legs),
              "plan.legs reads four WORKING legs")
        conn = wslive.open(port, token())
        try:
            moved, answer, failed = reprice_tp1(acct, contract, legs, conn)
        finally:
            conn.close()
        step(f"TP1 {moved} before the fill", f"reprice {answer}", f"failed frames {failed}")
        check(bool(failed), "the pre-fill TP1 reprice frames failed on the plan")
        for intent_id in placed:
            post(f"{P}/orders/{intent_id}/cancel")
        ended = wait_for(lambda: all((order_row(acct, i) or {}).get("state") == "Canceled" for i in placed) or None, 30)
        step("cancel the multibracket", f"states {[(order_row(acct, i) or {}).get('state') for i in placed]}",
             f"plan {json.dumps(plan_of(acct, contract))[:200]}",
             f"working {[o.get('intent_id') for o in orders(acct) if o.get('state') in WORKING]}")
        check(bool(placed) and bool(ended), "the multibracket reads Canceled: no member works")
    finally:
        cancel_working(acct, placed)
        discard(acct, contract); post(f"{P}/draft/clear")

    if not cme_open():
        print("\n    SKIP · the fill (step 2): CME Globex is closed; absPrice stays U.")
    elif held(acct, contract):
        check(False, f"{acct} already holds {contract}: the fill runs on a flat row")
    else:
        placed = []
        try:
            demo = Demo()
            limit = snap(last * 1.02)
            # 40 and 80 points above, 100 below: a fill better than the limit
            # would shift offsets off the fill, which the check below catches.
            tp1, tp2, sl = limit + 40, limit + 80, limit - 100
            rev = two_pairs(acct, contract, limit, last, tp1, tp2, sl)
            row, rows, plan, legs = arm_one(acct, contract, "Filled", rev)
            placed[:] = [o["intent_id"] for o in rows]
            check(bool(row), "the marketable multibracket reads Filled within 60 s")
            intent_id = placed[0] if placed else None
            fills = fills_of(acct, lambda f: f.get("id") == intent_id) if intent_id else []
            fill = (sum(float(f["price"]) * float(f["qty"]) for f in fills) / sum(float(f["qty"]) for f in fills)) if fills else None
            strategy = demo.strategy(intent_id) if intent_id else None
            def four():
                m = [x for x in demo.members(strategy["id"]) if x[3] == "Sell"] if strategy else []
                return m if len(m) == 4 and all(x[2] == "Working" for x in m) else None
            members = wait_for(four, 30, every=5) or (demo.members(strategy["id"]) if strategy else [])
            step(f"the venue's strategy {strategy and strategy.get('id')} ({strategy and strategy.get('status')})",
                 f"fill {fill} vs limit {limit:.2f}: gap {None if fill is None else round(limit - fill, 2)}",
                 *[f"member {m}" for m in members])
            check(bool(members) and len([m for m in members if m[3] == "Sell" and m[2] == "Working"]) == 4,
                  "four linked members work within 30 s")
            tps = sorted(m[5] for m in members if m[3] == "Sell" and m[4] == "Limit")
            stops = sorted(m[6] for m in members if m[3] == "Sell" and m[4] == "Stop")
            want_tp, want_sl = [tp1, tp2], [sl] * 2
            print(f"    take-profits {tps} want {want_tp}; stops {stops} want {want_sl}")
            check(len(tps) == 2 and all(abs(a - b) <= TICK for a, b in zip(tps, want_tp)),
                  "each take-profit sits at its target within a tick: absPrice")
            check(len(stops) == 2 and all(abs(a - b) <= TICK for a, b in zip(stops, want_sl)),
                  "each stop sits at its price within a tick")
            conn = wslive.open(port, token())
            try:
                plan = (plan_of(acct, contract) or {})
                moved, answer, failed = reprice_tp1(acct, contract, plan.get("legs") or legs, conn)
            finally:
                conn.close()
            after = demo.members(strategy["id"]) if strategy else []
            step("TP1 one tick after the fill (measured)", f"reprice {answer}", f"failed frames {failed}",
                 *[f"member {m}" for m in after])
            print(f"    measured: {'failed' if failed else 'no failed frame'}; TP prices now "
                  f"{sorted(m[5] for m in after if m[4] == 'Limit')}")
            for i in placed:
                post(f"{P}/orders/{i}/cancel")
            idle = wait_for(lambda: not [m for m in demo.members(strategy["id"]) if m[2] == "Working"], 30, every=5) \
                if strategy else None
            step("interrupt the strategy", f"members {demo.members(strategy['id']) if strategy else None}",
                 f"strategy {demo.strategy(intent_id) if intent_id else None}")
            check(bool(idle), "the interrupt leaves no member working")
        finally:
            for i in placed:
                post(f"{P}/orders/{i}/cancel")
            cancel_working(acct, placed)
            if held(acct, contract):
                cst, cbody = post(f"{P}/positions/{contract}/close", {"live": False})
                print("    close", cst, cbody)
                wait_for(lambda: held(acct, contract) == 0, 60)
            discard(acct, contract); post(f"{P}/draft/clear")
        step("position_close", f"held {held(acct, contract)}")
        check(held(acct, contract) == 0, "the row reads flat")
    plan = plan_of(acct, contract)
    step("cleanup", f"plan {json.dumps(plan)[:200]}", f"working {[o.get('intent_id') for o in orders(acct) if o.get('state') in WORKING]}")
    check(plan is None and not [o for o in orders(acct) if o.get("state") in WORKING] and held(acct, contract) == 0,
          "flat, orderless, no plan")

elif phase == "fees":
    acct, contract = account(), front()
    if not cme_open():
        print("SKIP: CME Globex is closed; `fees` fills at market. Nothing was placed.")
        sys.exit(0)
    last = last_close(contract)
    if held(acct, contract):
        print(f"{acct} already holds {contract}: run against a flat row. Nothing was placed."); sys.exit(1)
    placed = []
    try:
        kind = future_order(contract, "Buy", "1", entry="Market")
        st, body, intent_id = place(acct, kind, last, "Market Buy 1")
        if intent_id: placed.append(intent_id)
        filled = wait_for(lambda: (order_row(acct, intent_id) or {}).get("state") == "Filled", 60) if intent_id else None
        bought = wait_for(lambda: fills_of(acct, lambda f: f.get("id") == intent_id), 30) if filled else []
        step(f"{contract} Market Buy 1", f"place {st} {body}", f"fills {json.dumps(bought)}")
        check(bool(filled), "the market buy reads Filled within 60 s")
        check(bool(bought) and all(decimal_text(f.get("fee")) for f in bought), "its fill carries a decimal fee (fillFee)")

        before = {f.get("execution_id") for f in fills_of(acct, lambda f: True)}
        cst, cbody = post(f"/verb/trading/{acct}/positions/{contract}/close", {"live": False})
        flat = wait_for(lambda: held(acct, contract) == 0, 60)
        closing = wait_for(lambda: fills_of(acct, lambda f: f.get("execution_id") not in before
                                            and f.get("instrument") == future_of(contract)), 30) or []
        step(f"close {contract}", f"close {cst} {cbody}", f"fills {json.dumps(closing)}")
        check(bool(flat), "the row reads flat")
        check(bool(closing) and all(decimal_text(f.get("fee")) for f in closing), "the closing fill carries a decimal fee")

        limit = snap(last * 0.5)
        kind = future_order(contract, "Buy", "10000", entry={"Limit": f"{limit:.2f}"})
        st, body, intent_id = place(acct, kind, last, "Buy Limit 10000")
        if intent_id: placed.append(intent_id)
        ended = wait_for(lambda: (order_row(acct, intent_id) or {}).get("state") in ("Rejected", "Acked"), 30) \
            if intent_id else None
        row = order_row(acct, intent_id) if intent_id else None
        step(f"{contract} Buy Limit 10000 at {limit:.2f}", f"place {st} {body}", f"row {json.dumps(row)[:600]}")
        if (row or {}).get("state") == "Acked":
            print("    SKIP: the demo accepted qty 10000")
        elif not (row or {}).get("why") and str((row or {}).get("answer") or "").startswith("REFUSED"):
            check(False, f"Taji refused it before the venue ({row.get('answer')})")
        else:
            why = (row or {}).get("why") or ""
            check(bool(ended) and row.get("state") == "Rejected", "the qty 10000 order reads Rejected")
            check(any(w in why for w in REJECT_REASONS), f"why names a rejectReason ({why!r})")
    finally:
        cancel_working(acct, placed)
        if held(acct, contract):
            post(f"/verb/trading/{acct}/positions/{contract}/close", {"live": False})
            wait_for(lambda: held(acct, contract) == 0, 60)
    step("cleanup", f"held {held(acct, contract)}, working {[o.get('intent_id') for o in orders(acct) if o.get('state') in WORKING]}")
    check(held(acct, contract) == 0 and not [o for o in orders(acct) if o.get("state") in WORKING],
          "the row ends flat and orderless")

elif phase == "reference":
    account()
    contract = front()
    arrow = lambda body: body if isinstance(body, wirearrow.Arrow) else wirearrow.Arrow.empty()
    st, found = get("/get/search?class=future&search=MNQ&provider=tradovate")
    rows_found = arrow(found).rows
    step("data/search MNQ, provider tradovate", f"{st} source {found.source if isinstance(found, wirearrow.Arrow) else found}",
         f"rows {json.dumps(rows_found, default=str)[:600]}")
    check(st == 200 and any(r.get("symbol") == contract for r in rows_found), f"a row is the front, {contract}")
    for n_read in (1, 2):
        st, body = get(f"/get/instrument?symbols=future:{contract}&provider=tradovate")
        row = (arrow(body).rows or [{}])[0]
        src = body.source if isinstance(body, wirearrow.Arrow) else None
        step(f"data/instrument {contract}, read {n_read}", f"{st} source {src}", f"row {json.dumps(row, default=str)[:800]}")
        if n_read == 1:
            props = wirearrow.props(row)
            check(st == 200 and src in ("vendor", "store"), "the instrument answers off tradovate or the cache")
            check(row.get("tick_size") == Decimal("0.25"), "the tick is 0.25")
            check(row.get("multiplier") == Decimal("2"), "the multiplier is 2")
            check(isinstance(row.get("expiry_date"), date), "expiry_date is a date")
            check(isinstance(props.get("initial_margin"), (int, float)), "initial_margin is a number")
            check(isinstance((props.get("fees") or {}).get("exchange"), (int, float)), "fees.exchange is a number")
            check(row.get("tradable") is None, "tradable is null")
        else:
            check(st == 200 and src == "store", "the second read answers off the cache")
    st, body = get(f"/get/details?symbols=future:{contract}&provider=tradovate")
    row = (arrow(body).rows or [{}])[0]
    step(f"data/details {contract}", f"{st}", f"row {json.dumps(row, default=str)[:800]}")
    check(row.get("session_hours") == "17:00-16:00", "session_hours is the 17:00-16:00 CT session")
    check(row.get("session_liquid_hours") is None, "session_liquid_hours is null")

elif phase == "cleanup":
    acct = account()
    left = cancel_working(acct)
    step("cleanup", f"working now {[o.get('intent_id') for o in orders(acct) if o.get('state') in WORKING]}")
    check(bool(left), "no tradovate order is working")

print(f"\n{'FAIL' if fails else 'PASS'} · {phase}: {n} steps, {len(fails)} failed")
sys.exit(1 if fails else 0)
