"""Writes trades.jsonl: a 2026-12-02 session (09:30 to 16:00 ET) of `equity:DARK` prints, in 30 s batches of 1 to 6, each with a spot.

Sizes are log-normal (median 1,400, sigma 0.75, about a decade wide from the 5th to the 95th percentile). A third of the prints state `off_exchange` true (exchange D), 60% false (Q) and 10% state none; 55% state an `aggressor`. About a dozen off-exchange prints reach $1M, some repeating a price so the profile has uneven bars; on-exchange and unstated prints also reach it and must stay out. The last 90 minutes, which `taji plugin check`'s chart draws, are busier so more of the blocks fall in view. Seeded: `python3 fixtures/gen.py` rewrites the file byte for byte.
"""

import json
import math
import random
from datetime import datetime, timezone
from pathlib import Path

T0 = int(datetime(2026, 12, 2, 14, 30, tzinfo=timezone.utc).timestamp())
WINDOWS, WINDOW_S, BUSY_FROM = 780, 30, 600
MEDIAN, SIGMA, BLOCK_USD = 1400, 0.75, 1_000_000
SEED = 12

rng = random.Random(SEED)
levels_rng = random.Random(SEED + 1000)
levels = []
mid = 150.0
out = [json.dumps({"item": "equity:DARK"})]

for k in range(WINDOWS):
    start = T0 + WINDOW_S * k
    rows = []
    count = rng.choice([3, 4, 5, 6] if k >= BUSY_FROM else [1, 2, 2, 3])
    for ts in sorted(rng.uniform(0, WINDOW_S) for _ in range(count)):
        mid = max(140.0, min(160.0, mid + rng.gauss(0, 0.04) + (150.0 - mid) * 0.002))
        r = rng.random()
        off = True if r < 0.30 else (None if r < 0.40 else False)
        size = max(1, round(math.exp(rng.gauss(math.log(MEDIAN), SIGMA))))
        price = round(mid + rng.gauss(0, 0.01), 2)
        if off is True and price * size >= BLOCK_USD:
            near = [p for p in levels if abs(p - price) < 0.1]
            if near and levels_rng.random() < 0.6:
                price = levels_rng.choice(near)
            else:
                levels.append(price)
        ev = int((start + ts) * 1e9) + rng.randrange(0, 10**6) * 1000
        row = {"symbol": "DARK", "ts_event": ev, "ts_init": ev + 40_000, "price": f"{price:.2f}", "size": str(size), "conditions": []}
        if off is not None:
            row["exchange"] = "D" if off else "Q"
            row["off_exchange"] = off
        if rng.random() < 0.55:
            row["aggressor"] = "buy" if rng.random() < 0.5 else "sell"
        rows.append(row)
    out.append(json.dumps({"knowable_utc": start + WINDOW_S, "spot": rows[-1]["price"], "rows": rows}, separators=(",", ":")))

(Path(__file__).parent / "trades.jsonl").write_text("\n".join(out) + "\n")
