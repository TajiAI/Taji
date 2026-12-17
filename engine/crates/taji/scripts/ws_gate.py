#!/usr/bin/env python3
"""`/ws/live`'s frame rate and sizes over a window, and a verb's time to its first frame.

Usage: ws_gate.py <port> [--seconds 60] [--verbs] [--out <json>]. Export the TAJI_STATE_DIR the kernel launched with
(its wire-token). Prints frames per minute and bytes, the (type, path or link record) histogram of every path a frame
carried (an envelope's each), identical consecutive `link` frames, the most frames in any 16 ms window (every type,
then `changed` envelopes, `failed`, link records and `lagged` apart), envelopes naming a path twice, paths carrying a
node's value, `seq` that failed to rise, and the serialized sizes of `read/link` and `read/ui` against the 8 KB a
value-carrying push may hold. Then it reconnects with `since` its last `seq` (after a `ui/settings/set` with `--verbs`)
and prints the `hello`'s `paths` count, or `resync`, which FAILs.
The exit code is the count of FAIL lines.
`--verbs` posts `ui/settings/set` on the key `ws_gate.probe` (its prior value set back after) and an `add_annotation`
then `delete_object` on the active Desk's chart, its first chart pane when it has several (a Desk made, then deleted,
when none is), ROUNDS times each, and prints each one's reply and first-frame latency. `CONTEND` as `contend.py` takes it. `--out` writes the run as
`{gate, date, build, mode, port, seconds, budgets: [{name, p50, p99, max, n}], …}` (`build` from `GATE_BUILD`).
"""
import argparse, collections, datetime, json, os, sys, threading, time, urllib.error, urllib.request
import contend, wslive

WINDOW_S = 0.016
NODE_LIMIT = 8192
ROUNDS = 5
PROBE = "ws_gate.probe"


def window_counts(times, window=WINDOW_S):
    """Per sorted time, how many of `times` fall in the `window` ending at it (it included, the span shorter than `window`)."""
    out, lo = [], 0
    for hi, t in enumerate(times):
        while t - times[lo] >= window: lo += 1
        out.append(hi - lo + 1)
    return out


def chart_of(desk, layout):
    """The chart path the verbs post to: a Desk of several chart panes refuses the bare path 404, so its layout's first."""
    panes = [p.get("paneId") for p in ((layout or {}).get("panes") or []) if p.get("kind") == "chart"]
    return f"desk/{desk}/chart/{panes[0]}" if len(panes) > 1 else f"desk/{desk}/chart"


def max_in_window(times, window=WINDOW_S):
    """The most of the sorted `times` inside any span shorter than `window`; 0 for none."""
    return max(window_counts(times, window), default=0)


def items(header):
    """What a frame carries, one header a path: an envelope's paths each as `changed`, any other frame itself."""
    if header.get("type") == "changed" and isinstance(header.get("paths"), list):
        return [{"type": "changed", "seq": header.get("seq"), **path} for path in header["paths"]]
    return [header]


def key(header):
    """An item's histogram key: its type, then its path, `link`'s with the record, a carried value marked."""
    path = header.get("path") or header.get("record") or "-"
    if path == "link" and header.get("record"): path = f"link {header['record']}"
    if "value" in header: path = f"{path} (value)"
    return f"{header.get('type', '?')} {path}"


def seq_falls(seqs):
    """Each `(after, got)` where `got` does not rise past `after`: on `/ws/live` a skip is a merge, a fall a bug."""
    return [(a, b) for a, b in zip(seqs, seqs[1:]) if b <= a]


def identical_links(headers):
    """Consecutive `link` items whose headers, `seq` aside, are equal."""
    links = [{k: v for k, v in h.items() if k != "seq"} for h in headers if h.get("path") == "link"]
    return sum(1 for a, b in zip(links, links[1:]) if a == b)


def pct(xs, q):
    xs = sorted(xs)
    return xs[min(len(xs) - 1, int(q * len(xs)))] if xs else None


def summary(frames, seconds, since=0):
    """What the gate prints of `frames`, each `(monotonic s, header, payload bytes)`, after a `hello` of `seq` `since`."""
    times = [t for t, _, _ in frames]
    def of(pred): return max_in_window([t for t, h, _ in frames if pred(h)])
    carried = [i for _, h, _ in frames for i in items(h)]
    envelopes = [h["paths"] for _, h, _ in frames if isinstance(h.get("paths"), list)]
    return {
        "frames": len(frames), "bytes": sum(n for _, _, n in frames),
        "per_minute": round(len(frames) * 60 / seconds, 1) if seconds else None,
        "max_16ms": {"all": max_in_window(times),
                     "envelope": of(lambda h: isinstance(h.get("paths"), list)),
                     "failed": of(lambda h: h.get("type") == "failed" and h.get("path") != "link"),
                     "link": of(lambda h: h.get("path") == "link" and "record" in h),
                     "lagged": of(lambda h: h.get("type") == "lagged")},
        "histogram": dict(collections.Counter(key(i) for i in carried).most_common()),
        "identical_links": identical_links(carried),
        "duplicate_paths": sum(1 for paths in envelopes if len({p.get("path") for p in paths}) < len(paths)),
        "carried": dict(collections.Counter(i["node"] for i in carried if "value" in i)),
        "seq_falls": seq_falls([since] + [h["seq"] for _, h, _ in frames if "seq" in h]),
    }


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("port", type=int)
    ap.add_argument("--seconds", type=float, default=60)
    ap.add_argument("--verbs", action="store_true")
    ap.add_argument("--out")
    args = ap.parse_args()
    state_dir = os.environ.get("TAJI_STATE_DIR") or sys.exit("FAIL · export the TAJI_STATE_DIR Taji launched with")
    base = f"http://127.0.0.1:{args.port}"

    def token():
        try:
            with open(os.path.join(state_dir, "wire-token")) as f: return f.read().strip()
        except OSError:
            sys.exit(f"FAIL · no wire-token in {state_dir}: export the TAJI_STATE_DIR Taji launched with")

    def call(method, path, body=None):
        data = None if body is None else json.dumps(body).encode()
        headers = {"x-taji-token": token(), **({"content-type": "application/json"} if data else {})}
        req = urllib.request.Request(base + path, data=data, method=method, headers=headers)
        try:
            with urllib.request.urlopen(req, timeout=20) as r: return r.status, r.read()
        except urllib.error.HTTPError as e: return e.code, e.read()
        except (urllib.error.URLError, OSError) as e: sys.exit(f"FAIL · {method} {path}: no Taji answers {base} ({e})")

    def j(raw):
        try: return json.loads(raw)
        except Exception: return None

    sizes = {}
    for path in ("/read/link", "/read/ui"):
        st, raw = call("GET", path)
        if st != 200:  # a refusal's body is not the node's: a release kernel signed out answers 403 `signed_out`
            sizes[path[1:]] = None
            print(f"ws_gate size {path[1:]} not measured: status {st} {raw[:80].decode(errors='replace')}")
            continue
        sizes[path[1:]] = len(raw)
        print(f"ws_gate size {path[1:]} {len(raw)} bytes {'under' if len(raw) <= NODE_LIMIT else 'OVER'} 8 KB")

    fails = 0
    frames, verbs = [], collections.defaultdict(lambda: {"reply_ms": [], "frame_ms": [], "missed": 0})
    sock, hello = wslive._dial(args.port, token(), "/ws/live")
    def listen():
        try:
            for header, n in wslive.sized(sock, float("inf")):
                frames.append((time.monotonic(), header, n))
        except OSError: pass  # the window's end closes the socket under this read
    threading.Thread(target=listen, daemon=True).start()

    def timed(name, path, body, heard):
        """POST `path`, then wait up to 2 s for the first frame carrying an item `heard` takes; the reply's answer."""
        k, t0 = len(frames), time.monotonic()
        st, raw = call("POST", path, body)
        verbs[name]["reply_ms"].append((time.monotonic() - t0) * 1000)
        if st != 200:
            nonlocal fails
            fails += 1
            print(f"ws_gate FAIL · {name} {st} {raw[:160]!r}")
            return st, j(raw)
        end = time.monotonic() + 2
        while time.monotonic() < end:
            hit = next((t for t, h, _ in frames[k:] if any(heard(i) for i in items(h))), None)
            if hit is not None:
                verbs[name]["frame_ms"].append((hit - t0) * 1000); break
            time.sleep(0.001)
        else:
            verbs[name]["missed"] += 1
        return st, j(raw)

    def exercise():
        st, raw = call("GET", "/read/ui/settings")
        prior, restore = (j(raw) or {}).get(PROBE) if st == 200 else None, st == 200  # unread, nothing to set back
        made = None
        try:
            for i in range(ROUNDS):
                st, _ = timed("ui/settings/set", "/verb/ui/settings/set", {"key": PROBE, "value": i},
                              lambda h: h.get("type") == "changed" and h.get("path") == "ui/settings")
                if st != 200: return  # a refused verb (a signed-out release kernel: 403) refuses the rest
            desk = (j(call("GET", "/")[1]) or {}).get("active")
            if not desk:
                st, made = timed("desks/new", "/verb/desks/new", {"name": "ws_gate"},
                                 lambda h: h.get("type") == "changed" and h.get("path") == "ui/active")
                desk = made = (made or {}).get("desk") if st == 200 else None
            if not desk: return
            st, raw = call("GET", f"/read/desk/{desk}/layout")
            chart = chart_of(desk, j(raw) if st == 200 else None)
            on_chart = lambda h: h.get("type") == "changed" and str(h.get("path", "")).startswith(chart)
            for i in range(ROUNDS):
                st, body = timed("add_annotation", f"/verb/{chart}/add_annotation",
                                 {"primitive": {"kind": "horizontal", "payload": {"anchor": {"kind": "price_only", "price": 100 + i}}},
                                  "style": {"color": "#3b82f6", "opacity": 0.8, "width": "medium", "line_style": "solid"},
                                  "scope": {"kind": "desk"}, "label": "ws_gate"}, on_chart)
                node = (body or {}).get("node") if st == 200 else None
                if node: timed("delete_object", f"/verb/{chart}/delete_object", {"id": node.rsplit("/", 1)[-1]}, on_chart)
        finally:
            if restore:
                st, _ = call("POST", "/verb/ui/settings/set", {"key": PROBE, "value": prior})
                print(f"ws_gate restored ui/settings {PROBE} to {json.dumps(prior)} (status {st})")
            else:
                print(f"ws_gate left ui/settings {PROBE} alone: its read answered {st}")
            if made:
                st, _ = call("POST", f"/verb/desk/{made}/delete")
                print(f"ws_gate deleted the Desk it made {made} (status {st})")

    def measure():
        t0 = time.monotonic()
        if args.verbs: exercise()
        time.sleep(max(0.0, args.seconds - (time.monotonic() - t0)))
        return time.monotonic() - t0

    mode = os.environ.get("CONTEND") or ""
    seconds = contend.with_hog(mode, measure)
    sock.close()
    got = list(frames)
    s = summary(got, seconds, hello.get("seq", 0))
    last = max([h["seq"] for _, h, _ in got if "seq" in h] + [hello.get("seq", 0)])
    if args.verbs:  # a change while no socket is open, which the reconnect's `paths` must name
        st, raw = call("GET", "/read/ui/settings")
        if st == 200: call("POST", "/verb/ui/settings/set", {"key": PROBE, "value": (j(raw) or {}).get(PROBE)})
    again, resumed = wslive._dial(args.port, token(), "/ws/live", since=last)
    again.close()
    reconnect = {"since": last, "seq": resumed.get("seq"), "resync": bool(resumed.get("resync")),
                 "paths": len(resumed.get("paths") or []), "names": (resumed.get("paths") or [])[:8]}
    print(f"ws_gate window {seconds:.1f}s frames {s['frames']} bytes {s['bytes']} per_minute {s['per_minute']}")
    m = s["max_16ms"]
    print(f"ws_gate max frames in 16 ms: all {m['all']} envelope {m['envelope']} failed {m['failed']} link {m['link']} lagged {m['lagged']}")
    for k, n in s["histogram"].items(): print(f"ws_gate paths {n} {k}")
    print(f"ws_gate identical consecutive link frames {s['identical_links']}")
    print(f"ws_gate envelopes naming a path twice {s['duplicate_paths']}")
    print(f"ws_gate carried values {json.dumps(s['carried'])}")
    print(f"ws_gate seq falls {len(s['seq_falls'])} {s['seq_falls'][:5]}")
    fails += reconnect["resync"]
    print(f"ws_gate {'FAIL' if reconnect['resync'] else 'PASS'} · reconnect since {reconnect['since']} hello seq {reconnect['seq']} "
          f"paths {reconnect['paths']} {json.dumps(reconnect['names'])} resync {reconnect['resync']}")
    counts = window_counts([t for t, _, _ in got])
    budgets = [{"name": "ws/live frames in 16 ms", "p50": pct(counts, .5), "p99": pct(counts, .99), "max": m["all"], "n": s["frames"]}]
    for name, v in verbs.items():
        r, f = v["reply_ms"], v["frame_ms"]
        def ms(x): return "none" if x is None else f"{x:.2f}"
        print(f"ws_gate verb {name} n {len(r)} reply p50 {ms(pct(r, .5))} p99 {ms(pct(r, .99))} ms · "
              f"first frame p50 {ms(pct(f, .5))} p99 {ms(pct(f, .99))} max {ms(max(f) if f else None)} ms · no frame {v['missed']}")
        budgets.append({"name": f"verb {name} reply ms", "p50": pct(r, .5), "p99": pct(r, .99), "max": max(r) if r else None, "n": len(r)})
        budgets.append({"name": f"verb {name} first frame ms", "p50": pct(f, .5), "p99": pct(f, .99), "max": max(f) if f else None, "n": len(f)})
    if args.out:
        out = {"gate": "ws_gate", "date": datetime.date.today().isoformat(), "build": os.environ.get("GATE_BUILD", "unknown"),
               "mode": "contend" if mode not in ("", "0") else "idle", "contend": mode or None, "port": args.port,
               "seconds": round(seconds, 3), "budgets": budgets, "sizes": sizes, "reconnect": reconnect, **s}
        os.makedirs(os.path.dirname(os.path.abspath(args.out)), exist_ok=True)
        with open(args.out, "w") as fh: json.dump(out, fh, indent=1)
        print(f"ws_gate wrote {args.out}")
    return fails


if __name__ == "__main__":
    sys.exit(main())
