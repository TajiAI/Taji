import taji

p = taji.plugin()
ROW = {"ts_utc": 1700000000, "level": 1.0}


@p.read("madepy.level")
async def read(ask):
    await p.get("bars", f"symbols={ask['class']}:{ask['asked']}&timeframe=1m&from=0", rows=True)
    return [ROW]


@p.stream
async def stream(sub):
    p.push(sub["sub"], [ROW])
    p.end(sub["sub"], 503, "played")


p.run()
