"""Writes depth.jsonl and trades.jsonl: five minutes of a 10-level ES-like book (tick 0.25) on future:ESZ26.

Resting sizes are log-normal (median 60, sigma 0.9) and each price level's size persists across seconds as a mean-reverting walk in log space. A bid wall holds all five minutes, an ask wall pulls at 90 s, and the session shuts for 15 s at 180 s and reopens; `trades.jsonl` states 4 rows lost at 150 s (`{"lost": n}`, before the next batch) and gives a third of its prints a stated `aggressor`. Each print also carries the kernel's `side` and `side_by` as a feed with no quote gets them: the stated `aggressor`, else the tick rule (advancing on every print, forgotten after a lost line, null while its sign is 0). Seeded: `python3 fixtures/gen.py` rewrites both files byte for byte.
"""

import json
import math
import random
from datetime import datetime, timezone
from pathlib import Path

ITEM, SYMBOL, TICK, LEVELS = "future:ESZ26", "ESZ26", 0.25, 10
T0 = int(datetime(2026, 12, 1, 15, 0, tzinfo=timezone.utc).timestamp())
SECONDS = 300
SHUT_FROM, SHUT_TO = 180, 195
BID_WALL, ASK_WALL, WALL_SIZE, PULL_AT = 4998.50, 5002.00, 2000, 90
LOST_AT, LOST = 150, 4
MEDIAN, SIGMA, KEEP = 60, 0.9, 0.97

rng = random.Random(7)
out = Path(__file__).parent


def px(p):
    return f"{p:.2f}"


levels = {}


def rest(price):
    """A level's resting size this second: its log-size drifts toward the median, holding the log-normal spread."""
    x = levels.get(price, math.log(MEDIAN) + SIGMA * rng.gauss(0, 1))
    x = math.log(MEDIAN) + KEEP * (x - math.log(MEDIAN)) + SIGMA * math.sqrt(1 - KEEP**2) * rng.gauss(0, 1)
    levels[price] = x
    return max(1, round(math.exp(x)))


def book(t, bid):
    """One second's frame rows: live rows best first, then the ask wall's pull."""
    rows, close_ns = [], (T0 + t + 1) * 10**9
    for level in range(LEVELS):
        for side, price in (("bid", bid - level * TICK), ("ask", bid + TICK + level * TICK)):
            held = price == BID_WALL or (price == ASK_WALL and t < PULL_AT)
            if price == ASK_WALL and t == PULL_AT:
                continue
            size = WALL_SIZE if held else rest(price)
            peak = WALL_SIZE if held else size + int(size * rng.random() * 0.4)
            rows.append(
                dict(symbol=SYMBOL, ts_event=close_ns - 1_000_000, ts_init=close_ns, side=side, level=level,
                     price=px(price), size=str(size), count=rng.randint(1, 12), peak=str(peak), step=px(TICK))
            )
    if t == PULL_AT:
        rows.append(
            dict(symbol=SYMBOL, ts_event=close_ns - 1_000_000, ts_init=close_ns, side="ask", level=LEVELS,
                 price=px(ASK_WALL), size="0", count=0, peak=str(WALL_SIZE), step=px(TICK))
        )
    return rows


def main():
    depth, trades = [{"item": ITEM}], [{"item": ITEM}]
    bid, sized, lost = 5000.00, False, False
    last, sign = None, 0
    for t in range(SECONDS):
        bid = min(5000.75, max(4999.50, bid + rng.choice((-TICK, 0, 0, TICK))))
        ask = bid + TICK
        if SHUT_FROM <= t < SHUT_TO:
            if t == SHUT_FROM:
                depth.append({"knowable_utc": T0 + t + 1, "shut": "session closed", "rows": []})
            continue
        depth.append(
            dict(knowable_utc=T0 + t + 1, spot=px((bid + ask) / 2),
                 scope=dict(levels=LEVELS, venues=["XCME"]), rows=book(t, bid))
        )
        stamps = sorted(rng.randrange(1000) for _ in range(rng.choice((0, 0, 1, 2, 3, 6))))
        for ms in stamps:
            price = ask if rng.random() < 0.5 else bid
            size = rng.randint(1, 12) if rng.random() < 0.9 else rng.randint(40, 120)
            ns = (T0 + t) * 10**9 + ms * 10**6
            row = dict(symbol=SYMBOL, ts_event=ns, ts_init=ns + 200_000, price=px(price), conditions=[],
                       exchange="XCME")
            if t < 30 or sized:
                row["size"] = str(size)
            else:
                sized = True
            if rng.random() < 1 / 3:
                row["aggressor"] = "buy" if price == ask else "sell"
            if t >= LOST_AT and not lost:
                trades.append({"lost": LOST})
                lost, last, sign = True, None, 0
            if last is None:
                sign = 0
            elif price > last:
                sign = 1
            elif price < last:
                sign = -1
            last = price
            if "aggressor" in row:
                row["side"], row["side_by"] = (1 if row["aggressor"] == "buy" else -1), "stated"
            elif sign:
                row["side"], row["side_by"] = sign, "tick"
            batch = dict(knowable_utc=T0 + t, spot=px(price), rows=[row])
            trades.append(batch)
    for name, lines in (("depth", depth), ("trades", trades)):
        (out / f"{name}.jsonl").write_text("".join(json.dumps(line, separators=(",", ":")) + "\n" for line in lines))


main()
