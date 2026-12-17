#!/usr/bin/env python3
"""`seed.py <store dir> [SYMBOL…]`: the walk's bars, written into a fresh hub store (`TAJI_STORE_DIR`).

The walk's kernel is keyless on an empty store, and the store is the one place a pane's bars come
from (`/ws/market` reads it), so with nothing seeded every pane is empty. Each symbol gets a seeded
random walk filed under Alpaca, as a cache an Alpaca link once filled (under `synthetic` the pane
would read Simulated and send nothing, which is not the market the walk trades), in `<store dir>/taji.duckdb`
over `schema.sql`: `bars:alpaca:<SYM>:D:<adj>` on both bases in `bars_d`, and
`bars:alpaca:<SYM>:1m:split-spinoff` (04:00-20:00 ET, weekdays, held as extended) in `bars_1m` for the intraday
timeframes, each row's `dataset` its key's `layout::dataset_id`. `catalog.db` (`catalog.sql`) holds each series
and its span, reaching a day past now; `pulls.db` (`pulls.sql`) a free pull stamped `vendor_dataset: walk-synthetic`,
already applied. Each series is walked back
from its newest bar, so every run draws the same values counted from the newest, whatever the clock; the stamps move with it: the series ends now, today's daily bar joins at 09:30 ET, and the minutes
fall into other 5m and hourly buckets, so a timeframe built from them differs run to run. `WALK_SEED=<word>`
draws another set. Needs `duckdb==2.0.0` (the kernel's engine) and `xxhash`; `ui_walk.sh`
runs it under `uv` when python3 has not.
"""

import csv
import datetime as dt
import math
import os
import random
import json
import re
import sqlite3
import sys
import tempfile
import zlib
from zoneinfo import ZoneInfo

import duckdb
import xxhash

STORE_SRC = os.path.join(os.path.dirname(os.path.abspath(__file__)), "../../engine/crates/taji-trading/src/hub/store")
ET = ZoneInfo("America/New_York")
UTC = dt.timezone.utc
DAILY_YEARS = 3
MINUTE_DAYS = 45
# Every dataset says what it is, so no reader ever takes these bars for a vendor's.
SYNTHETIC = "walk-synthetic"


def create(path: str) -> duckdb.DuckDBPyConnection:
    """A new store file attached as `store/db.rs` attaches it, `schema.sql`, then `meta` the kernel's `SCHEMA`
    (both numbers read off `db.rs`, never hard-coded)."""
    if duckdb.__version__ != "2.0.0":
        sys.exit(f"seed.py: duckdb {duckdb.__version__}; the kernel's engine is 2.0.0")
    db = open(f"{STORE_SRC}/db.rs").read()
    schema = int(re.search(r"const SCHEMA: i64 = (\d+);", db).group(1))
    row_group = int(re.search(r"const ROW_GROUP_SIZE: u32 = ([\d_]+);", db).group(1))
    con = duckdb.connect()
    con.execute(f"ATTACH '{path}' AS store (ROW_GROUP_SIZE {row_group}); USE store")
    con.execute(open(f"{STORE_SRC}/schema.sql").read())
    con.execute("INSERT INTO meta VALUES (?)", [schema])
    return con


def beside(root: str, name: str) -> sqlite3.Connection:
    """`<root>/<name>.db` over the kernel's own `<name>.sql`."""
    lite = sqlite3.connect(os.path.join(root, f"{name}.db"))
    lite.executescript(open(f"{STORE_SRC}/{name}.sql").read())
    return lite


def walk(rng: random.Random, price: float, times: list[dt.datetime], vol: float, volume: float):
    """`times`' bars, the newest closing at `price` and each open the close before it."""
    rows = []
    for t in reversed(times):
        close = price
        open_ = max(1.0, close * math.exp(rng.gauss(0.0, vol)))
        high = max(open_, close) * (1 + abs(rng.gauss(0.0, vol / 2)))
        low = min(open_, close) * (1 - abs(rng.gauss(0.0, vol / 2)))
        rows.append((int(t.timestamp()), *(round(v, 2) for v in (open_, high, low, close)), round(volume * (0.5 + rng.random()))))
        price = open_
    return rows[::-1]


def dataset_id(key: str) -> int:
    """`layout::dataset_id`: xxh3-64 of the key's bytes, two's complement."""
    h = xxhash.xxh3_64_intdigest(key.encode())
    return h - (1 << 64) if h >= 1 << 63 else h


def put(con, catalog, pulls, sid: str, symbol: str, interval: str, adjustment: str, session: str, rows: list, start: int, end: int, now: int):
    with tempfile.NamedTemporaryFile("w", newline="", suffix=".csv", delete=False) as out:
        csv.writer(out).writerows((dataset_id(sid), *row) for row in rows)
    con.execute(
        f"INSERT INTO bars_{interval.lower()} (dataset, t, open, high, low, close, volume) SELECT dataset, t, open, high, low, close, volume FROM read_csv(?, header = false, "
        "columns = {'dataset': 'BIGINT', 't': 'BIGINT', 'open': 'DECIMAL(18,9)', 'high': 'DECIMAL(18,9)', "
        "'low': 'DECIMAL(18,9)', 'close': 'DECIMAL(18,9)', 'volume': 'DECIMAL(38,10)'})",
        [out.name],
    )
    os.unlink(out.name)
    dataset = dataset_id(sid)
    catalog.execute(
        "INSERT INTO bars VALUES (?, 'alpaca', 'equity', ?, ?, ?, ?)",
        [dataset, symbol, interval, adjustment, len(rows)],
    )
    catalog.execute("INSERT INTO bar_spans VALUES (?, ?, ?, ?)", [dataset, start, end, session])
    # `"local"`: the pull no vendor answered, which a read's fetches leave out.
    ask = json.dumps({"local": True, "vendor_dataset": SYNTHETIC})
    pull = pulls.execute(
        "INSERT INTO pulls (at_utc, done_utc, status, provider, product, dataset, ask, rows, cost_usd) "
        "VALUES (?, ?, 'ok', 'alpaca', 'bars', ?, jsonb(?), ?, '0')",
        [now, now, dataset, ask, len(rows)],
    ).lastrowid
    catalog.execute("INSERT INTO applied VALUES (?, ?, NULL)", [pull, dataset])


def seed(con, catalog, pulls, symbol: str, now: dt.datetime):
    key = f"{symbol} {os.environ.get('WALK_SEED', 'walk')}"
    rng = random.Random(zlib.crc32(key.encode()))
    last = 50 + rng.random() * 400
    end = int((now + dt.timedelta(days=1)).timestamp())
    today = now.astimezone(ET).date()

    days = [today - dt.timedelta(days=n) for n in range(365 * DAILY_YEARS, -1, -1)]
    days = [d for d in days if d.weekday() < 5 and dt.datetime.combine(d, dt.time(9, 30), ET) <= now]
    stamps = [dt.datetime(d.year, d.month, d.day, tzinfo=UTC) for d in days]
    daily = walk(rng, last, stamps, 0.018, 4e7)
    start = int(stamps[0].timestamp())
    for adjustment in ("split-spinoff", "split-dividend-spinoff"):
        put(con, catalog, pulls, f"bars:alpaca:{symbol}:D:{adjustment}", symbol, "D", adjustment, "regular", daily, start, end, int(now.timestamp()))

    minutes = []
    for d in days[-MINUTE_DAYS:]:
        t = dt.datetime.combine(d, dt.time(4, 0), ET)
        while t.time() < dt.time(20, 0) and t <= now:
            minutes.append(t.astimezone(UTC))
            t += dt.timedelta(minutes=1)
    # Its own draws: how many daily bars came first moves with the calendar.
    rows = walk(random.Random(zlib.crc32(f"{key} 1m".encode())), last, minutes, 0.0009, 2e4)
    put(con, catalog, pulls, f"bars:alpaca:{symbol}:1m:split-spinoff", symbol, "1m", "split-spinoff", "extended", rows, int(minutes[0].timestamp()), end, int(now.timestamp()))
    print(f"seeded {symbol}: {len(daily)} daily, {len(rows)} minutes")


if __name__ == "__main__":
    # A new or empty directory only: never a store that holds anything, a user's real cache above all.
    if os.path.exists(sys.argv[1]) and os.listdir(sys.argv[1]):
        sys.exit(f"seed.py: {sys.argv[1]} is not empty; the walk seeds a new directory only")
    os.makedirs(sys.argv[1], exist_ok=True)
    con = create(os.path.join(sys.argv[1], "taji.duckdb"))
    catalog = beside(sys.argv[1], "catalog")
    pulls = beside(sys.argv[1], "pulls")
    now = dt.datetime.now(UTC).replace(second=0, microsecond=0)
    for symbol in sys.argv[2:] or ["AAPL"]:
        seed(con, catalog, pulls, symbol, now)
    con.execute("CHECKPOINT")
    con.close()
    for lite in (catalog, pulls):
        lite.commit()
        lite.close()
