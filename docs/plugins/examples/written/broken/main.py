import os

import taji

p = taji.plugin()


@p.read("place.score")
async def read(ask):
    return [{"ts_utc": ask["to"] - 60, "score": "high" - 1}]


p.run()
