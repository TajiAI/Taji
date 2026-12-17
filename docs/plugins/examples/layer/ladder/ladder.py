import asyncio
import time

import taji

p = taji.plugin()
HOUR = 3600


def row(ts, spot):
    steps = range(-10, 11)
    return {
        "ts_utc": ts,
        "price": [str(round(spot) + k) for k in steps],
        "value": [float(k * (11 - abs(k)) * 10) for k in steps],
    }


@p.read("ladder.strikes")
def read(ask):
    spot = float(ask["words"]["spot"])
    hi = min(ask["to"] or 2**62, int(time.time()) + 1)
    lo = ask["from"] if ask["from"] is not None else hi - 24 * HOUR
    rows = [row(ts, spot) for ts in range((lo + HOUR - 1) // HOUR * HOUR, hi, HOUR)]
    return rows[: ask["limit"]] if ask["limit"] is not None else rows


@p.stream
async def stream(sub):
    spot = float(sub["words"]["spot"])
    while True:
        p.push(sub["sub"], [row(int(time.time()), spot)])
        await asyncio.sleep(60)


p.run()
