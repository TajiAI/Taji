#!/usr/bin/env python3
"""The wire's read and verb latency against a running kernel, idle or under `contend.py`'s hog.

Usage: read_gate.py <port> --build <word> [--gate] [--rounds N] [--out [<json>]]

Export the TAJI_STATE_DIR the kernel launched with (its `wire-token`). Rows, `--rounds` (default 200) sequential each:
`read/ui`, `read/link`, `read/desks`, the active Desk's `chart/<pane>/objects` and `watchlist`, `GET /` (its bytes),
`GET /get/indicators` (the loop's own arm, off `answer_wire`) on the chart pane's first binding, and `read/ui/settings`,
answered on the connection thread: the control. Then 20 concurrent x 10 rounds of `read/ui`, `read/link` and the control,
then 50 cycles on the active chart pane of `add_annotation` (a horizontal line), `set_anchors`, `delete_object`; every
object made is deleted, a failure included, but each cycle leaves undo steps: ~150 a run on the active chart against
`UNDO_STACK_CAPACITY` 200 (`taji-chart-objects/src/undo.rs`), so a run on a real state evicts that chart's own
undo. Each row prints n, p50, p99, max and the last body's bytes; first the active Desk's bar, indicator-row and object
counts (indicator rows need `pyarrow`, else `?`) and the tick state (`read/data/liveness`).
A time is the client's wall per request (connect, ask, read the body), so it carries this Python's own overhead: 20
threads under one GIL cost a few ms a request on their own, so the control x20 row, which never touches the loop, is the
client's floor, printed beside the x20 rows and subtracted from them before their budgets (a floor above a row holds 0; a
floor over a budget, strictly, leaves its row UNDECIDED, its `reason` in the JSON: instrument-limited, not the kernel's).
On a release build the control x20 p50 floor is over the 1 ms p50 budget, idle and contended,
so on this client the x20 p50 rows are UNDECIDED (and contended the p99 rows too): a before/after compares the decided
FAIL count, never the UNDECIDED one. A refused or reset connection is an error on its row, and a row short of its count
fails.

`CONTEND=1|build` runs the whole run, its setup reads included, under one `contend.with_hog` (its span printed and in
the JSON); a setup read refused under it exits, as idle, with no row. `--gate` holds the release budgets: every
`GET /read/*` row p50 <= 1 ms, the 20-concurrent rows (less the control x20's p50 and p99, the client floor, itself
ungated) p99 <= 5 ms, every verb row p99 <= 10 ms (at n=50 a verb's p99 is its max), a row with a non-200 a FAIL; it
prints `gate FAIL <n> UNDECIDED <m>`, exit = n + m. `--out` writes the rows and budgets (`name, p50, p99, n` each) as
JSON, by default to
`target/perf/<date>-<build>-<idle|contend>.json` under this checkout; `--build` names the build (`debug` or `release`).
"""
import argparse, datetime, http.client, json, math, os, sys, threading, time, urllib.parse

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import contend

READ_P50_MS, READ_P99_MS, VERB_P99_MS = 1.0, 5.0, 10.0
CONCURRENT, CONCURRENT_ROUNDS, VERB_CYCLES = 20, 10, 50
CONTROL = "/read/ui/settings (connection thread)"
STYLE = {"color": "#f59e0b", "opacity": 1, "width": "thin", "line_style": "dashed"}


def pct(samples, p):
    """The nearest-rank `p`th percentile of `samples`."""
    s = sorted(samples)
    return s[max(0, math.ceil(p / 100 * len(s)) - 1)]


def summary(name, ms, nbytes, errors=0, concurrent=1, expected=None):
    return {"name": name, "n": len(ms), "p50": pct(ms, 50), "p99": pct(ms, 99), "max": max(ms), "bytes": nbytes,
            "errors": errors, "concurrent": concurrent, "expected": len(ms) if expected is None else expected}


def line(r):
    tail = f"  errors {r['errors']}" if r["errors"] else ""
    return (f"{r['name']:<53} n={r['n']:<4} p50 {r['p50']:8.3f} ms  p99 {r['p99']:8.3f} ms  max {r['max']:8.3f} ms"
            f"  bytes {r['bytes']}{tail}")


def judge(rows):
    """One `(ok, text, budget)` per budget a row falls under, in row order; a concurrent row is held less the control's
    concurrent row (the client's floor), which is itself ungated."""
    out = []
    floor = next((r for r in rows if r["concurrent"] > 1 and CONTROL in r["name"]), None)
    def hold(r, metric, limit, base=None):
        short = r["n"] < r.get("expected", r["n"])
        f = base[metric] if base else 0.0
        net = max(0.0, r[metric] - f)  # a floor above the row holds nothing, never a negative that passes any budget
        # a floor over the budget leaves no room to measure the row in: undecided, which fails the gate
        reason = (f"client floor {f:.3f} ms over the {limit:g} ms budget: this Python's {CONCURRENT} threads under one GIL; "
                  "measure with a lower-floor client (one process per worker) or on the kernel side") if f > limit else None
        ok = net <= limit and not r["errors"] and not short and reason is None
        why = (f" errors {r['errors']}" if r["errors"] else "") + (f" n {r['n']} < {r['expected']}" if short else "")
        held = f" - client floor {f:.3f} ms = {net:.3f} ms" if base else ""
        if metric == "p99" and r["n"] < 100: why += f" (p99 is the max at n={r['n']})"
        if reason: why += f": {reason}"
        out.append((ok, f"{r['name']} {metric} {r[metric]:.3f} ms{held} <= {limit:g} ms{why}",
                    {"name": f"{r['name']} {metric}", "p50": r["p50"], "p99": r["p99"], "n": r["n"], "limit_ms": limit,
                     "floor_ms": f if base else None, "pass": ok, "reason": reason}))
    for r in rows:
        if r["concurrent"] > 1 and CONTROL in r["name"]:
            continue
        if r["name"].startswith("GET /read/"):
            base = floor if r["concurrent"] > 1 else None
            hold(r, "p50", READ_P50_MS, base)
            if r["concurrent"] > 1: hold(r, "p99", READ_P99_MS, base)
        elif r["name"].startswith("POST /verb/"):
            hold(r, "p99", VERB_P99_MS)
    return out


def gate_lines(verdicts):
    """`(lines, fails, undecided)` for `--gate`: PASS, FAIL or UNDECIDED (a floor over its budget) per budget, the two
    counted apart so an instrument-limited row never reads as a kernel regression."""
    lines = [f"{'PASS' if ok else 'UNDECIDED' if b['reason'] else 'FAIL'} · {text}" for ok, text, b in verdicts]
    undecided = sum(b["reason"] is not None for _, _, b in verdicts)
    return lines, sum(not ok for ok, _, _ in verdicts) - undecided, undecided


def out_path(repo, day, build, mode):
    return os.path.join(repo, "target", "perf", f"{day}-{build}-{'contend' if mode in ('1', 'build') else 'idle'}.json")


class Wire:
    def __init__(self, port, state_dir):
        self.port = port
        try:
            with open(os.path.join(state_dir, "wire-token")) as f: self.token = f.read().strip()
        except OSError:
            sys.exit(f"FAIL · no wire-token in {state_dir}: export the TAJI_STATE_DIR Taji launched with")

    def call(self, method, path, body=None, fatal=True):
        """`(status, raw body, ms)`, the ms the whole exchange took on a fresh connection (the kernel closes each). A socket
        error exits unless `fatal` is false, then it raises (a worker thread's `sys.exit` would vanish)."""
        data = None if body is None else json.dumps(body).encode()
        headers = {"x-taji-token": self.token}
        if data is not None: headers["content-type"] = "application/json"
        t0 = time.perf_counter()
        c = http.client.HTTPConnection("127.0.0.1", self.port, timeout=30)
        try:
            c.request(method, path, body=data, headers=headers)
            r = c.getresponse()
            raw = r.read()
        except OSError as e:
            if not fatal: raise
            sys.exit(f"FAIL · {method} {path}: no Taji answers 127.0.0.1:{self.port} ({e})")
        finally:
            c.close()
        return r.status, raw, (time.perf_counter() - t0) * 1000

    def json(self, path):
        status, raw, _ = self.call("GET", path)
        if status != 200: sys.exit(f"FAIL · GET {path} answered {status}: {raw[:300].decode(errors='replace')}")
        return json.loads(raw)


def sequential(wire, name, path, rounds):
    ms, errors, nbytes = [], 0, 0
    for _ in range(rounds):
        status, raw, t = wire.call("GET", path)
        ms.append(t); nbytes = len(raw); errors += status != 200
    return summary(f"GET {name}", ms, nbytes, errors, expected=rounds)


def concurrent(wire, name, path):
    ms, errors, nbytes, lock = [], [0], [0], threading.Lock()
    for _ in range(CONCURRENT_ROUNDS):
        gate = threading.Barrier(CONCURRENT)
        def one():
            gate.wait()
            t0 = time.perf_counter()
            try:
                status, raw, t = wire.call("GET", path, fatal=False)
            except OSError:  # refused or reset under contention: an error on the row, its time kept
                with lock: ms.append((time.perf_counter() - t0) * 1000); errors[0] += 1
                return
            with lock:
                ms.append(t); nbytes[0] = len(raw); errors[0] += status != 200
        threads = [threading.Thread(target=one) for _ in range(CONCURRENT)]
        for t in threads: t.start()
        for t in threads: t.join()
    return summary(f"GET {name} x{CONCURRENT}", ms, nbytes[0], errors[0], CONCURRENT, CONCURRENT * CONCURRENT_ROUNDS)


def verbs(wire, desk, pane):
    """`VERB_CYCLES` of add, move, delete on one horizontal line; every object it made is gone when this returns."""
    node = f"/verb/desk/{desk}/chart/{pane}"
    times = {"add_annotation": [], "set_anchors": [], "delete_object": []}
    errors = dict.fromkeys(times, 0)
    sizes = dict.fromkeys(times, 0)
    made = []
    def post(verb, body):
        status, raw, t = wire.call("POST", f"{node}/{verb}", body)
        times[verb].append(t); sizes[verb] = len(raw); errors[verb] += status != 200
        return status, raw
    try:
        for i in range(VERB_CYCLES):
            price = 100 + i / 100
            status, raw = post("add_annotation", {"primitive": {"kind": "horizontal", "payload": {"anchor": {"kind": "price_only", "price": price}}},
                                                  "style": STYLE, "scope": {"kind": "desk"}, "label": "read_gate"})
            if status != 200:
                print(f"FAIL · add_annotation answered {status}: {raw[:300].decode(errors='replace')}"); break
            node_of = json.loads(raw).get("node")
            if not node_of:
                print(f"FAIL · add_annotation answered no node: {raw[:300].decode(errors='replace')}"); break
            oid = node_of.rsplit("/", 1)[1]
            made.append(oid)
            post("set_anchors", {"id": oid, "anchors": {"kind": "horizontal", "payload": {"anchor": {"kind": "price_only", "price": price + 1}}}})
            if post("delete_object", {"id": oid})[0] == 200: made.remove(oid)
    finally:
        for oid in list(made):
            if wire.call("POST", f"{node}/delete_object", {"id": oid})[0] == 200: made.remove(oid)
        if made: print(f"FAIL · cleanup: {len(made)} read_gate objects left on desk {desk} pane {pane}: {' '.join(made)}")
    return [summary(f"POST /verb/desk/<active>/chart/<pane>/{v}", ms, sizes[v], errors[v], expected=VERB_CYCLES)
            for v, ms in times.items() if ms]


def indicator_rows(raw, content_type):
    try:
        import wirearrow
    except ImportError:  # wirearrow needs pyarrow
        return None
    return len(wirearrow.body(content_type, raw).rows)


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("port", type=int)
    ap.add_argument("--gate", action="store_true")
    ap.add_argument("--rounds", type=int, default=200)
    ap.add_argument("--out", nargs="?", const="")
    ap.add_argument("--build", required=True)
    a = ap.parse_args()
    state_dir = os.environ.get("TAJI_STATE_DIR") or sys.exit("FAIL · export the TAJI_STATE_DIR Taji launched with")
    wire = Wire(a.port, state_dir)
    mode = os.environ.get("CONTEND")
    def run():  # the whole run under one hog, its setup reads included, so the load has the span to build
        status, raw, _ = wire.call("GET", "/read/ui")
        if status != 200: sys.exit(f"FAIL · read/ui answered {status}: {raw[:300].decode(errors='replace')}")

        root = wire.json("/")
        desk, build = root.get("active"), a.build
        print(f"KERNEL port {a.port} version {root.get('version')} build {build} desks {len(root.get('desks') or [])} active {desk}")
        live = wire.json("/read/data/liveness")
        print(f"TICKS state {live.get('state')} last_tick_utc {live.get('last_tick_utc')} upstreams {len(live.get('upstreams') or [])}")

        pane, binding = None, None
        reads = [("/read/ui", "/read/ui"), ("/read/link", "/read/link"), ("/read/desks", "/read/desks")]
        if desk:
            pane = wire.json(f"/read/desk/{desk}/layout").get("chart_pane_id")
        if pane is not None:
            chart = f"desk/{desk}/chart/{pane}"
            view = wire.json(f"/read/{chart}/view")
            objects = wire.json(f"/read/{chart}/objects")
            bindings = [b["id"] for b in wire.json(f"/read/{chart}/indicators")]
            points = []
            for b in bindings:
                q = urllib.parse.urlencode({"chart": chart, "binding": b})
                c = http.client.HTTPConnection("127.0.0.1", a.port, timeout=30)
                c.request("GET", f"/get/indicators?{q}", headers={"x-taji-token": wire.token})
                r = c.getresponse(); body = r.read(); c.close()
                points.append(indicator_rows(body, r.getheader("content-type")) if r.status == 200 else None)
            shown = "?" if None in points else sum(points)
            print(f"DESK {desk} pane {pane} {view.get('symbol')} {view.get('timeframe')} bars {view.get('bar_count')} "
                  f"indicators {len(bindings)} indicator_rows {shown} objects {len(objects)}")
            reads += [("/read/desk/<active>/chart/<pane>/objects", f"/read/{chart}/objects"),
                      ("/read/desk/<active>/watchlist", f"/read/desk/{desk}/watchlist")]
            binding = bindings[0] if bindings else None
        else:
            print("SKIP · no active Desk with a chart pane: no Desk rows and no verbs")
        reads.append(("/", "/"))
        if binding:
            reads.append(("/get/indicators?chart=<pane>&binding=<first>", "/get/indicators?" + urllib.parse.urlencode({"chart": chart, "binding": binding})))
        elif pane is not None:
            print("SKIP · get/indicators: the chart pane holds no binding")
        reads.append((CONTROL, "/read/ui/settings"))

        rows = [sequential(wire, name, path, a.rounds) for name, path in reads]
        rows += [concurrent(wire, name, path) for name, path in reads[:2] + [reads[-1]]]
        if pane is not None: rows += verbs(wire, desk, pane)
        return root, live, build, rows
    t0 = time.monotonic()
    root, live, build, rows = contend.with_hog(mode, run)
    span = time.monotonic() - t0
    if mode not in (None, "", "0"): print(f"CONTEND span {span:.1f}s: one hog over the whole run, {len(rows)} rows")
    for r in rows: print(line(r))

    verdicts = judge(rows)
    fails = 0
    if a.gate:
        lines, failed, undecided = gate_lines(verdicts)
        for l in lines: print(l)
        print(f"TICKS state {live.get('state')} last_tick_utc {live.get('last_tick_utc')} · gate FAIL {failed} UNDECIDED {undecided}")
        fails = failed + undecided
    else:
        for l in gate_lines(verdicts)[0]:
            if l.startswith("UNDECIDED"): print(l)
    if a.out is not None:
        path = a.out or out_path(contend.REPO, datetime.date.today().isoformat(), build, mode)
        os.makedirs(os.path.dirname(os.path.abspath(path)), exist_ok=True)
        with open(path, "w") as f:
            json.dump({"date": datetime.date.today().isoformat(), "build": build, "mode": "contend" if mode in ("1", "build") else "idle",
                       "contend": mode or None, "contend_span_s": span if mode not in (None, "", "0") else None, "version": root.get("version"), "ticks": live,
                       "budgets": [b for _, _, b in verdicts], "rows": rows}, f, indent=1)
        print(f"OUT {path}")
    return fails if a.gate else 0


if __name__ == "__main__":
    sys.exit(main())
