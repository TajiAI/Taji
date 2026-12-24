# /// script
# requires-python = "==3.13.*"
# dependencies = ["databento"]
# ///
"""Writes synthetic/{tcbbo.dbn,definition.dbn,span.json}: an hour of SPY option prints as OPRA.PILLAR `tcbbo` records, and the day's `definition` records.

Span 2026-11-25 15:00-16:00 UTC, parent `SPY.OPT`: 1,500 prints sorted by `ts_recv`, over 24 listed contracts (two expiries, calls and puts) and one `instrument_id` with no definition. Each quote branch (above, at and near the ask, at the mid, near, at and below the bid, bid 0, locked, crossed, one side or the price UNDEF) holds at least five prints. Six contracts open at the mid; a print with no price is followed by a higher print at the mid, so a classifier that counted it would move its tape. One contract's `unit_of_measure_qty` is UNDEF. Seeded: `uv run gen.py` rewrites the files byte for byte; `uv run classify.py synthetic` writes `synthetic/expected.json`.
"""

import json
import random
from collections import Counter
from datetime import datetime, timezone
from pathlib import Path

import databento_dbn as dbn

UNDEF = dbn.UNDEF_PRICE
TICK = 10_000_000  # $0.01 at 1e-9
T0 = int(datetime(2026, 11, 25, 15, 0, tzinfo=timezone.utc).timestamp())
MIDNIGHT = T0 - T0 % 86_400
SECONDS, PRINTS = 3_600, 1_500
PUBLISHER, ORPHAN, UNDEF_MULTIPLIER = 20, 9_999, 7
MID_FIRST = (0, 5, 9, 13, 17, 21)
EXPIRIES = ((2026, 11, 27), (2026, 12, 18))
STRIKES = (590, 595, 600, 605, 610, 615)

WEIGHTS = {
    "above_ask": 12, "at_ask": 12, "near_ask": 10, "near_bid": 10, "at_bid": 12, "below_bid": 12, "bid0": 5,
    "mid_after_lower": 8, "mid_after_higher": 8, "mid_equal": 4,
    "locked": 3, "crossed": 3, "bid_undef": 3, "ask_undef": 3, "price_undef": 3,
}
FIRST = {k: v for k, v in WEIGHTS.items() if not k.startswith("mid_") and k != "price_undef"}

rng = random.Random(8)
out = Path(__file__).parent / "synthetic"


def contracts():
    """(instrument_id, OSI symbol, call, expiry, strike) for the 24 listed contracts."""
    rows = []
    for expiry in EXPIRIES:
        for strike in STRIKES:
            for call in (True, False):
                osi = f"SPY   {expiry[0] % 100:02}{expiry[1]:02}{expiry[2]:02}{'C' if call else 'P'}{strike * 1000:08}"
                rows.append((1000 + len(rows), osi, call, expiry, strike))
    return rows


def pick(weights):
    return rng.choices(list(weights), list(weights.values()))[0]


def build(label, last, base):
    """(price, bid, ask) in ticks for `label`; None is UNDEF. `last` is the contract's last kept price, else None."""
    c = max(30, (last if last is not None else base) + rng.randint(-2, 2))
    s = rng.choice((1, 2, 3, 4, 5, 6))

    def away():
        p = c if last is None else last + rng.choice((-3, -2, -1, 1, 2, 3))
        return p if p >= 6 and p != last else c + 3
    if label == "above_ask":
        return c + s + rng.randint(1, 3), c, c + s
    if label == "at_ask":
        return c + s, c, c + s
    if label == "near_ask":
        s = rng.choice((3, 4, 5, 6))
        return c + rng.choice([j for j in range(1, s) if 2 * j > s]), c, c + s
    if label == "near_bid":
        s = rng.choice((3, 4, 5, 6))
        return c + rng.choice([j for j in range(1, s) if 2 * j < s]), c, c + s
    if label == "at_bid":
        return c, c, c + s
    if label == "below_bid":
        return c - rng.randint(1, 3), c, c + s
    if label == "bid0":
        ask = rng.randint(2, 8)
        return rng.randint(1, ask + 1), 0, ask
    if label.startswith("mid_"):
        p = {"mid_first": c, "mid_equal": last, "mid_after_lower": (last or 0) + rng.randint(1, 3),
             "mid_after_higher": (last or 0) - rng.randint(1, 3)}[label]
        half = min(rng.choice((1, 2, 3)), p - 1)
        return p, p - half, p + half
    p = away()
    if label == "locked":
        return p, c, c
    if label == "crossed":
        return p, c + s, c
    if label == "bid_undef":
        return p, None, c + s
    if label == "ask_undef":
        return p, c, None
    return None, c, c + s  # price_undef


def px(ticks):
    return UNDEF if ticks is None else ticks * TICK


def main():
    listed = contracts()
    base = {i: rng.randint(60, 400) for i, *_ in listed}
    base[ORPHAN] = 150
    ids = [i for i, *_ in listed]
    last, forced, seen, counts = {}, {}, set(), Counter()
    stamps = sorted(rng.sample(range(5 * 10**6, SECONDS * 10**9), PRINTS))
    records = []
    for ts in stamps:
        iid = ORPHAN if rng.random() < 0.015 else rng.choices(ids, [3 if k % 5 == 0 else 1 for k in range(len(ids))])[0]
        at = ids.index(iid) if iid != ORPHAN else None
        if iid == ORPHAN:
            label = rng.choice(("at_ask", "above_ask", "at_bid"))
        elif iid not in seen:
            label = "mid_first" if at in MID_FIRST else pick(FIRST)
        elif iid in forced:
            label = forced.pop(iid)
        else:
            label = pick(WEIGHTS)
        if label == "mid_after_higher" and last[iid] < 12:
            label = "mid_after_lower"
        seen.add(iid)
        price, bid, ask = build(label, last.get(iid), base[iid])
        if price is None:
            forced[iid] = "mid_after_lower"
        else:
            last[iid] = price
        counts[label if iid != ORPHAN else "orphan"] += 1
        ts_recv = (T0 * 10**9) + ts
        records.append(
            dbn.CMBP1Msg(
                rtype=0xC2, publisher_id=PUBLISHER, instrument_id=iid, ts_event=ts_recv - rng.randint(20_000, 800_000),
                price=px(price), size=rng.choice((1, 1, 2, 3, 5, 10, 25, 100, 250)), action=dbn.Action.TRADE,
                side=dbn.Side.NONE, ts_recv=ts_recv,
                levels=dbn.ConsolidatedBidAskPair(px(bid), px(ask), 0 if bid is None else rng.randint(1, 500),
                                                  0 if ask is None else rng.randint(1, 500)),
            )
        )
    for label in (*WEIGHTS, "mid_first", "orphan"):
        assert counts[label] >= 5, (label, counts[label])
    assert sum(1 for n in Counter(ts // 10**9 for ts in stamps).values() if n > 1) >= 20

    flow = dbn.Metadata(dataset="OPRA.PILLAR", start=T0 * 10**9, stype_in=dbn.SType.PARENT,
                        stype_out=dbn.SType.INSTRUMENT_ID, schema=dbn.Schema.TCBBO, symbols=["SPY.OPT"],
                        end=(T0 + SECONDS) * 10**9)
    defs = dbn.Metadata(dataset="OPRA.PILLAR", start=MIDNIGHT * 10**9, stype_in=dbn.SType.PARENT,
                        stype_out=dbn.SType.INSTRUMENT_ID, schema=dbn.Schema.DEFINITION, symbols=["SPY.OPT"],
                        end=(T0 + SECONDS) * 10**9)
    definitions = []
    for k, (iid, osi, call, (y, m, d), strike) in enumerate(listed):
        expiration = int(datetime(y, m, d, 21, 0, tzinfo=timezone.utc).timestamp()) * 10**9
        definitions.append(
            dbn.InstrumentDefMsg(
                publisher_id=PUBLISHER, instrument_id=iid, ts_event=MIDNIGHT * 10**9 + 1, ts_recv=MIDNIGHT * 10**9 + 2,
                min_price_increment=TICK, min_price_increment_amount=100 * TICK, display_factor=10**9, raw_symbol=osi, asset="SPY", security_type="OOS",
                instrument_class=dbn.InstrumentClass.CALL if call else dbn.InstrumentClass.PUT,
                security_update_action=dbn.SecurityUpdateAction.ADD, expiration=expiration,
                unit_of_measure_qty=UNDEF if k == UNDEF_MULTIPLIER else 100 * 10**9,
                strike_price=strike * 10**9, underlying="SPY", exchange="XOPR",
            )
        )
    out.mkdir(exist_ok=True)
    (out / "tcbbo.dbn").write_bytes(bytes(flow) + b"".join(bytes(r) for r in records))
    (out / "definition.dbn").write_bytes(bytes(defs) + b"".join(bytes(r) for r in definitions))
    (out / "span.json").write_text(
        json.dumps({"symbols": "equity:SPY", "from": T0, "to": T0 + SECONDS}) + "\n"
    )


main()
