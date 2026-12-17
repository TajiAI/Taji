import csv
import io
from datetime import datetime, timezone

import taji
from taji import net

p = taji.plugin()
VENDOR = "127.0.0.1:47391"


async def fetch(path):
    host, port = VENDOR.rsplit(":", 1)
    reader, writer = await net.open_connection(host, int(port))
    writer.write(f"GET {path} HTTP/1.0\r\nHost: {VENDOR}\r\n\r\n".encode())
    await writer.drain()
    answer = await reader.read()
    writer.close()
    return answer.partition(b"\r\n\r\n")[2].decode()


def day(text):
    return int(datetime.fromisoformat(text).replace(tzinfo=timezone.utc).timestamp())


@p.read("shorts.interest")
async def read(ask):
    text = await fetch(f"/short_interest?symbol={ask['asked']}")
    rows = [{"ts_utc": day(r["settlement_date"]), "short_interest": int(r["short_interest"])}
            for r in csv.DictReader(io.StringIO(text))]
    first = ask["from"] if ask["from"] is not None else 0
    to = ask["to"] if ask["to"] is not None else 2**62
    return [r for r in rows if first <= r["ts_utc"] < to]


p.run()
