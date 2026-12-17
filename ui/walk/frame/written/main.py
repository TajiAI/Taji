import time

import taji

p = taji.plugin()


def scored(first, to):
    first = -(-first // 60) * 60
    return [{"ts_utc": t, "score": (t // 60 % 60) / 60} for t in range(first, to, 60)]


@p.read("rank.score")
def read(ask):
    to = ask["to"] or int(time.time())
    return scored(ask["from"] or to - 86_400, to)


@p.stream
async def stream(sub):
    p.push(sub["sub"], scored(1_700_000_000, 1_700_000_600))
    p.end(sub["sub"], 503, "the fixtures are played")


p.run()
