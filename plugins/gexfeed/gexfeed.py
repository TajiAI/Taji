# SPDX-License-Identifier: Apache-2.0
"""Gexfeed (`outsider_gate.sh`'s scaffold and gex legs): a keyless process source of `index:$GEX` 1m bars
(history and live), live quotes (bid 99.95, ask 100.05 every second), and its option chain
(spot 100.00; 2 expiries 30 and 45 days from start, both inside a default chain read's 60 days
however New York's date trails UTC's, x strikes 90, 95, 100, 105, 110 x call and put, iv 0.20,
open interest 5000 calls / 500 puts, a put/call of 0.1, or swapped, 10, when `$HOME/regime` reads `short`).
Any other item is `404 not_listed`."""

import asyncio
import datetime
import os
import time

import taji

ITEM = "$GEX"
ROOT = "GEX"
STARTED = datetime.datetime.fromtimestamp(taji.now(), datetime.timezone.utc).date()
STRIKES = (90, 95, 100, 105, 110)
p = taji.plugin()


def price(cents):
    return f"{cents // 100}.{cents % 100:02d}"


def bar(ts_utc):
    """The bar opening at `ts_utc`: its open, close, high and low in cents around 100.00, its volume whole."""
    # A 100-minute triangle 94.00 to 106.00 about the chain's spot, so the candles cross the strikes at 95, 100 and 105.
    step = (ts_utc // 60) % 100
    base = 9_400 + 24 * min(step, 100 - step)
    return {"ts_utc": ts_utc, "open": price(base), "high": price(base + 30), "low": price(base - 20),
            "close": price(base + 12), "volume": str((ts_utc // 60) % 50 + 1)}


def regime():
    try:
        with open(os.path.join(os.environ["HOME"], "regime")) as f:
            return f.read().strip()
    except FileNotFoundError:
        return "long"


@p.read("bars")
def bars(ask):
    if ask["asked"] != ITEM:
        raise taji.Refused(404, "not_listed", f"gexfeed lists {ITEM} alone")
    if ask["words"].get("timeframe") != "1m":
        raise taji.Refused(400, "bad_ask", "gexfeed reads 1m bars alone")
    step = 60
    # Closed bars only: one closes at its open plus its step.
    last = min(ask["to"], int(taji.now()) - step + 1)
    first = -(-ask["from"] // step) * step
    return [bar(t) for t in range(first, last, step)]


# The Python SDK checks a read handler for every product in [[sources]], live-only ones included.
@p.read("quotes")
def quotes(ask):
    if ask["asked"] != ITEM:
        raise taji.Refused(404, "not_listed", f"gexfeed lists {ITEM} alone")
    return [{"bid_price": "99.95", "ask_price": "100.05", "delayed": False}, {"price": "100.00", "delayed": False}]


@p.read("chains")
def chains(ask):
    if ask["asked"] != ITEM:
        raise taji.Refused(404, "not_listed", f"gexfeed lists the options of {ITEM} alone")
    short = regime() == "short"
    call_oi, put_oi = (500, 5000) if short else (5000, 500)
    rows = []
    for days in (30, 45):
        expiry = (STARTED + datetime.timedelta(days=days)).strftime("%y%m%d")
        for strike in STRIKES:
            for right in "CP":
                bid = max(0, 100 - strike if right == "C" else strike - 100) + 2.0
                rows.append({
                    "contract": f"{ROOT}{expiry}{right}{strike * 1000:08d}",
                    "iv": "0.20",
                    "bid": f"{bid:.2f}",
                    "ask": f"{bid + 0.20:.2f}",
                    "open_interest": call_oi if right == "C" else put_oi,
                })
    return {"rows": rows, "spot": "100.00"}


@p.stream
async def stream(sub):
    if sub["asked"] != ITEM:
        return p.end(sub["sub"], 404, f"gexfeed streams {ITEM} alone")
    if sub["product"] == "quotes":
        while True:
            p.push(sub["sub"], [{"bid_price": "99.95", "ask_price": "100.05", "delayed": False}])
            await asyncio.sleep(1)
    if sub["words"]["timeframe"] != "1m":
        return p.end(sub["sub"], 404, "gexfeed streams 1m bars alone")
    minute = None
    while True:
        now = int(taji.now()) // 60 * 60
        if now != minute:
            minute = now
            p.push(sub["sub"], [{**bar(now - 60), "closed": True}])
        p.push(sub["sub"], [{**bar(now), "closed": False}])
        await asyncio.sleep(0.2)


p.run()
