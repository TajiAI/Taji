# SPDX-License-Identifier: Apache-2.0
"""Samplefeed (`docs_capture.sh`'s made-up market beside `csv-source`'s daily bars): a keyless process source
of the equities SPY and QQQ, every figure made up; "today" and "now" are the kernel's clock (`TAJI_CLOCK`, pinned in a
capture as `<RFC 3339 instant>`, standing still, or `<RFC 3339 instant>@<unix seconds>` when a call carries `at`), not the real one;
standing still, it pushes the same quote and forming bar each second.
- 1m bars, history and live: each weekday's regular session (09:30 to 16:00 New York), within the 30 days to
  today, is a walk seeded by the symbol and the date, opening near 142.62 (SPY) or 126.04 (QQQ), the last
  closes of `docs_capture.sh`'s daily series, its first and last half hours trading three times the volume
  between; a read answers closed bars alone, and a live sub is pushed the forming minute every second,
  `closed: false`, and each minute once, `closed: true`, as it ends.
- Quotes, now and live: `last` the close of the last closed minute (outside a session, the last session's
  close), `bid` 0.01 below it and `ask` 0.01 above; a live sub is pushed the quote every second.
- The option chain: the next three monthly expiries (third Fridays) after today, x strikes every 1.00 within
  10.00 of the spot rounded, x call and put; `iv` 0.16 with a skew and smile in the strike's distance from
  spot, `bid` and `ask` 0.02 either side of intrinsic value plus a bell of time value, open interest seeded
  by the contract, 100 to 20,000; the spot the quote's `last`. The kernel derives every other figure.
- Earnings of the made-up equity ACME alone, five reports after the close, fixed, not following the kernel's clock: Q4 2025
  (2026-01-29) EPS 1.42 estimated, 1.51 reported, revenue 2.15 billion estimated, 2.21 billion reported; Q1 2026
  (2026-04-30) 1.38, 1.33, 2.09 billion, 2.075 billion; Q2 (2026-07-30) 1.45, 1.58, 2.18 billion, 2.26 billion;
  Q3 (2026-10-29) 1.55, 1.61, 2.24 billion, 2.295 billion; Q4 2026 (2027-01-28), scheduled and unverified, EPS 1.66
  and revenue 2.35 billion estimated, nothing reported.
Any other item is `404 not_listed`."""

import asyncio
import datetime
import functools
import math
import random

import taji

BASE = {"SPY": 142.62, "QQQ": 126.04}
ACME = "ACME"
# (report_date, fiscal_year, fiscal_period, eps_estimate, eps_actual, revenue_estimate, revenue_actual, verified, knowable_utc)
EARNINGS = [
    ("2026-01-29", 2025, "Q4", "1.42", "1.51", "2150000000", "2210000000", True, (2026, 1, 29, 21, 5)),
    ("2026-04-30", 2026, "Q1", "1.38", "1.33", "2090000000", "2075000000", True, (2026, 4, 30, 20, 5)),
    ("2026-07-30", 2026, "Q2", "1.45", "1.58", "2180000000", "2260000000", True, (2026, 7, 30, 20, 5)),
    ("2026-10-29", 2026, "Q3", "1.55", "1.61", "2240000000", "2295000000", True, (2026, 10, 29, 20, 5)),
    ("2027-01-28", 2026, "Q4", "1.66", None, "2350000000", None, False, (2026, 11, 2, 13, 0)),
]
DAYS = 30
p = taji.plugin()



def listed(item):
    if item not in BASE:
        raise taji.Refused(404, "not_listed", f"samplefeed lists {', '.join(BASE)} alone")


def utc_offset(day):
    """New York's offset from UTC in hours on `day`: daylight time from March's second Sunday to November's first."""
    def sunday(month, n):
        first = datetime.date(day.year, month, 1)
        return first + datetime.timedelta((6 - first.weekday()) % 7 + 7 * (n - 1))
    return -4 if sunday(3, 2) <= day < sunday(11, 1) else -5


def session_open(day):
    """The UTC second `day`'s regular session opens."""
    midnight = datetime.datetime(day.year, day.month, day.day, tzinfo=datetime.timezone.utc).timestamp()
    return int(midnight) + (9 * 60 + 30) * 60 - utc_offset(day) * 3600


@functools.lru_cache(maxsize=128)
def session(item, day):
    """`day`'s 390 minute bars of `item`, a seeded walk; none on a weekend."""
    if day.weekday() >= 5:
        return []
    r = random.Random(f"{item} {day}")
    close = BASE[item] * (1 + r.gauss(0, 0.004))
    opened, rows = session_open(day), []
    for minute in range(390):
        o = close
        close = o * (1 + r.gauss(0, 0.0004))
        h = max(o, close) * (1 + abs(r.gauss(0, 0.0002)))
        l = min(o, close) * (1 - abs(r.gauss(0, 0.0002)))
        rows.append({"ts_utc": opened + 60 * minute, "open": f"{o:.2f}", "high": f"{h:.2f}", "low": f"{l:.2f}",
                     "close": f"{close:.2f}", "volume": str(r.randint(5, 40) * 1000 * (3 if minute < 30 or minute >= 360 else 1))})
    return rows


def days(first, last):
    day = datetime.datetime.fromtimestamp(first, datetime.timezone.utc).date() - datetime.timedelta(1)
    while day <= datetime.datetime.fromtimestamp(last, datetime.timezone.utc).date():
        yield day
        day += datetime.timedelta(1)


def closed(item, first, last):
    """The closed minute bars of `item` opening in `[first, last)` and inside the served 30 days."""
    at = int(taji.now())
    first = max(first, at - DAYS * 86_400)
    last = min(last, at - 59)
    return [b for d in days(first, last) for b in session(item, d) if first <= b["ts_utc"] < last]


def forming(item, at):
    """The bar of the minute `at` falls in, while a session is open."""
    return next((b for b in session(item, datetime.datetime.fromtimestamp(at, datetime.timezone.utc).date())
                 if b["ts_utc"] <= at < b["ts_utc"] + 60), None)


def last(item):
    """The close of the last closed minute."""
    at = int(taji.now())
    day = datetime.datetime.fromtimestamp(at, datetime.timezone.utc).date()
    while True:
        done = [b for b in session(item, day) if b["ts_utc"] + 60 <= at]
        if done:
            return done[-1]["close"]
        day -= datetime.timedelta(1)


def quote(item):
    price = float(last(item))
    return {"bid_price": f"{price - 0.01:.2f}", "ask_price": f"{price + 0.01:.2f}", "delayed": False}


@p.read("bars")
def bars(ask):
    listed(ask["asked"])
    if ask["words"].get("timeframe") != "1m":
        raise taji.Refused(400, "bad_ask", "samplefeed reads 1m bars alone")
    at = int(taji.now())
    return closed(ask["asked"], ask["from"] if ask["from"] is not None else 0, ask["to"] if ask["to"] is not None else at)


@p.read("quotes")
def quotes(ask):
    listed(ask["asked"])
    return [quote(ask["asked"]), {"price": last(ask["asked"]), "delayed": False}]


def expiries(today):
    """The next three third Fridays after `today`."""
    out, month = [], datetime.date(today.year, today.month, 1)
    while len(out) < 3:
        fifteenth = month.replace(day=15)
        friday = fifteenth + datetime.timedelta((4 - fifteenth.weekday()) % 7)
        if friday > today:
            out.append(friday)
        month = (month + datetime.timedelta(32)).replace(day=1)
    return out


@p.read("chains")
def chains(ask):
    item = ask["asked"]
    listed(item)
    spot = float(last(item))
    today = datetime.datetime.fromtimestamp(taji.now(), datetime.timezone.utc).date()
    rows = []
    for expiry in expiries(today):
        years = (expiry - today).days / 365
        for strike in range(round(spot) - 10, round(spot) + 11):
            away = (strike - spot) / spot
            iv = 0.16 - 0.3 * away + 3 * away * away
            spread = spot * iv * math.sqrt(years)
            time_value = 0.4 * spread * math.exp(-0.5 * ((strike - spot) / spread) ** 2)
            for right in "CP":
                value = max(spot - strike if right == "C" else strike - spot, 0) + time_value
                contract = f"{item}{expiry:%y%m%d}{right}{strike * 1000:08d}"
                rows.append({
                    "contract": contract,
                    "iv": f"{iv:.4f}",
                    "bid": f"{max(value - 0.02, 0.01):.2f}",
                    "ask": f"{max(value + 0.02, 0.03):.2f}",
                    "open_interest": random.Random(contract).randint(100, 20_000),
                })
    return {"rows": rows, "spot": f"{spot:.2f}"}


def utc(*ymdhm):
    return int(datetime.datetime(*ymdhm, tzinfo=datetime.timezone.utc).timestamp())


@p.read("earnings")
def earnings(ask):
    if ask["asked"] != ACME:
        raise taji.Refused(404, "not_listed", f"samplefeed lists the earnings of {ACME} alone")
    rows = []
    for day, year, period, eps_est, eps_act, rev_est, rev_act, verified, knowable in EARNINGS:
        ts_utc = utc(*map(int, day.split("-")), 0, 0)
        if (ask["from"] is None or ts_utc >= ask["from"]) and (ask["to"] is None or ts_utc < ask["to"]):
            rows.append({"symbol": ACME, "ts_utc": ts_utc, "report_date": day, "knowable_utc": utc(*knowable), "timing": "amc",
                         "fiscal_year": year, "fiscal_period": period, "eps_estimate": eps_est, "eps_actual": eps_act,
                         "revenue_estimate": rev_est, "revenue_actual": rev_act, "verified": verified})
    return rows


@p.stream
async def stream(sub):
    item = sub["asked"]
    if item not in BASE:
        return p.end(sub["sub"], 404, f"samplefeed streams {', '.join(BASE)} alone")
    if sub["product"] == "quotes":
        while True:
            p.push(sub["sub"], [quote(item)])
            await asyncio.sleep(1)
    if sub["words"]["timeframe"] != "1m":
        return p.end(sub["sub"], 404, "samplefeed streams 1m bars alone")
    minute = None
    while True:
        at = int(taji.now())
        if at // 60 != minute:
            minute = at // 60
            done = forming(item, at - 60)
            if done:
                p.push(sub["sub"], [{**done, "closed": True}])
        bar = forming(item, at)
        if bar:
            p.push(sub["sub"], [{**bar, "closed": False}])
        await asyncio.sleep(1)


p.run()
