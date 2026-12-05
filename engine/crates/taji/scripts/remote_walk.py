#!/usr/bin/env python3
"""The Remote Control walk: what the public address answers with no or a wrong token (`outside`), then a link, a
pairing and a forget watched from the kernel (`link`, `pair`, `forget`).

Usage: remote_walk.py <port> outside|link|pair|forget [--device <id>].
Run on the Mac against a kernel on <port> (`FRESH=1 make dev`, Remote Control switched on in the window; env
TAJI_STATE_DIR, required, names its state dir, whose `wire-token` is the local token); every step but `link` needs Remote Control
`on`. Best run with the Mac off the tailnet
(its Tailscale client quit), so the requests come in through Funnel as a stranger's do. The kernel is the operator's;
this script never boots one. One PASS/FAIL line per check; the exit code is the FAIL count (1 as well when nothing was
sent: no kernel or token, not `on` with a host, a host that does not resolve, no device to forget; 2 for bad usage or no TAJI_STATE_DIR).

  outside  reads `GET /read/remote` locally for `host`, resolves it through 1.1.1.1 with a raw UDP DNS query (so
           the Mac's own MagicDNS never answers) and asks `https://<host>`, certificate verified:
           every route of the local `GET /read/routes` with no token: 404, empty body; `GET /` is 302 to `/app/`;
           the tokenless pages answer, a symbol's logo reaches the kernel, the pair and token posts refuse an empty ask
           (never a 200 with no code live), and `remote/challenge` answers 200 with `allowCredentials` empty; every
           route with a junk token: 401; the scanners' paths and path tricks: 404, empty; two tokens: 400; a junk token
           named in `Connection`: 401.

  link     reads `GET /read/remote`; until it is `on` with a host, asks for Remote Control to be turned on in the window
           and polls each second up to 15 minutes, printing each change of state or error. Checks: reached `on`; the
           host resolves through 1.1.1.1; `GET https://<host>/app/pair` answers 200, certificate verified.
  pair     needs `on`. Records the devices listed, asks for Pair a phone in the window, polls each second up to 10
           minutes for a new device. Checks: one appeared; it has a name and a `paired_utc`.
  forget   needs `on` and a device (`--device <id>`, else the latest `seen_utc`). With the phone's Taji on screen,
           posts `remote/forget`. Checks: 200; the id leaves `/read/remote` within 2 s; then the human answers whether
           the phone's Taji closed within a second and whether Unlock there refuses.
"""
import http.client, json, os, random, re, socket, ssl, struct, sys, time, urllib.error, urllib.request
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))  # walklog
import walklog

DNS = "1.1.1.1"
JUNK = "x" * 43
PAGES = ("/app/pair", "/app/", "/app/manifest.webmanifest", "/app/sw.js", "/app/offline.html")
POSTS = ("/verb/remote/pair/options", "/verb/remote/pair", "/verb/remote/challenge", "/app/token")
PROBES = ("/.env", "/.git/HEAD", "/app/../read/remote", "/app/%2e%2e/read/remote", "//read/remote",
          "/app/sounds/x", "/app/logo/stocks/aapl", "/app/logo/stocks/%2e%2e")
LOGO = "/app/logo/stocks/AAPL"


def resolve(host):
    """The A records of `host` from 1.1.1.1:53, by one UDP query."""
    qid = random.randrange(1 << 16)
    name = b"".join(bytes([len(p)]) + p.encode() for p in host.split(".")) + b"\0"
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
        s.settimeout(5)
        s.sendto(struct.pack(">HHHHHH", qid, 0x0100, 1, 0, 0, 0) + name + struct.pack(">HH", 1, 1), (DNS, 53))
        return a_records(s.recv(4096), qid)


def a_records(packet, qid):
    got, flags, qd, an = struct.unpack(">HHHH", packet[:8])
    if got != qid or flags & 0xF: return []
    i = 12

    def skip(i):
        while True:
            n = packet[i]
            if n & 0xC0 == 0xC0: return i + 2
            if n == 0: return i + 1
            i += 1 + n

    for _ in range(qd): i = skip(i) + 4
    ips = []
    for _ in range(an):
        i = skip(i)
        kind, _, _, size = struct.unpack(">HHIH", packet[i:i + 10])
        i += 10
        if kind == 1 and size == 4: ips.append(socket.inet_ntoa(packet[i:i + 4]))
        i += size
    return ips


class Tls(http.client.HTTPSConnection):
    """`https://<host>` connected to `ip`, the certificate checked for the name."""
    def __init__(self, host, ip):
        super().__init__(host, timeout=30, context=ssl.create_default_context())
        self.ip = ip

    def connect(self):
        self.sock = self._context.wrap_socket(socket.create_connection((self.ip, 443), 30), server_hostname=self.host)


def fetcher(connect):
    """`fetch(method, path, headers=(), body=None)` -> (status, headers, body), one connection each, nothing followed."""
    def fetch(method, path, headers=(), body=None):
        c = connect()
        try:
            c.putrequest(method, path, skip_accept_encoding=True)
            for k, v in headers: c.putheader(k, v)
            if body is not None: c.putheader("content-length", str(len(body)))
            c.endheaders(body)
            r = c.getresponse()
            return r.status, r, r.read(65536)
        finally:
            c.close()
    return fetch


def paths(rows):
    """Every (method, concrete path) of the catalog's rows, `<x>` bound to `x`."""
    return sorted({(r["method"], re.sub(r"<[^>]*>|\{[^}]*\}", "x", r["route"])) for r in rows})


def tokenless_get(p):
    """The sidecar's own tokenless GETs, which the kernel answers: not the 404 sweep's."""
    return p == "/" or p in PAGES or p.startswith("/app/assets/") and len(p) > 12 or bool(re.fullmatch(r"/app/icon-[^/]*\.png", p))


def hidden(status, body): return status == 404 and body == b""
def unauthorized(status, body): return status == 401
def refused(status, body): return 400 <= status < 500 and status != 429 and body != b""


def judge_challenge(status, body):
    try: return status == 200 and json.loads(body)["publicKey"].get("allowCredentials", []) == []
    except Exception: return False


def checker(say):
    """`check(name, bad)` says one PASS/FAIL line (`bad` the reasons, empty = pass); also the list of failed names."""
    fails = []

    def check(name, bad):
        say(f"{'FAIL' if bad else 'PASS'} · {name}" + "".join(f"\n        {b}" for b in bad[:10]))
        if bad: fails.append(name)
    return check, fails


def walk(fetch, rows, say=print):
    """Every check against `fetch`; returns the failed ones' names."""
    check, fails = checker(say)

    def sweep(name, wanted, judge, headers=(), cases=None):
        bad = []
        for method, p in cases:
            status, _, body = fetch(method, p, headers, b"{}" if method == "POST" else None)
            if not judge(status, body): bad.append(f"{method} {p} -> {status} {body[:60]!r}")
        check(f"{name} ({len(cases)}): {wanted}", bad)

    routes = paths(rows)
    open_posts = [("POST", p) for p in POSTS]
    junk = [("x-taji-token", JUNK)]
    sweep("every route, no token", "404, empty",
          hidden, cases=[(m, p) for m, p in routes if not (m == "GET" and tokenless_get(p)) and (m, p) not in open_posts])
    sweep("every route, junk token", "401", unauthorized, junk,
          sorted(set(routes) | {("GET", "/"), *(("GET", p) for p in PAGES), *open_posts}))

    status, r, body = fetch("GET", "/")
    check("GET /, no token: 302 to /app/",
          [] if status == 302 and r.getheader("location") == "/app/" else [f"-> {status} {r.getheader('location')}"])
    bad = []
    for p in PAGES:
        status, _, body = fetch("GET", p)
        if status != 200 or not body: bad.append(f"GET {p} -> {status} {len(body)} bytes")
    check(f"the tokenless pages ({len(PAGES)}), no token: 200, not empty", bad)
    status, r, body = fetch("GET", LOGO)
    check(f"GET {LOGO}, no token: the kernel's answer (a PNG, or its 404 with a reason), not the sidecar's empty 404",
          [] if status == 200 and r.getheader("content-type") == "image/png" or status == 404 and body else [f"-> {status} {body[:60]!r}"])

    bad = []
    for p in POSTS[:2] + POSTS[3:]:
        status, _, body = fetch("POST", p, (("content-type", "application/json"),), b"{}")
        if not refused(status, body): bad.append(f"POST {p} -> {status} {body[:60]!r}")
    check("the tokenless posts refuse an empty ask (pair, pair/options, /app/token), no code live: 4xx with a reason", bad)
    status, _, body = fetch("POST", POSTS[2], (("content-type", "application/json"),), b"{}")
    check("POST /verb/remote/challenge, no token: 200, allowCredentials empty",
          [] if judge_challenge(status, body) else [f"-> {status} {body[:60]!r}"])

    sweep("the scanners' and path tricks' paths, no token", "404, empty", hidden, cases=[("GET", p) for p in PROBES])
    sweep("the scanners' and path tricks' paths, junk token", "401", unauthorized, junk, [("GET", p) for p in PROBES])

    status, _, body = fetch("GET", "/read/remote", (("x-taji-token", JUNK), ("x-taji-token", JUNK)))
    check("two x-taji-token headers: 400", [] if status == 400 else [f"-> {status}"])
    status, _, body = fetch("GET", "/read/remote", (("x-taji-token", JUNK), ("Connection", "x-taji-token")))
    check("a junk token named in Connection: 401", [] if status == 401 else [f"-> {status}"])
    return fails


def ready(remote): return remote.get("state") == "on" and bool(remote.get("host"))


def wait_on(read, clock, sleep, limit, found, every=1):
    """Polls `read()` every `every` seconds until `found(remote)` is truthy: (that, seconds, last remote); (None, ...) at `limit`."""
    start = clock()
    while True:
        remote = read()
        got = found(remote)
        if got or clock() - start >= limit: return got or None, clock() - start, remote
        sleep(every)


def new_device(before, remote):
    return next((d for d in remote.get("devices", []) if d["id"] not in before), None)


def pick(devices, wanted):
    """The device named `wanted`, else the latest `seen_utc`."""
    if wanted is not None:
        for d in devices:
            if d["id"] == wanted: return d
        raise ValueError(f"no device {wanted} listed ({', '.join(d['id'] for d in devices) or 'none'})")
    if not devices: raise ValueError("no device listed")
    return max(devices, key=lambda d: d.get("seen_utc") or "")


def link(remote, read, clock, sleep, say=print):
    check, fails = checker(say)
    if not ready(remote):
        say("Turn on Remote Control in Taji's window (Connections, the Vault card's second row) and follow its steps")
    seen = []

    def watched():
        r = read()
        if (r.get("state"), r.get("error")) != (seen[-1] if seen else None):
            seen.append((r.get("state"), r.get("error")))
            say(f"state {r.get('state')}" + (f", error {r['error']}" if r.get("error") else ""))
        return r

    got, took, last = wait_on(watched, clock, sleep, 900, ready)
    check("reached on with a host", [] if got else [f"after 15 minutes: state {last.get('state')}, error {last.get('error')}"])
    if not got: return fails
    say(f"on after {took:.0f} s")
    host = last["host"]
    try: ips = resolve(host)
    except OSError as e: ips, why = [], str(e)
    else: why = "no A record"
    check(f"{host} resolves through {DNS}", [] if ips else [why])
    if not ips: return fails
    try: status = fetcher(lambda: Tls(host, ips[0]))("GET", "/app/pair")[0]
    except (OSError, ssl.SSLError) as e: bad = [str(e)]
    else: bad = [] if status == 200 else [f"-> {status}"]
    check(f"GET https://{host}/app/pair: 200, certificate verified", bad)
    return fails


def pair(remote, read, clock, sleep, say=print):
    check, fails = checker(say)
    before = {d["id"] for d in remote.get("devices", [])}
    say("In Taji's window press ••• → Pair a phone, scan the QR with the phone's camera, then Pair and Face ID")
    got, took, _ = wait_on(read, clock, sleep, 600, lambda r: new_device(before, r))
    check("a new device appeared", [] if got else ["none after 10 minutes"])
    if not got: return fails
    check("it has a name and a paired_utc", [] if got.get("name") and got.get("paired_utc") else [repr(got)])
    say(f"device {got['id']} {got.get('name')!r} synced {got.get('synced')} after {took:.0f} s")
    return fails


def forget(read, post, clock, sleep, ask, say, device):
    """`post(id)` answers the status; `ask(prompt)` the human's line."""
    check, fails = checker(say)
    ask(f"Open Taji on the phone ({device['name']}) and leave it on screen, then press Enter here")
    start = clock()
    status = post(device["id"])
    say(f"POST /verb/remote/forget took {clock() - start:.2f} s")
    check("POST /verb/remote/forget: 200", [] if status == 200 else [f"-> {status}"])
    gone, _, _ = wait_on(read, clock, sleep, 2, lambda r: device["id"] not in {d["id"] for d in r.get("devices", [])}, 0.25)
    check("/read/remote no longer lists the device within 2 s", [] if gone else [f"{device['id']} still listed"])
    for q in ("Did the phone's Taji close (the page leaving for Unlock) within a second?",
              "Tap Unlock on the phone: does it refuse (this phone is not paired)?"):
        check(q, [] if ask(q + " [y/n]").strip().lower().startswith("y") else ["answered no"])
    return fails


def local(port, path, token, body=None):
    """The JSON answer of a GET, or (with `body`) the status of a POST."""
    req = urllib.request.Request(f"http://127.0.0.1:{port}{path}", headers={"x-taji-token": token},
                                 data=None if body is None else json.dumps(body).encode(),
                                 method="GET" if body is None else "POST")
    try:
        with urllib.request.urlopen(req, timeout=30) as r: return json.loads(r.read()) if body is None else r.status
    except urllib.error.HTTPError as e:
        if body is None: raise
        return e.code


STEPS = ("outside", "link", "pair", "forget")


def main(argv):
    rest = argv[3:]
    if len(argv) < 3 or argv[2] not in STEPS or rest and not (argv[2] == "forget" and len(rest) == 2 and rest[0] == "--device"):
        print(f"usage: remote_walk.py <port> {'|'.join(STEPS)} [--device <id>]"); return 2
    port, step = int(argv[1]), argv[2]
    state_dir = walklog.state_dir()
    try:
        with open(os.path.join(state_dir, "wire-token")) as f: token = f.read().strip()
        read = lambda: local(port, "/read/remote", token)
        remote = read()
        rows = local(port, "/read/routes", token)["rows"] if step == "outside" else None
    except (OSError, urllib.error.URLError, KeyError, ValueError) as e:
        print(f"no kernel to read on port {port} with {state_dir}/wire-token ({e}). Nothing was sent."); return 1
    if step == "link":
        fails = link(remote, read, time.time, time.sleep)
    elif not ready(remote):
        print(f"Remote Control is {remote.get('state')} (host {remote.get('host')}): turn it on first. Nothing was sent.")
        return 1
    elif step == "pair":
        fails = pair(remote, read, time.time, time.sleep)
    elif step == "forget":
        try: device = pick(remote.get("devices", []), rest[1] if rest else None)
        except ValueError as e:
            print(f"{e}. Nothing was sent."); return 1
        post = lambda id: local(port, "/verb/remote/forget", token, {"device": id})
        fails = forget(read, post, time.time, time.sleep, input, print, device)
    else:
        fails = outside(remote["host"], rows)
        if fails is None: return 1
    print(f"\n{'ALL PASS' if not fails else f'{len(fails)} FAIL'}")
    return len(fails)


def outside(host, rows):
    """`walk` against the public address; None when it does not resolve (nothing was sent)."""
    try: ips = resolve(host)
    except OSError as e: ips, why = [], str(e)
    else: why = "no A record"
    if not ips:
        print(f"{host} does not resolve through {DNS} ({why}). Nothing was sent."); return None
    print(f"{host} -> {ips[0]} (DNS: raw UDP query to {DNS}, not this Mac's resolver); {len(rows)} catalog rows")
    return walk(fetcher(lambda: Tls(host, ips[0])), rows)


if __name__ == "__main__":
    sys.exit(main(sys.argv))
