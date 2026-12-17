"""Writes depth.jsonl and trades.jsonl: ten minutes of a 20-level ES-like book (tick 0.25) on future:ESZ26, order by order.

The 600 s loop tells one story. The bid sits near 5,000.00 for two minutes, sellers walk it down to 4,998.50, where a bid wall absorbs their selling (205-260 s: the wall is the best bid, its iceberg is sold into and shown again, price does not trade lower, cumulative delta falls on a flat price), buyers lift it to 5,001.50 under a 2,000 ask wall at 5,002.00, the wall is pulled at 330 s, and price walks through it on small buys to 5,003.00 with delta still under its 120 s level; then it fades back to 5,000.00 where the loop began.

Each depth batch carries `orders`, the order events of its second, and `rows`, the kernel's frame of the book they build (`order_book.rs`, held to it by its test `the_orderflow_fixtures_rows_are_this_books_frames`). Batch 1 opens with `clear` and a snapshot; each batch's final event alone has `last`. Every level is a queue of orders: a level's size moves to its second's target (a mean-reverting log walk around a median that thickens behind the touch, triples on a multiple of 5.00, capped at 40% of the ask wall) by one event where it can: the newest order reduced, modified up in place, or one added; a level leaving the 20-level window has its orders removed. A print is `fill` then `reduce` of its size on the oldest orders at its price, liquidity it needs added before. The bid wall at 4,998.50 is two orders: a plain 1,500 and an iceberg showing 500, which sells fill first and which, its last lot taken, is added again by its id 1 ms later: the kernel's `refilled`. The ask wall is one 2,000 order, removed at 330 s with no fill.

`trades.jsonl` states 4 rows lost at 150 s (`{"lost": n}`, before the next batch) and gives a third of its prints a stated `aggressor`; each print also carries the kernel's `side` and `side_by` as a feed with no quote gets them: the stated `aggressor`, else the tick rule (advancing on every print, forgotten after a lost line, null while its sign is 0). After 300 s the tape also holds three scripted patterns (a price held under heavy selling, a four-price buy run inside a second, five buys a millisecond apart), one of each tape study. Seeded: `python3 fixtures/gen.py` rewrites both files byte for byte, and fails if the story is not in them.
"""

import json
import math
import random
from datetime import datetime, timezone
from pathlib import Path

ITEM, SYMBOL, TICK, LEVELS = "future:ESZ26", "ESZ26", 0.25, 20
T0 = int(datetime(2026, 12, 1, 15, 0, tzinfo=timezone.utc).timestamp())
SECONDS = 600
BID_WALL, ASK_WALL, WALL_SIZE, PULL_AT = 4998.50, 5002.00, 2000, 330
PLAIN, TIP = 1500, 500
LOST_AT, LOST = 150, 4
MEDIAN, SIGMA, KEEP = 60, 0.9, 0.97
REST_CAP = int(WALL_SIZE * 0.4)
MOST = 12  # orders a level holds at most
SPENT_NS = 10**9
KEYS = ((0, 5000.00), (120, 5000.00), (200, 4998.75), (205, 4998.50), (260, 4998.50), (330, 5001.50),
        (420, 5003.00), (540, 5000.25), (600, 5000.00))
# (end second, prints a second, share of sells, sizes (lo, hi), share of 20-60 prints): the tape of each phase
PHASES = (
    (120, (0, 0, 1, 1, 2), 0.5, (1, 12), 0),
    (200, (1, 2, 3, 5), 0.7, (1, 12), 0.1),
    (260, (2, 3, 4), 0.85, (5, 15), 0),
    (330, (1, 2, 3, 5), 0.3, (1, 12), 0.1),
    (420, (1, 2, 3), 0.35, (1, 12), 0),
    (540, (1, 2, 3), 0.6, (1, 12), 0),
    (600, (0, 0, 1, 1, 2), 0.5, (1, 12), 0),
)

# After second 300 the tape is scripted, each through its own book: a held price taking heavy selling (HELD, for
# HELD_FOR seconds, at the bid it opens on), a four-price buy run inside a second (RUN) and five buys a millisecond
# apart (BURST); each scripted print states its aggressor, and the seconds of RUN and BURST have no other print.
HELD, HELD_FOR, RUN, BURST = 340, 4, 350, 360

# `rng` draws the tape and the levels' targets as before orders were modelled, so the ordinary tape stays as it was;
# `moves` draws every choice the order model adds.
rng = random.Random(7)
moves = random.Random(11)
out = Path(__file__).parent


def px(p):
    return f"{p:.2f}"


def keyed(t):
    """The bid keyframes' line at second `t`, on the tick."""
    (t0, p0), (t1, p1) = next(pair for pair in zip(KEYS, KEYS[1:]) if t <= pair[1][0])
    return round((p0 + (p1 - p0) * (t - t0) / (t1 - t0)) / TICK) * TICK


def bid_at(t):
    bid = max(BID_WALL, keyed(t) + rng.choice((-1, 0, 0, 1)) * TICK)
    if t < PULL_AT:
        bid = min(bid, ASK_WALL - 2 * TICK)
    if 205 <= t < 260:
        bid = BID_WALL
    return 5000.00 if t in (0, SECONDS - 1) else bid


levels = {}


def rest(price, level):
    """A level's resting size this second: its log-size drifts toward the median at its depth, holding the log-normal spread."""
    median = math.log(MEDIAN * (1 + 0.15 * level) * (3 if round(price / TICK) % 20 == 0 else 1))
    x = levels.get(price, median + SIGMA * rng.gauss(0, 1))
    x = median + KEEP * (x - median) + SIGMA * math.sqrt(1 - KEEP**2) * rng.gauss(0, 1)
    levels[price] = x
    return min(REST_CAP, max(1, round(math.exp(x))))


def tape(t, bid, ask):
    """One second's prints, by time: (ms, price, size, sold), sells at the bid and buys at the ask."""
    _, count, sells, (lo, hi), big = next(p for p in PHASES if t < p[0])
    stamps = sorted(rng.randrange(1000) for _ in range(rng.choice(count)))
    prints = []
    for ms in stamps:
        sold = rng.random() < sells
        size = rng.randint(20, 60) if rng.random() < big else rng.randint(lo, hi)
        prints.append((ms, bid if sold else ask, size, sold))
    return prints


def scripted(t, bid, ask):
    """The scripted prints of second `t`: (ms, price, size, sold)."""
    if HELD <= t < HELD + HELD_FOR:
        return [(150, bid, 45, True), (650, bid, 45, True)]
    if t == RUN:
        return [(100 + 200 * n, ask + n * TICK, 30, False) for n in range(4)]
    if t == BURST:
        return [(400 + n, ask, 25, False) for n in range(5)]
    return []


class Book:
    """`order_book.rs`'s `OrderBook` over the events as written: its `apply` and `frame`, sizes whole lots."""

    def __init__(self):
        self.orders = {}  # id: [bid, price, size, since, filled]
        self.spent = {}  # id: (bid, price, ts_event)
        self.sides = {True: {}, False: {}}  # price: [size, count, peak, refilled]
        self.ts = 0

    def lift(self, oid):
        o = self.orders.pop(oid, None)
        if o:
            book = self.sides[o[0]]
            level = book.get(o[1])
            if level:
                level[0] -= o[2]
                level[1] -= 1
                if level[0] <= 0 and level[2] <= 0:
                    del book[o[1]]
        return o

    def rest(self, oid, o):
        if o[2] <= 0:
            return
        level = self.sides[o[0]].setdefault(o[1], [0, 0, 0, 0])
        level[0] += o[2]
        level[1] += 1
        level[2] = max(level[2], level[0])
        self.orders[oid] = o

    def apply(self, e):
        action, ts, oid = e["action"], int(e["ts_event"]), int(e.get("order_id", 0))
        self.ts = ts
        size = int(e.get("size", 0))
        if action == "clear":
            self.__init__()
            self.ts = ts
        elif action in ("add", "modify"):
            bid, price = e["side"] == "bid", float(e["price"])
            o = self.lift(oid)
            if o:
                at = (o[0], o[1]) == (bid, price)
                explained = max(o[2] - size, 0)
                if at and not explained and o[4] >= o[2]:
                    since, filled, refill = o[3], 0, size
                else:
                    since, filled, refill = o[3] if at else ts, max(o[4] - explained, 0), 0
            else:
                s = self.spent.pop(oid, None)
                refill = size if s and s[:2] == (bid, price) and ts - s[2] <= SPENT_NS else 0
                since, filled = ts, 0
            self.rest(oid, [bid, price, size, since, filled])
            if refill and price in self.sides[bid]:
                self.sides[bid][price][3] += refill
        elif action == "reduce":
            o = self.lift(oid)
            if o:
                removed = min(size, o[2])
                if removed == o[2] and o[4] >= removed:
                    self.spent[oid] = (o[0], o[1], ts)
                o[4] = max(o[4] - removed, 0)
                o[2] -= size
                self.rest(oid, o)
        elif action == "remove":
            o = self.lift(oid)
            if o and o[4] >= o[2]:
                self.spent[oid] = (o[0], o[1], ts)
        elif action == "fill" and oid in self.orders:
            self.orders[oid][4] += size

    def size(self, oid):
        return self.orders[oid][2]

    def level(self, bid, price):
        return self.sides[bid].get(price, [0])[0]

    def frame(self, ts_init):
        """The frame's rows, then peaks and refills restart, pulled levels go and old spent ids are dropped."""
        reads = {}
        for bid, price, size, since, _ in self.orders.values():
            largest, oldest = reads.get((bid, price), (size, since))
            reads[bid, price] = (max(largest, size), min(oldest, since))
        rows = []
        for bid in (True, False):
            best_first = sorted(self.sides[bid].items(), reverse=bid)
            pulled_last = [x for x in best_first if x[1][0] > 0] + [x for x in best_first if x[1][0] <= 0]
            for n, (price, (size, count, peak, refilled)) in enumerate(pulled_last):
                row = dict(symbol=SYMBOL, ts_event=self.ts, ts_init=ts_init, side="bid" if bid else "ask", level=n,
                           price=px(price), size=str(size), count=count, peak=str(peak), step=px(TICK))
                if (bid, price) in reads:
                    row["largest"], row["oldest"] = str(reads[bid, price][0]), reads[bid, price][1]
                if refilled > 0:
                    row["refilled"] = str(refilled)
                rows.append(row)
        for side in self.sides.values():
            for price in [p for p, level in side.items() if level[0] <= 0]:
                del side[price]
            for level in side.values():
                level[2], level[3] = level[0], 0
        self.spent = {k: s for k, s in self.spent.items() if self.ts - s[2] <= SPENT_NS}
        return rows


book = Book()
queues = {}  # (bid, price): the ids resting there, oldest first
ids = iter(range(1, 10**6))
batch = []


def send(action, ts, oid=None, bid=None, price=None, size=None):
    e = {"action": action, "ts_event": str(ts)}
    if oid is not None:
        e["order_id"] = str(oid)
    if bid is not None:
        e["side"], e["price"] = "bid" if bid else "ask", px(price)
    if size is not None:
        e["size"] = str(size)
    book.apply(e)
    batch.append(e)


def add(key, size, ts, oid=None):
    oid = oid or next(ids)
    send("add", ts, oid, *key, size)
    queues.setdefault(key, []).append(oid)
    return oid


def empty(key, ts):
    for oid in queues.pop(key, []):
        send("remove", ts, oid)


def move(key, target, count, ts):
    """Moves the level at `key` to `target`; an empty one gets `count` orders (at most `target`)."""
    queue = queues.get(key)
    if not queue:
        n = min(count, target)
        cuts = [0, *sorted(moves.sample(range(1, target), n - 1)), target]
        for lo, hi in zip(cuts, cuts[1:]):
            add(key, hi - lo, ts)
        return
    need = target - sum(book.size(oid) for oid in queue)
    if need > 0:
        if len(queue) < MOST and moves.random() < 0.5:
            add(key, need, ts)
        else:
            send("modify", ts, queue[-1], *key, book.size(queue[-1]) + need)
    while need < 0:
        newest = book.size(queue[-1])
        if newest <= -need:
            send("remove", ts, queue.pop())
            need += newest
        else:
            send("reduce", ts, queue[-1], size=-need)
            need = 0


def take(key, size, ts, iceberg):
    """A print of `size` at `key`: fills its oldest orders, or the iceberg, shown again whole as its last lot goes."""
    while size:
        oid = iceberg or queues[key][0]
        lot = min(size, book.size(oid))
        send("fill", ts, oid, size=lot)
        send("reduce", ts, oid, size=lot)
        size -= lot
        if oid in book.orders:
            continue
        if oid == iceberg:
            ts += 1_000_000
            send("add", ts, oid, *key, TIP)
        else:
            queues[key].pop(0)


def second(t, bid, prints, traded):
    """Second `t`'s order events: the window's moves at its start, then its prints."""
    start = (T0 + t) * 10**9
    if t == 0:
        send("clear", start)
    window = {(True, bid - n * TICK) for n in range(LEVELS)} | {(False, bid + TICK + n * TICK) for n in range(LEVELS)}
    for key in sorted(k for k in queues if k not in window):
        empty(key, start)
    if t == PULL_AT:
        empty((False, ASK_WALL), start)
    for level in range(LEVELS):
        for key in ((True, bid - level * TICK), (False, bid + TICK + level * TICK)):
            price = key[1]
            if price == ASK_WALL and t == PULL_AT:
                continue
            if key == (True, BID_WALL):
                target = None
            elif price == ASK_WALL and t < PULL_AT:
                target = None
            else:
                target = max(rest(price, level), traded.get(price, 0) + 1)
            count = rng.randint(1, 12)
            if target:
                move(key, target, count, start)
            elif key not in queues:
                add(key, PLAIN if key[0] else WALL_SIZE, start)
                if key[0]:
                    add(key, TIP, start)
    iceberg = queues[True, BID_WALL][1]
    for ms, price, size, sold in prints:
        take((sold, price), size, start + ms * 10**6, (sold, price) == (True, BID_WALL) and iceberg)
    if not batch:
        send("nothing", start)
    batch[-1]["last"] = True


def main():
    depth, trades = [{"item": ITEM}], [{"item": ITEM}]
    sized, lost = False, False
    last, sign = None, 0
    seen = []  # (second, price, stated size or 0, signed size, was a sell) of every print
    listed = []  # (second, bid, prices listed)
    walls = []  # the bid wall's size at each second's close
    rested = []  # (second, price, side, size, peak) of every frame row
    scripts, held = set(), None  # (second, ms) of the scripted prints; the held price
    for t in range(SECONDS):
        bid = bid_at(t)
        if HELD <= t < HELD + HELD_FOR:
            held = held or bid
            bid = held
        ask = bid + TICK
        prints = [] if t in (RUN, BURST) else tape(t, bid, ask)
        script = scripted(t, bid, ask)
        scripts |= {(t, p[0]) for p in script}
        prints = sorted(prints + script, key=lambda p: p[0])
        traded = {}
        for _, price, size, _ in prints:
            traded[price] = traded.get(price, 0) + size
        second(t, bid, prints, traded)
        rows = book.frame((T0 + t + 1) * 10**9)
        listed.append((t, bid, {r["price"] for r in rows}))
        rested += [(t, r["price"], r["side"], int(r["size"]), int(r["peak"])) for r in rows]
        walls.append(book.level(True, BID_WALL))
        depth.append(
            dict(knowable_utc=T0 + t + 1, spot=px((bid + ask) / 2),
                 scope=dict(levels=LEVELS, venues=["XCME"]), orders=batch[:], rows=rows)
        )
        batch.clear()
        for ms, price, size, sold in prints:
            ns = (T0 + t) * 10**9 + ms * 10**6
            row = dict(symbol=SYMBOL, ts_event=ns, ts_init=ns + 200_000, price=px(price), conditions=[],
                       exchange="XCME")
            if t < 30 or sized:
                row["size"] = str(size)
            else:
                sized = True
            if (t, ms) in scripts or (rng.random() < 1 / 3):
                row["aggressor"] = "sell" if sold else "buy"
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
            stated = int(row.get("size", 0))
            seen.append((t, price, stated, row.get("side", 0) * stated, sold))
            trades.append(dict(knowable_utc=T0 + t, spot=px(price), rows=[row]))
    for name, lines in (("depth", depth), ("trades", trades)):
        (out / f"{name}.jsonl").write_text("".join(json.dumps(line, separators=(",", ":")) + "\n" for line in lines))

    assert all(b >= BID_WALL for _, b, _ in listed) and min(p for _, p, *_ in seen) >= BID_WALL, "price below the bid wall"
    assert all(px(BID_WALL) in prices for _, _, prices in listed), "bid wall unlisted"
    assert all(px(ASK_WALL) in prices for t, _, prices in listed if t <= PULL_AT), "ask wall unlisted"
    absorbed = sum(size for t, p, size, _, sold in seen if sold and p == BID_WALL and 205 <= t < 260)
    assert 1200 <= absorbed <= 1800, f"{absorbed} sold into the bid wall"
    assert min(walls[205:260]) >= 1500, f"bid wall down to {min(walls[205:260])}"
    top = max(range(len(seen)), key=lambda i: (seen[i][1], -i))
    assert seen[top][0] > PULL_AT and seen[top][1] > ASK_WALL, f"high print {seen[top]}"
    cvd = sum(signed for *_, signed, _ in seen[: top + 1])
    assert cvd < sum(signed for t, _, _, signed, _ in seen if t < 120), "no divergence"
    assert all(any(t == s and size for t, _, size, _, _ in seen) for s in range(230, 235)), "second without a sized print"
    walled = {(px(BID_WALL), "bid"): range(SECONDS), (px(ASK_WALL), "ask"): range(PULL_AT + 1)}
    over = [r for r in rested if max(r[3:]) > REST_CAP and r[0] not in walled.get(r[1:3], ())]
    assert not over, f"{len(over)} resting levels over {REST_CAP}, first {over[0]}"
    refills = [(line["knowable_utc"] - T0 - 1, r["side"], r["price"]) for line in depth[1:] for r in line["rows"]
               if "refilled" in r]
    assert all(r[1:] == ("bid", px(BID_WALL)) for r in refills), f"refilled off the iceberg: {refills}"
    assert sum(205 <= t < 260 for t, *_ in refills) >= 2, "the iceberg refills fewer than twice in 205-260 s"
    size = (out / "depth.jsonl").stat().st_size
    assert size < 10_000_000, f"depth.jsonl is {size} bytes"


main()
