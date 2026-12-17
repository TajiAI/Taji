import base64
import io

import polars as pl

import taji

p = taji.plugin()
SPAN = 7 * 86_400


async def bars(item, first=None, to=None):
    """Every 1m bar of `item` in `[first, to)`, walked back one answer at a time."""
    frames, floor = [], None
    since = "" if first is None else f"&from={first}"
    until = "" if to is None else f"&to={to}"
    while True:
        answer = await p.get("bars", f"symbols={item}&timeframe=1m{since}{until}")
        frame = pl.read_ipc_stream(io.BytesIO(base64.b64decode(answer["body_b64"])))
        if frame.height == 0:
            return frames
        oldest = min(frame["knowable"].cast(pl.Int64).to_list()) // 1_000_000
        if floor is not None and oldest >= floor:
            return frames
        frames.append(frame)
        floor, until = oldest, f"&to={oldest - 1}&at={oldest - 1}"


def scored(frames, first, to):
    """Each bar opening in `[first, to)`, scored where it closed in its range."""
    if not frames:
        return []
    return (
        pl.concat(frames)
        .select(
            ts_utc=pl.col("start_dt").cast(pl.Int64) // 1_000_000,
            close=pl.col("close").cast(pl.Float64),
            high=pl.col("high").cast(pl.Float64),
            low=pl.col("low").cast(pl.Float64),
        )
        .unique(subset="ts_utc", keep="first", maintain_order=True)
        .filter((pl.col("ts_utc") >= first) & (pl.col("ts_utc") < to))
        .sort("ts_utc")
        .select(
            "ts_utc",
            score=pl.when(pl.col("high") > pl.col("low"))
            .then((pl.col("close") - pl.col("low")) / (pl.col("high") - pl.col("low")))
            .otherwise(0.5)
            .clip(0, 1)
            .round(4),
        )
        .to_dicts()
    )


@p.read("place.score")
async def read(ask):
    to = ask["to"] if ask["to"] is not None else int(taji.now())
    first = max(ask["from"] or 0, to - SPAN)
    return scored(await bars(f"{ask['class']}:{ask['asked']}", first, to), first, to)


@p.stream
async def stream(sub):
    rows = scored(await bars(f"{sub['class']}:{sub['asked']}"), 0, 2**63 - 1)
    for i in range(0, len(rows), 128):
        p.push(sub["sub"], rows[i : i + 128])
    p.end(sub["sub"], 503, "scored once: read it at history")


p.run()
