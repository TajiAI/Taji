# SPDX-License-Identifier: Apache-2.0
"""Pyfeed (`outsider_gate.sh`'s reads leg): a keyless process source of `crypto:TOY/USD` bars at 1m and D, and a
delayed quote now (bid 99.95, ask 100.05, last 100.00), made up, and a book of five levels a side (bid 99.95
down and ask 100.05 up in 0.05 steps, a level's size 10 times its depth), read now and pushed whole every 0.2 s,
and the option chain of the equity `TOY` (spot 187.20; calls and puts at strikes 180, 190 and 200 expiring 30 and 60 days
after the day pyfeed starts, each with a bid of (strike - 170) / 10, one more for a put, and an ask 0.20 above),
and the earnings of `TOY`, two reports (2024-01-25 and 2024-04-25, after the close) read at `history`.
A bar's figures are a pure function of its `ts_utc` ([`bar`]), so the gate computes what any read answers; only
closed bars inside `[from, to)` are answered, any other item is `404 not_listed`, and each read ask is appended to
`$HOME/reads.log`. Live, a 1m sub is pushed the current minute's bar every 0.2 s with `closed: false` and each
minute's bar once, `closed: true`, as it ends; any other sub is ended 404. The set of subs being streamed is
appended to `$HOME/subs.log` each time a stream starts or ends, so its last line is `[]` once none is left."""

import asyncio
import datetime
import json
import os
import time

import taji

ITEM = "TOY/USD"
UNDERLYING = "TOY"
STARTED = datetime.datetime.fromtimestamp(taji.now(), datetime.timezone.utc).date()
STEP = {"1m": 60, "D": 86_400}
p = taji.plugin()


def price(cents):
    return f"{cents // 100}.{cents % 100:02d}"


def bar(ts_utc):
    """The bar opening at `ts_utc`: its open, close, high and low in cents around 100.00, its volume whole."""
    base = 10_000 + (ts_utc // 60) % 997
    return {"ts_utc": ts_utc, "open": price(base), "high": price(base + 7), "low": price(base - 5),
            "close": price(base + 3), "volume": str((ts_utc // 60) % 50 + 1)}


@p.read("bars")
def bars(ask):
    with open(os.path.join(os.environ["HOME"], "reads.log"), "a") as log:
        log.write(json.dumps(ask) + "\n")
    if ask["asked"] != ITEM:
        raise taji.Refused(404, "not_listed", f"pyfeed lists {ITEM} alone")
    step = STEP[ask["words"]["timeframe"]]
    # Closed bars only: one closes at its open plus its step.
    last = min(ask["to"], int(taji.now()) - step + 1)
    first = -(-ask["from"] // step) * step
    return [bar(t) for t in range(first, last, step)]


@p.read("quotes")
def quotes(ask):
    if ask["asked"] != ITEM:
        raise taji.Refused(404, "not_listed", f"pyfeed lists {ITEM} alone")
    return [{"bid_price": "99.95", "ask_price": "100.05", "delayed": True}, {"price": "100.00", "delayed": True}]


def book():
    """The whole book: level n of a side is 0.05 n past the touch and holds 10 (n + 1)."""
    return [{"side": side, "level": n, "price": price(touch + sign * 5 * n), "size": str(10 * (n + 1))}
            for side, touch, sign in (("bid", 9_995, -1), ("ask", 10_005, 1)) for n in range(5)]


@p.read("depth")
def depth(ask):
    if ask["asked"] != ITEM:
        raise taji.Refused(404, "not_listed", f"pyfeed lists {ITEM} alone")
    return book()


@p.read("chains")
def chains(ask):
    if ask["asked"] != UNDERLYING:
        raise taji.Refused(404, "not_listed", f"pyfeed lists the options of {UNDERLYING} alone")
    rows = []
    for days in (30, 60):
        expiry = (STARTED + datetime.timedelta(days=days)).strftime("%y%m%d")
        for strike in (180, 190, 200):
            for right in "CP":
                bid = (strike - 170) / 10 + (right == "P")
                rows.append({"contract": f"{UNDERLYING}{expiry}{right}{strike * 1000:08d}", "bid": f"{bid:.2f}", "ask": f"{bid + 0.2:.2f}"})
    return {"rows": rows, "spot": "187.20"}


EARNINGS = [
    {"report_date": "2024-01-25", "knowable": (2024, 1, 25, 21, 5), "fiscal_year": 2023, "fiscal_period": "Q4",
     "eps_estimate": "2.00", "eps_actual": "2.10"},
    {"report_date": "2024-04-25", "knowable": (2024, 4, 25, 20, 5), "fiscal_year": 2024, "fiscal_period": "Q1",
     "eps_estimate": "2.20", "eps_actual": "2.05"},
]


def utc(*ymdhm):
    return int(datetime.datetime(*ymdhm, tzinfo=datetime.timezone.utc).timestamp())


@p.read("earnings")
def earnings(ask):
    if ask["asked"] != UNDERLYING:
        raise taji.Refused(404, "not_listed", f"pyfeed lists the earnings of {UNDERLYING} alone")
    rows = []
    for e in EARNINGS:
        ts_utc = utc(*map(int, e["report_date"].split("-")), 0, 0)
        if (ask["from"] is None or ts_utc >= ask["from"]) and (ask["to"] is None or ts_utc < ask["to"]):
            rows.append({"symbol": UNDERLYING, "ts_utc": ts_utc, "report_date": e["report_date"], "knowable_utc": utc(*e["knowable"]),
                         "timing": "amc", **{k: e[k] for k in ("fiscal_year", "fiscal_period", "eps_estimate", "eps_actual")}})
    return rows


live = {}


def log_subs():
    with open(os.path.join(os.environ["HOME"], "subs.log"), "a") as log:
        log.write(json.dumps(list(live.values()), separators=(",", ":")) + "\n")


async def serve(sub):
    if sub["asked"] != ITEM:
        return p.end(sub["sub"], 404, f"pyfeed streams {ITEM} alone")
    if sub["product"] == "depth":
        while True:
            p.push(sub["sub"], book())
            await asyncio.sleep(0.2)
    if sub["words"]["timeframe"] != "1m":
        return p.end(sub["sub"], 404, "pyfeed streams 1m bars alone")
    minute = None
    while True:
        now = int(taji.now()) // 60 * 60
        if now != minute:
            minute = now
            p.push(sub["sub"], [{**bar(now - 60), "closed": True}])
        p.push(sub["sub"], [{**bar(now), "closed": False}])
        await asyncio.sleep(0.2)


@p.stream
async def stream(sub):
    live[sub["sub"]] = sub
    log_subs()
    try:
        await serve(sub)
    finally:
        del live[sub["sub"]]
        log_subs()


p.run()
