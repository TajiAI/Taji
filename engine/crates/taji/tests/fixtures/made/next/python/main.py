import taji

p = taji.plugin()


def row(words):
    return {"ts_utc": 1700000000, "level": float(words.get("scale", 1))}


@p.read("madepy.level")
async def read(ask):
    await p.get("bars", f"symbols={ask['class']}:{ask['asked']}&timeframe=1m&from=0", rows=True)
    return [row(ask["words"])]


@p.stream
async def stream(sub):
    p.push(sub["sub"], [row(sub.get("words") or {})])
    p.end(sub["sub"], 503, "played")


p.run()
