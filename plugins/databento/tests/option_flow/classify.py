# /// script
# requires-python = "==3.13.*"
# dependencies = ["databento"]
# ///
"""`uv run classify.py <dir>`: writes `<dir>/expected.json`, the `option_flow` rows of `<dir>/tcbbo.dbn*` and `<dir>/definition.dbn*`.

Independent of Taji: it reads the DBN with the vendor's package and applies the trade-side rule (`substrate/taji-brokerage/src/side.rs`) in `decimal.Decimal`. A print with no price, or whose `instrument_id` has no definition, is dropped before any tape sees it. Each contract's tape runs over the file in order, and the contract's price moves it on every classed print: the quote decides a valid quote off its exact mid (`quote`), else the sign of the tape's last price change decides (`tick`), else null.
"""

import json
import sys
from datetime import date
from decimal import Decimal
from pathlib import Path

from databento import DBNStore

SCALE = 10**9
UNDEF_PRICE = 2**63 - 1
COLUMNS = ("symbol", "contract", "ts_event", "ts_init", "ts_utc", "call", "expiry", "strike", "price", "size",
           "bid", "ask", "side", "side_by", "multiplier", "premium", "exchange", "conditions", "delayed")


def px(raw):
    return None if raw == UNDEF_PRICE else Decimal(raw) / SCALE


def text(d):
    return None if d is None else format(d, "f")


def main(dir_):
    dir_ = Path(dir_)
    (flow,) = dir_.glob("tcbbo.dbn*")
    (defs,) = dir_.glob("definition.dbn*")
    listed = {}
    for d in DBNStore.from_file(defs):
        qty = px(d.unit_of_measure_qty)
        listed[d.instrument_id] = (d.raw_symbol, qty if qty is not None and qty > 0 else None)

    tapes, rows = {}, []
    for r in DBNStore.from_file(flow):
        price = px(r.price)
        if price is None or r.instrument_id not in listed:
            continue
        osi, multiplier = listed[r.instrument_id]
        bid, ask = px(r.levels[0].bid_px), px(r.levels[0].ask_px)

        last, sign = tapes.get(osi, (None, 0))
        if last is not None and price != last:
            sign = 1 if price > last else -1
        tapes[osi] = (price, sign)

        if bid is not None and ask is not None and 0 <= bid < ask and 2 * price != bid + ask:
            side, by = (1 if 2 * price > bid + ask else -1), "quote"
        elif sign != 0:
            side, by = sign, "tick"
        else:
            side, by = None, None

        yymmdd = osi[6:12]
        size = Decimal(r.size)
        rows.append({
            "symbol": "SPY",
            "contract": "option:" + osi.replace(" ", ""),
            "ts_event": r.ts_event,
            "ts_init": r.ts_recv,
            "ts_utc": r.ts_recv // 10**9,
            "call": osi[12] == "C",
            "expiry": date(2000 + int(yymmdd[:2]), int(yymmdd[2:4]), int(yymmdd[4:])).isoformat(),
            "strike": text(Decimal(int(osi[13:])) / 1000),
            "price": text(price),
            "size": text(size),
            "bid": text(bid),
            "ask": text(ask),
            "side": side,
            "side_by": by,
            "multiplier": text(multiplier),
            "premium": None if multiplier is None else text(price * size * multiplier),
            "exchange": None,
            "conditions": None,
            "delayed": None,
        })
    assert all(tuple(row) == COLUMNS for row in rows)
    rows.sort(key=lambda r: (r["ts_init"], r["contract"], r["ts_event"], Decimal(r["price"]), Decimal(r["size"])))
    body = ",\n".join(json.dumps(row) for row in rows)
    (dir_ / "expected.json").write_text(f"[\n{body}\n]\n")


main(sys.argv[1])
