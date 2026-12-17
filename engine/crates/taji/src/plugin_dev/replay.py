# SPDX-License-Identifier: Apache-2.0
"""`taji plugin dev`'s source of the author's recording (`plugin_dev/recording.rs` lays it, with `recording/`
beside this file): the recorded instant `t` plays at the wall time `t + k * period` for every whole `k`.
Bars are served closed, trades and depth are pushed as the wall clock reaches each line, depth and chains
are read as of the loop instant now: each the newest line's latest play, a chain stating that instant, its OCC
dates moved by the days since the line's, a book's `ts_event` moved to it. Where the recording's depth lines carry
order events, depth plays as those (`p.orders`), a join opening with `clear` and the orders resting. Any other item is `404 not_listed`.
The schedule and the book are pure functions of the recording and a wall time."""

import asyncio
import datetime
import decimal
import json
import math
import os
from zoneinfo import ZoneInfo

HERE = os.path.dirname(os.path.abspath(__file__))
NEW_YORK = ZoneInfo("America/New_York")
# The most trade rows one push carries.
CHUNK = 128


# Each bars table the recording holds: its timeframe word, its bar width in seconds, its file.
TABLES = {"1s": (1, "bars_1s.jsonl"), "1m": (60, "bars.jsonl")}


def load(root):
    """The recording at `root`: `{item, anchor, period, bars: {timeframe: {ts_utc: row}}, live: {product: [line]}}`."""

    def lines(name):
        with open(os.path.join(root, name)) as f:
            return [json.loads(line) for line in f]

    with open(os.path.join(root, "index.json")) as f:
        rec = json.load(f)
    tables = {name for _, name in TABLES.values()}
    rec["bars"] = {tf: {bar["ts_utc"]: bar for bar in lines(name)} for tf, (_, name) in TABLES.items()}
    rec["live"] = {
        name[:-6]: lines(name) for name in sorted(os.listdir(root)) if name.endswith(".jsonl") and name not in tables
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


def catch_up(start, now, period, width=60):
    """The next wall bar `width` seconds wide to close from `start`, or `now`'s own where `start` is over `period` behind."""
    return int(now) // width * width if now - start > period else start


def book(rec, product, now):
    """The newest line of `product` with rows at or before the loop instant of `now`, else the last one; None where none has."""
    held = sorted((line for line in rec["live"][product] if "rows" in line), key=lambda line: line["at"])
    instant = loop_instant(rec, now)
    return ([line for line in held if line["at"] <= instant] or held or [None])[-1]


def played(rec, at, w):
    """The latest wall time at or before `w` the recorded instant `at` plays."""
    return at + (w - at) // rec["period"] * rec["period"]


def chain_answer(rec, now):
    """The chain read at `now`: the book's line as of its latest play, `{"rows": []}` where none has rows."""
    line = book(rec, "chains", now)
    if not line:
        return {"rows": []}
    at = int(played(rec, line["at"], now))
    days = (new_york_date(at) - new_york_date(line["at"])).days
    rows = [{**row, "contract": redate(row["contract"], days)} for row in line["rows"]]
    answer = {"rows": rows, "knowable_utc": at}
    if "spot" in line:
        answer["spot"] = line["spot"]
    return answer


def depth_rows(rec, now):
    """The book read at `now`: the book's line, its `ts_event`s moved to its latest play."""
    line = book(rec, "depth", now)
    return shifted(line["rows"], int(played(rec, line["at"], now)) - line["at"]) if line else []


def resting(rec, instant):
    """The orders resting after every depth line with `at < instant`, `{order_id: add event}` in file order."""
    orders = {}
    for line in sorted(rec["live"]["depth"], key=lambda line: line["at"]):
        if line["at"] >= instant:
            continue
        for e in line.get("orders", []):
            action, oid = e["action"], e.get("order_id")
            if action == "clear":
                orders.clear()
            elif action in ("add", "modify"):
                held = orders.get(oid)
                keep = action == "modify" and held and (held["side"], held["price"]) == (e["side"], e["price"])
                # A recorded `last` marked its batch whole, not this order: the snapshot sets its own.
                rest = {k: v for k, v in e.items() if k != "last"}
                orders[oid] = {**rest, "action": "add", "ts_event": held["ts_event"] if keep else e["ts_event"]}
            elif action == "reduce" and oid in orders:
                left = decimal.Decimal(orders[oid]["size"]) - decimal.Decimal(e["size"])
                if left > 0:
                    orders[oid] = {**orders[oid], "size": format(left, "f")}
                else:
                    del orders[oid]
            elif action == "remove":
                orders.pop(oid, None)
    return orders


def snapshot(rec, lo):
    """The events a sub joining at wall time `lo` opens with: `clear`, then the resting orders, `last` on the final one."""
    instant = loop_instant(rec, lo)
    shift = round(lo - instant)
    events = [{"action": "clear", "ts_event": str(int(lo * 10**9))}]
    held = sorted(resting(rec, instant).values(), key=lambda e: (int(e["ts_event"]), int(e["order_id"])))
    events += shifted(held, shift)
    events[-1] = {**events[-1], "last": True}
    return events


def bars_between(rec, lo, hi, now, timeframe="1m"):
    """The recorded `timeframe` bars of each wall bar in `[lo, hi)` closed by `now`, each stamped with its start."""
    width = TABLES[timeframe][0]
    first = -(-lo // width) * width
    out = []
    for w in range(first, min(hi, int(now) - width + 1), width):
        bar = rec["bars"][timeframe].get(loop_instant(rec, w))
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
        timeframe = ask["words"].get("timeframe")
        if timeframe not in TABLES:
            raise taji.Refused(400, "bad_ask", "taji-replay reads 1s and 1m bars alone")
        return bars_between(rec, ask["from"], ask["to"], taji.now(), timeframe)

    @p.read("trades")
    def trades(ask):
        listed(ask)
        raise taji.Refused(400, "bad_ask", "taji-replay streams trades alone")

    @p.read("depth")
    def depth(ask):
        listed(ask)
        return depth_rows(rec, taji.now())

    @p.read("chains")
    def chains(ask):
        listed(ask)
        return chain_answer(rec, taji.now())

    async def stream_bars(sub, timeframe):
        width = TABLES[timeframe][0]
        start = int(taji.now()) // width * width
        while True:
            start = catch_up(start, taji.now(), rec["period"], width)
            while start + width <= taji.now():
                for bar in bars_between(rec, start, start + width, start + width, timeframe):
                    p.push(sub["sub"], [{**bar, "closed": True}])
                start += width
            await asyncio.sleep(max(0.01, start + width - taji.now()))

    async def stream_lines(sub):
        product = sub["product"]
        lo = taji.now()
        by_order = product == "depth" and any("orders" in line for line in rec["live"]["depth"])
        if by_order:
            events = snapshot(rec, lo)
            for i in range(0, len(events), CHUNK):
                p.orders(sub["sub"], events[i : i + CHUNK])
        while True:
            lo, now = window(lo, taji.now(), rec["period"])
            for shift, line in due(rec, product, lo, now):
                if "shut" in line:
                    p.shut(sub["sub"], line["shut"])
                    continue
                if by_order:
                    events = shifted(line.get("orders", []), shift)
                    for i in range(0, len(events), CHUNK):
                        p.orders(sub["sub"], events[i : i + CHUNK])
                    continue
                rows = shifted(line["rows"], shift)
                # A book is whole in one push; trades go at most CHUNK rows at a time.
                parts = [rows] if product == "depth" else [rows[i : i + CHUNK] for i in range(0, len(rows), CHUNK)]
                for part in parts:
                    p.push(sub["sub"], part)
            lo = now
            await asyncio.sleep(min(1.0, max(0.01, next_wall(rec, product, now) - taji.now())))

    @p.stream
    async def stream(sub):
        if sub["asked"] != symbol:
            return p.end(sub["sub"], 404, f"taji-replay plays {rec['item']} alone")
        timeframe = sub.get("words", {}).get("timeframe")
        if sub["product"] == "bars" and timeframe in TABLES:
            await stream_bars(sub, timeframe)
        elif sub["product"] in ("trades", "depth"):
            await stream_lines(sub)
        else:
            p.end(sub["sub"], 400, f"taji-replay does not stream {sub['product']} as asked")

    p.run()


if __name__ == "__main__":
    main()
