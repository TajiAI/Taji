#!/usr/bin/env python3
"""A stdlib client of the kernel's sockets (`/ws/live`, `/ws/agent`, `/ws/market`), for the walks and gates.

`open(port, token, path, since=None)` dials, sends the auth message (with `since`, the `seq` a reconnect
resumes from) and returns once `hello` is read, so a verb posted after it is heard; `frames(sock, timeout_s)`
yields each frame's header, `changes(sock, timeout_s)` the same with a `/ws/live` `changed` envelope as one
header per path (`{"type":"changed","seq","path",…}`), `sized(sock, timeout_s)` each `(header, payload bytes)`,
the bytes the whole frame's payload, header length, JSON and Arrow tail; `tails(sock, timeout_s)` each `(header, Arrow tail)`;
`live_bars(port, token, item, timeframe, seconds, session)` streams one `kind:text` item's bars in `session` off `/ws/market`;
`settled(port, token)` waits out the rows an unlock left `connecting` (`Unsettled` at its deadline); `linked(port, token, verdict)`
the rows a link's 200 names, read once none connects (as they stand at the deadline).
CLI: `python3 wslive.py <port> <token>` prints `/ws/live`'s headers, `hello` first, one compact
JSON line each (`changes`', one a path), until the kernel closes or the process is killed.
"""
import base64, itertools, json, math, os, socket, struct, sys, time, urllib.request


def _exact(sock, n):
    out = b""
    while len(out) < n:
        chunk = sock.recv(n - len(out))
        if not chunk: raise EOFError
        out += chunk
    return out


def send(sock, text, opcode=1):
    """One masked client frame: text by default."""
    payload = text.encode() if isinstance(text, str) else text
    mask, n = os.urandom(4), len(payload)
    head = bytes([0x80 | opcode])
    if n < 126: head += bytes([0x80 | n])
    elif n < 1 << 16: head += bytes([0x80 | 126]) + struct.pack(">H", n)
    else: head += bytes([0x80 | 127]) + struct.pack(">Q", n)
    sock.sendall(head + mask + bytes(b ^ mask[i % 4] for i, b in enumerate(payload)))


def frames(sock, timeout_s):
    """Each binary frame's header until the socket closes or `timeout_s` runs out; pings are answered.
    A frame is read whole, so a caller may stop and call again without losing one."""
    for header, _ in sized(sock, timeout_s): yield header


def changes(sock, timeout_s):
    """`frames`, each `changed` envelope's paths one header each, in its order, carrying its `seq`."""
    for header in frames(sock, timeout_s):
        if header.get("type") == "changed" and isinstance(header.get("paths"), list):
            for path in header["paths"]:
                yield {"type": "changed", "seq": header.get("seq"), **path}
        else:
            yield header


def sized(sock, timeout_s):
    """`frames`, each header with its payload's byte count (the u32, the JSON and any Arrow tail)."""
    for header, payload, _ in _binary(sock, timeout_s): yield header, len(payload)


def tails(sock, timeout_s):
    """`frames`, each header with its Arrow tail's bytes (empty when it has none)."""
    for header, payload, length in _binary(sock, timeout_s): yield header, payload[4 + length:]


def _binary(sock, timeout_s):
    """Each binary frame as `(header, payload, header length)` until the socket closes or `timeout_s` runs out."""
    deadline = time.time() + timeout_s
    while True:
        left = deadline - time.time()
        if left <= 0: return
        sock.settimeout(None if math.isinf(left) else left)
        try:
            first = sock.recv(1)
        except socket.timeout:
            return
        if not first: return
        sock.settimeout(10)
        try:
            n = _exact(sock, 1)[0] & 0x7F
            if n == 126: n = struct.unpack(">H", _exact(sock, 2))[0]
            elif n == 127: n = struct.unpack(">Q", _exact(sock, 8))[0]
            payload = _exact(sock, n)
        except (EOFError, OSError):
            return
        opcode = first[0] & 0x0F
        if opcode == 8: return
        if opcode == 9: send(sock, payload, 10)
        if opcode == 2:
            length = struct.unpack("<I", payload[:4])[0]
            yield json.loads(payload[4:4 + length]), payload, length


def _dial(port, token, path, since=None):
    sock = socket.create_connection(("127.0.0.1", port), timeout=10)
    key = base64.b64encode(os.urandom(16)).decode()
    sock.sendall((f"GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\n"
                  f"Connection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n").encode())
    # A byte at a time: the first frame may follow the head in one segment.
    head = b""
    while not head.endswith(b"\r\n\r\n"):
        head += _exact(sock, 1)
    status = head.split(b"\r\n")[0].decode()
    if not status.startswith("HTTP/1.1 101"):
        raise ConnectionError(f"{path}: {status}")
    auth = {"type": "auth", "token": token}
    if since is not None: auth["since"] = since
    send(sock, json.dumps(auth))
    hello = next(frames(sock, 10), None)
    if not hello or hello.get("type") != "hello":
        raise ConnectionError(f"{path}: no hello ({hello})")
    return sock, hello


def open(port, token, path="/ws/live", since=None):
    return _dial(port, token, path, since)[0]


def live_bars(port, token, item, timeframe, seconds, session):
    """`/ws/market`'s `stream` of the item in `session` (an equity's is required, another class's ignored) for
    `seconds`: each live `rows` header (its Arrow is not read, so a forming row is not told from a closed one)
    with its second since the ask."""
    sock = open(port, token, "/ws/market")
    send(sock, json.dumps({"type": "stream", "id": "w", "product": "bars", "symbols": [item], "timeframe": timeframe,
                           "session": session}))
    start = time.time()
    try:
        return [(time.time() - start, header) for header in frames(sock, seconds)
                if header.get("type") == "rows" and header.get("history") is False]
    finally:
        sock.close()


class Unsettled(TimeoutError):
    """Rows still `connecting` at `settled`'s deadline: told from a socket timeout, which is a `TimeoutError` too."""


def _link(port, token):
    req = urllib.request.Request(f"http://127.0.0.1:{port}/read/link", headers={"x-taji-token": token})
    with urllib.request.urlopen(req, timeout=10) as r:
        return json.loads(r.read())


def settled(port, token, deadline_s=60):
    """`GET /read/link` once no `link.accounts` row reads `connecting`: an unlock or a mint answers before
    the boot it started binds the rows. Raises `Unsettled` naming the rows still connecting at the deadline."""
    end = time.time() + deadline_s
    while True:
        link = _link(port, token)
        connecting = [row.get("id") for row in link.get("accounts") or [] if row.get("state") == "connecting"]
        if not connecting: return link
        if time.time() > end: raise Unsettled(f"still connecting after {deadline_s}s: {', '.join(connecting)}")
        time.sleep(0.25)


def linked(port, token, verdict, deadline_s=60):
    """The rows a link's 200 names, read off `link.accounts` once none reads `connecting`: the 200
    names them as the node did then (`connecting` while the boot it started binds them). At the
    deadline, the rows as they then read, so a caller's bound check fails naming them."""
    ids = {row.get("id") for row in (verdict.get("accounts") or [] if isinstance(verdict, dict) else [])}
    if not ids: return []
    try:
        link = settled(port, token, deadline_s)
    except Unsettled:
        link = _link(port, token)
    return [row for row in link.get("accounts") or [] if row.get("id") in ids]


if __name__ == "__main__":
    sock, hello = _dial(int(sys.argv[1]), sys.argv[2], "/ws/live")
    for header in itertools.chain([hello], changes(sock, math.inf)):
        print(json.dumps(header, separators=(",", ":")), flush=True)
