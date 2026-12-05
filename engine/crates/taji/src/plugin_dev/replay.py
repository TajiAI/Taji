# SPDX-License-Identifier: Apache-2.0
"""`taji plugin dev`'s source of the author's recording (`plugin_dev/recording.rs` lays it, with `recording/`
beside this file): the recorded instant `t` plays at the wall time `t + k * period` for every whole `k`.
Bars are served closed, trades and depth are pushed as the wall clock reaches each line, depth and chains
are read as of the loop instant now, a chain's OCC dates moved to today's. Any other item is `404 not_listed`.
The schedule and the book are pure functions of the recording and a wall time."""

import asyncio
import datetime
import json
import math
import os
import time
from zoneinfo import ZoneInfo

HERE = os.path.dirname(os.path.abspath(__file__))
NEW_YORK = ZoneInfo("America/New_York")
# The most trade rows one push carries.
CHUNK = 128


def load(root):
    """The recording at `root`: `{item, anchor, period, bars: {ts_utc: row}, live: {product: [line]}}`."""

    def lines(name):
        with open(os.path.join(root, name)) as f:
            return [json.loads(line) for line in f]

    with open(os.path.join(root, "index.json")) as f:
        rec = json.load(f)
    rec["bars"] = {bar["ts_utc"]: bar for bar in lines("bars.jsonl")}
    rec["live"] = {
        name[:-6]: lines(name) for name in sorted(os.listdir(root)) if name.endswith(".jsonl") and name != "bars.jsonl"
    }
    return rec


def loop_instant(rec, w):
    """The recorded instant the wall time `w` replays."""
    return rec["anchor"] + (w - rec["anchor"]) % rec["period"]


def due(rec, product, lo, hi):
    """`(shift, line)` for each line of `product` playing in the wall times `[lo, hi)`, in order of play:
    `shift` is the whole periods, in seconds, from the line's recorded instant to its play."""
    period = rec["period"]
    plays = []
    for line in rec["live"][product]:
        k = math.ceil((lo - line["at"]) / period)
        while line["at"] + k * period < hi:
            plays.append((line["at"] + k * period, k * period, line))
            k += 1
    plays.sort(key=lambda play: play[0])
    return [(shift, line) for _, shift, line in plays]


def next_wall(rec, product, t):
    """The first wall time at or after `t` a line of `product` plays; infinity where it has none."""
    period = rec["period"]
    return min(
        (line["at"] + math.ceil((t - line["at"]) / period) * period for line in rec["live"][product]),
        default=math.inf,
    )


def window(lo, now, period):
    """The wall times `[lo, hi)` to play at `now`, all before `lo` played: a clock jump forward over `period`
    (a laptop's sleep) restarts at `now`, its missed loops dropped, and a step back plays nothing until `now`
    passes `lo` again."""
    if now - lo > period:
        return now, now
    return lo, max(lo, now)


def catch_up(minute, now, period):
    """The next wall minute to close from `minute`, or `now`'s own minute where `minute` is over `period` behind."""
    return int(now) // 60 * 60 if now - minute > period else minute


def book(rec, product, now):
    """The newest line of `product` with rows at or before the loop instant of `now`, else the last one; None where none has."""
    held = sorted((line for line in rec["live"][product] if "rows" in line), key=lambda line: line["at"])
    instant = loop_instant(rec, now)
    return ([line for line in held if line["at"] <= instant] or held or [None])[-1]


def bars_between(rec, lo, hi, now):
    """The recorded bars of each wall minute in `[lo, hi)` closed by `now`, each stamped with its minute."""
    first = -(-lo // 60) * 60
    out = []
    for w in range(first, min(hi, int(now) - 60 + 1), 60):
        bar = rec["bars"].get(loop_instant(rec, w))
        if bar:
            out.append({**bar, "ts_utc": w})
    return out


def shifted(rows, shift):
    """`rows` with each `ts_event` moved by `shift` seconds."""
    return [{**row, "ts_event": str(int(row["ts_event"]) + shift * 10**9)} if row.get("ts_event") else row for row in rows]


def new_york_date(t):
    return datetime.datetime.fromtimestamp(t, NEW_YORK).date()


def redate(contract, days):
    """`contract` (an OCC symbol) with its expiry moved `days` later."""
    expiry = datetime.datetime.strptime(contract[-15:-9], "%y%m%d").date() + datetime.timedelta(days=days)
    return contract[:-15] + expiry.strftime("%y%m%d") + contract[-9:]


def main():
    import taji

    rec = load(os.path.join(HERE, "recording"))
    symbol = rec["item"].split(":", 1)[1]
    p = taji.plugin()

    def listed(ask):
        if ask["asked"] != symbol:
            raise taji.Refused(404, "not_listed", f"taji-replay plays {rec['item']} alone")

    @p.read("bars")
    def bars(ask):
        listed(ask)
        if ask["words"].get("timeframe") != "1m":
            raise taji.Refused(400, "bad_ask", "taji-replay reads 1m bars alone")
        return bars_between(rec, ask["from"], ask["to"], time.time())

    @p.read("trades")
    def trades(ask):
        listed(ask)
        raise taji.Refused(400, "bad_ask", "taji-replay streams trades alone")

    @p.read("depth")
    def depth(ask):
        listed(ask)
        line = book(rec, "depth", time.time())
        return line["rows"] if line else []

    @p.read("chains")
    def chains(ask):
        listed(ask)
        line = book(rec, "chains", time.time())
        if not line:
            return {"rows": []}
        days = (new_york_date(time.time()) - new_york_date(line["at"])).days
        answer = {"rows": [{**row, "contract": redate(row["contract"], days)} for row in line["rows"]]}
        if "spot" in line:
            answer["spot"] = line["spot"]
        return answer

    async def stream_bars(sub):
        minute = int(time.time()) // 60 * 60
        while True:
            minute = catch_up(minute, time.time(), rec["period"])
            while minute + 60 <= time.time():
                for bar in bars_between(rec, minute, minute + 60, minute + 60):
                    p.push(sub["sub"], [{**bar, "closed": True}])
                minute += 60
            await asyncio.sleep(max(0.01, minute + 60 - time.time()))

    async def stream_lines(sub):
        product = sub["product"]
        lo = time.time()
        while True:
            lo, now = window(lo, time.time(), rec["period"])
            for shift, line in due(rec, product, lo, now):
                if "shut" in line:
                    p.shut(sub["sub"], line["shut"])
                    continue
                rows = shifted(line["rows"], shift)
                # A book is whole in one push; trades go at most CHUNK rows at a time.
                parts = [rows] if product == "depth" else [rows[i : i + CHUNK] for i in range(0, len(rows), CHUNK)]
                for part in parts:
                    p.push(sub["sub"], part)
            lo = now
            await asyncio.sleep(min(1.0, max(0.01, next_wall(rec, product, now) - time.time())))

    @p.stream
    async def stream(sub):
        if sub["asked"] != symbol:
            return p.end(sub["sub"], 404, f"taji-replay plays {rec['item']} alone")
        if sub["product"] == "bars" and sub.get("words", {}).get("timeframe") == "1m":
            await stream_bars(sub)
        elif sub["product"] in ("trades", "depth"):
            await stream_lines(sub)
        else:
            p.end(sub["sub"], 400, f"taji-replay does not stream {sub['product']} as asked")

    p.run()


if __name__ == "__main__":
    main()
