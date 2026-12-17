"""Pyvendor: `keyed`'s source in Python, on the vendor's own client libraries (`requests`, `websockets`) as written.
It holds only the key's marker: both libraries are given `taji.net`'s relay urls and the marker as the credential,
with no proxy argument and no `NO_PROXY`. `check` and `read` call `/v1/check` and `/v1/rows`, `$WS` is a
websocket at `/v1/socket?token=<marker>` sent the marker again in an auth message. argv[1] is the vendor's host."""

import json
import sys

import requests
import websockets

import taji

VENDOR = sys.argv[1]
p = taji.plugin()


def get(path, **kwargs):
    return requests.get(taji.net.relay_http(VENDOR) + path, timeout=30, **kwargs)


@p.check
def check():
    if p.login is None:
        raise taji.Refused(401, "not_linked", "Pyvendor was greeted with no key.")
    r = get("/v1/check", headers={"x-api-key": p.login["secrets"]["key"]})
    if r.status_code in (401, 403):
        raise taji.Refused(r.status_code, "vendor", r.text[:200])
    if r.status_code != 200:
        raise taji.Refused(502, "unreachable", f"{r.status_code}: {r.text[:200]}")


@p.read("pyvendor.ticks")
def read(ask):
    if p.login is None:
        raise taji.Refused(422, "not_linked", "Pyvendor has no key linked.")
    if ask["asked"] != "$TOY":
        raise taji.Refused(404, "not_listed", "Pyvendor lists $TOY alone.")
    r = get("/v1/rows", params={"apikey": p.login["secrets"]["key"]})
    if r.status_code != 200:
        raise taji.Refused(max(r.status_code, 400), "vendor", r.text[:200])
    lo = ask["from"] if ask["from"] is not None else float("-inf")
    hi = ask["to"] if ask["to"] is not None else float("inf")
    return [row for row in r.json() if lo <= row["ts_utc"] < hi]


@p.stream
async def stream(sub):
    if sub["asked"] != "$WS":
        return p.end(sub["sub"], 404, "Pyvendor lists $WS alone.")
    if p.login is None:
        return p.end(sub["sub"], 403, "Pyvendor has no key linked.")
    key = p.login["secrets"]["key"]
    try:
        async with websockets.connect(taji.net.relay_ws(VENDOR, "/v1/socket?token=" + key)) as ws:
            await ws.send(json.dumps({"action": "auth", "key": key}))
            async for message in ws:
                tick = json.loads(message)
                if "tick" in tick:
                    p.push(sub["sub"], [{"ts_utc": tick["ts_utc"], "price": tick["price"]}])
    except (OSError, websockets.WebSocketException) as e:
        return p.end(sub["sub"], 502, f"stream: {e}")
    p.end(sub["sub"], 502, "the vendor closed the stream")


p.run()
