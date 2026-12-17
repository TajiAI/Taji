import base64
import io
from decimal import Decimal

import polars as pl

import taji

p = taji.plugin()
HOUR = 3_600
SPAN = 7 * 86_400


async def bars(item, first=None):
    """Every 1h bar of `item` from `first`, walked back one answer at a time; read whole, as no `to` clips an hour."""
    frames, floor, until = [], None, ""
    since = "" if first is None else f"&from={first}"
    while True:
        answer = await p.get("bars", f"symbols={item}&timeframe=1h{since}{until}")
        frame = pl.read_ipc_stream(io.BytesIO(base64.b64decode(answer["body_b64"])))
        if frame.height == 0:
            return frames
        oldest = min(frame["knowable"].cast(pl.Int64).to_list()) // 1_000_000
        if floor is not None and oldest >= floor:
            return frames
        frames.append(frame)
        floor, until = oldest, f"&to={oldest - 1}&at={oldest - 1}"


def price(d):
    return format(d.normalize(), "f")


def zones(frames, first, to):
    """Each hour opening in `[first, to)`: its range, midpoint and width, and the sign of close less open."""
    if not frames:
        return []
    hours = (
        pl.concat(frames)
        .select(
            ts_utc=pl.col("start_dt").cast(pl.Int64) // 1_000_000,
            **{c: pl.col(c).cast(pl.Utf8) for c in ("open", "high", "low", "close")},
        )
        .unique(subset="ts_utc", keep="first", maintain_order=True)
        .filter((pl.col("ts_utc") >= first) & (pl.col("ts_utc") < to))
        .sort("ts_utc")
        .to_dicts()
    )
    rows = []
    for h in hours:
        o, hi, lo, c = (Decimal(h[k]) for k in ("open", "high", "low", "close"))
        rows.append({
            "ts_utc": h["ts_utc"],
            "until_utc": h["ts_utc"] + HOUR,
            "low": price(lo),
            "high": price(hi),
            "mid": price((lo + hi) / 2),
            "bias": (c > o) - (c < o),
            "width": price(hi - lo),
        })
    return rows


@p.read("gatemarks.zones")
async def read(ask):
    to = ask["to"] if ask["to"] is not None else int(taji.now())
    first = max(ask["from"] or 0, to - SPAN)
    return zones(await bars(f"{ask['class']}:{ask['asked']}", first), first, to)


@p.stream
async def stream(sub):
    rows = zones(await bars(f"{sub['class']}:{sub['asked']}"), 0, 2**63 - 1)
    for i in range(0, len(rows), 128):
        p.push(sub["sub"], rows[i : i + 128])
    p.end(sub["sub"], 503, "computed once: read it at history")


p.run()
