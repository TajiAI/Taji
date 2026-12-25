# SPDX-License-Identifier: Apache-2.0
"""The feel walk's market: 60 made-up equities, L00 to L59, whose quotes move `RATE` times a second each, and their 1m bars
over the last 5 days around the clock and daily ones over two years. Every figure is made up and seeded by the symbol and the minute, so two runs draw alike."""

import asyncio
import functools
import os
import random

import taji

RATE = float(os.environ.get("FEEL_RATE", "4"))
SYMBOLS = {f"L{n:02}" for n in range(60)}
SPAN = 5 * 86_400
p = taji.plugin()


def listed(item):
    if item not in SYMBOLS:
        raise taji.Refused(404, "not_listed", "loadfeed lists L00 to L59 alone")


@functools.lru_cache(maxsize=256)
def day(item, n):
    r = random.Random(f"{item} {n}")
    close = 100 + int(item[1:]) + r.gauss(0, 1)
    rows = []
    for minute in range(1440):
        o = close
        close = o * (1 + r.gauss(0, 0.0004))
        rows.append({"ts_utc": n * 86_400 + 60 * minute, "open": f"{o:.2f}", "high": f"{max(o, close) * 1.0002:.2f}",
                     "low": f"{min(o, close) * 0.9998:.2f}", "close": f"{close:.2f}", "volume": str(r.randint(5, 40) * 100)})
    return rows


def daily(item, first, last):
    """A bar a weekday over the last two years, closed ones alone."""
    rows = []
    for n in range(max(first, int(taji.now()) - 730 * 86_400) // 86_400, last // 86_400 + 1):
        if (n + 3) % 7 >= 5 or not first <= n * 86_400 < last:
            continue
        r = random.Random(f"{item} D {n}")
        o, close = (100 + int(item[1:]) + r.gauss(0, 2) for _ in range(2))
        rows.append({"ts_utc": n * 86_400, "open": f"{o:.2f}", "high": f"{max(o, close) + 1:.2f}", "low": f"{min(o, close) - 1:.2f}",
                     "close": f"{close:.2f}", "volume": str(r.randint(10, 90) * 10_000)})
    return rows


def bar(item, at):
    return day(item, at // 86_400)[at % 86_400 // 60]


def price(item, tick):
    at = int(taji.now())
    b = bar(item, at)
    low, high = float(b["low"]), float(b["high"])
    return low + (high - low) * random.Random(f"{item} {at} {tick}").random()


def quote(item, tick=0):
    last = price(item, tick)
    return {"bid_price": f"{last - 0.01:.2f}", "ask_price": f"{last + 0.01:.2f}", "delayed": False}


@p.read("bars")
def bars(ask):
    listed(ask["asked"])
    at = int(taji.now())
    if ask["words"].get("timeframe") == "D":
        return daily(ask["asked"], ask["from"] or 0, min(ask["to"] or at, at - 86_400))
    first = max(ask["from"] or 0, at - SPAN)
    last = min(ask["to"] if ask["to"] is not None else at, at - 59)
    return [b for n in range(first // 86_400, last // 86_400 + 1) for b in day(ask["asked"], n) if first <= b["ts_utc"] < last]


@p.read("quotes")
def quotes(ask):
    listed(ask["asked"])
    return [quote(ask["asked"]), {"price": f"{price(ask['asked'], 0):.2f}", "delayed": False}]


@p.stream
async def stream(sub):
    item, tick = sub["asked"], 0
    if item not in SYMBOLS:
        return p.end(sub["sub"], 404, "loadfeed streams L00 to L59 alone")
    if sub["product"] == "bars" and sub["words"]["timeframe"] != "1m":
        return p.end(sub["sub"], 404, "loadfeed streams 1m bars alone")
    minute = None
    while True:
        tick += 1
        if sub["product"] == "quotes":
            p.push(sub["sub"], [quote(item, tick)])
        else:
            at = int(taji.now())
            if minute is not None and at // 60 != minute:
                p.push(sub["sub"], [{**bar(item, at - 60), "closed": True}])
            minute = at // 60
            p.push(sub["sub"], [{**bar(item, at), "close": f"{price(item, tick):.2f}", "closed": False}])
        await asyncio.sleep(1 / RATE)


p.run()
