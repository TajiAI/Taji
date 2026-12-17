#!/usr/bin/env python3
"""`series_ab.py <port> <out.json>`: the bars a chart is served over the seeded store, and how fast a cold one loads.

An A/B gate for a change to the chart's data path: run it on each build over a fresh copy of the same store, then
compare the two files' `bars` (identical) and `first_load_median_s`.

Setup: lay the store with `SEED_STORE=<dir>/store cargo test -p taji-open --test heavy_provider_swap -- --ignored lay_at_seed_store`
(`engine/crates/taji-open/tests/seed`: SIMQ, 1m over 2025 Q1, daily from mid-2023), boot a headless kernel on it
(`TAJI_HEADLESS=1 TAJI_WIRE=<port> TAJI_STATE_DIR=<dir>/state TAJI_STORE_DIR=<dir>/store`, `settings.json`
turning each keyless source's `data.<id>` off so nothing reads the network), and run this with that `TAJI_STATE_DIR` under
`.python/python`. It quits the kernel at the end.

Steps, each through the window's path: the active desk's chart pane is set to SIMQ at 1m, 5m and D in turn; at each,
`/ws/market` streams the pane's key (its session and dividends) and every history row is kept until the socket is quiet,
then `set_visible_range` asks a range starting 500 bars before the first, and the scroll-back's rows are kept until
the view answers. Then the pane moves to W, so no timeframe above is held, and five times: wait out the pipeline's
linger (an unheld key is dropped after 60 s), then stream 1m, 5m and D at once, each timed from its ask to its first
history frame; a round's time is its slowest. `bars` is every row served, by timeframe, sorted by time.
"""
import io, json, os, statistics, sys, time, urllib.error, urllib.request

import pyarrow as pa

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import wslive  # noqa: E402

SYMBOL = "equity:SIMQ"
TIMEFRAMES = {"1m": 60, "5m": 300, "D": 86_400}
LINGER_S = 62
QUIET_S = 3


def call(port, token, method, path, body=None):
    data = None if body is None else json.dumps(body).encode()
    req = urllib.request.Request(f"http://127.0.0.1:{port}/{path}", data=data, method=method,
                                 headers={"x-taji-token": token, "content-type": "application/json"})
    try:
        with urllib.request.urlopen(req, timeout=60) as r:
            return r.status, json.loads(r.read() or b"null")
    except urllib.error.HTTPError as e:
        return e.code, json.loads(e.read() or b"null")


def rows(arrow):
    """`[t, open, high, low, close, volume, provider, closed]` per row."""
    table = pa.ipc.open_stream(io.BytesIO(arrow)).read_all()
    return [[int(r["start_dt"].timestamp())] + [str(r[c]) for c in ("open", "high", "low", "close", "volume")]
            + [r["provider"], r["closed"]] for r in table.to_pylist()]


def heard(sock, quiet_s, until=None):
    """Each `(header, rows)` frame until `quiet_s` passes with none, or `until(header)` holds."""
    out = []
    while True:
        got = False
        for header, arrow in frames(sock, quiet_s):
            got = True
            out.append((header, rows(arrow) if arrow else []))
            if until and until(header):
                return out
        if not got:
            return out


def frames(sock, timeout_s):
    """`wslive.sized`, with each frame's Arrow tail."""
    deadline = time.time() + timeout_s
    while True:
        left = deadline - time.time()
        if left <= 0:
            return
        sock.settimeout(left)
        try:
            first = sock.recv(1)
        except OSError:
            return
        if not first:
            return
        sock.settimeout(30)
        n = wslive._exact(sock, 1)[0] & 0x7F
        if n == 126: n = int.from_bytes(wslive._exact(sock, 2), "big")
        elif n == 127: n = int.from_bytes(wslive._exact(sock, 8), "big")
        payload = wslive._exact(sock, n)
        opcode = first[0] & 0x0F
        if opcode == 8: return
        if opcode == 9: wslive.send(sock, payload, 10)
        if opcode == 2:
            length = int.from_bytes(payload[:4], "little")
            header = json.loads(payload[4:4 + length])
            yield header, payload[4 + length:]
            deadline = time.time() + timeout_s


def ask(view, sid):
    msg = {"type": "stream", "id": sid, "product": "bars", "symbols": [view["symbol"]], "timeframe": view["timeframe"],
           "session": view.get("session") or "regular"}
    if view.get("adjust_dividends"): msg["adjustment"] = "split-dividend-spinoff"
    return msg


def main():
    port, out = int(sys.argv[1]), sys.argv[2]
    token = open(os.path.join(os.environ["TAJI_STATE_DIR"], "wire-token")).read().strip()
    desks = call(port, token, "GET", "read/desks")[1]
    desk = next(d for d in desks if d.get("active"))["id"]
    chart = f"desk/{desk}/chart/1"
    print(call(port, token, "POST", f"verb/{chart}/set_symbol", {"symbol": SYMBOL}))
    bars = {}
    for tf, secs in TIMEFRAMES.items():
        print(call(port, token, "POST", f"verb/{chart}/set_timeframe", {"timeframe": tf}))
        view = call(port, token, "GET", f"read/{chart}/view")[1]
        sock = wslive.open(port, token, "/ws/market")
        wslive.send(sock, json.dumps(ask(view, "b")))
        load = heard(sock, QUIET_S)
        served = [r for h, rs in load if h.get("type") == "rows" for r in rs]
        statuses = [h for h, _ in load if h.get("type") == "status"]
        first = min(r[0] for r in served) if served else None
        scroll = []
        if first is not None:
            # The pane's own first bar may lead the socket's: wait until it has its load.
            time.sleep(1)
            live = wslive.open(port, token, "/ws/live")
            code, body = call(port, token, "POST", f"verb/{chart}/set_visible_range",
                              {"from": first - 500 * secs, "to": first + 50 * secs})
            print(tf, "set_visible_range", code, body)
            if code == 202:
                for h in wslive.changes(live, 60):
                    if h.get("path", "").endswith("chart/view") and h.get("type") in ("changed", "failed"):
                        print(tf, h.get("type"), h.get("err", ""))
                        break
            live.close()
            scroll = [r for h, rs in heard(sock, QUIET_S) if h.get("type") == "rows" for r in rs]
        sock.close()
        every = {r[0]: r for r in served + scroll}
        bars[tf] = [every[t] for t in sorted(every)]
        print(tf, "load", len(served), "scroll", len(scroll), "status", statuses[-1] if statuses else None)
    print(call(port, token, "POST", f"verb/{chart}/set_timeframe", {"timeframe": "W"}))
    rounds = []
    for n in range(5):
        time.sleep(LINGER_S)
        socks, sent = {}, {}
        for tf in TIMEFRAMES:
            view = {"symbol": SYMBOL, "timeframe": tf, "session": "extended" if tf != "D" else None}
            socks[tf] = wslive.open(port, token, "/ws/market")
        for tf, sock in socks.items():
            view = {"symbol": SYMBOL, "timeframe": tf, "session": "extended" if tf != "D" else None}
            sent[tf] = time.monotonic()
            wslive.send(sock, json.dumps(ask(view, "t")))
        took = {}
        for tf, sock in socks.items():
            for h in wslive.frames(sock, 120):
                if h.get("type") == "rows" and h.get("history"):
                    took[tf] = time.monotonic() - sent[tf]
                    break
            sock.close()
        rounds.append(took)
        print("round", n + 1, took)
    totals = [max(r.values()) for r in rounds if len(r) == len(TIMEFRAMES)]
    result = {
        "bars": bars,
        "counts": {tf: len(b) for tf, b in bars.items()},
        "rounds": rounds,
        "first_load_median_s": statistics.median(totals) if totals else None,
    }
    with open(out, "w") as f:
        json.dump(result, f)
    print(json.dumps({k: result[k] for k in ("counts", "first_load_median_s")}))
    call(port, token, "POST", "verb/ui/quit", {})


if __name__ == "__main__":
    main()
