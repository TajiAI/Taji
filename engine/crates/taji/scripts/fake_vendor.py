#!/usr/bin/env python3
"""A keyed loopback vendor for the gates, standard library only: `fake_vendor.py <key> <dir>` listens on
`127.0.0.1:0`, writes its port to `<dir>/vendor.port` and appends events to `<dir>/vendor.log` (never the key):
`socket open`, `socket closed`, `stream open`, `stream closed`. A wrong or missing key is a 401, or a socket's close 1008.

  GET /v1/check            header x-api-key: 200 `{}`
  GET /v1/rows?apikey=     JSON rows with a content-length
  GET /v1/stream           header x-api-key: chunked, no content-length, never ends; the first line is `{"hello":"<key>"}`
                           in two flushed halves 0.2 s apart, then a tick line every 0.2 s
  GET /v1/socket?token=    a websocket: the first text message must be `{"action":"auth","key":"<key>"}`, answered
                           `{"authed":true,"key":"<key>"}`, then a tick message every 0.2 s
"""
import base64, hashlib, http.server, json, struct, sys, threading, time, urllib.parse

KEY, DIR = sys.argv[1], sys.argv[2]
TICK = 0.2
ROWS = [{"ts_utc": 1704153600 + 86400 * i, "price": f"{100 + i}.25"} for i in range(10)]
_log = threading.Lock()


def log(event):
    with _log, open(f"{DIR}/vendor.log", "a") as f:
        f.write(f"{time.strftime('%H:%M:%S')} {event}\n")


def tick(n):
    return {"tick": n, "ts_utc": int(time.time()), "price": f"{100 + n % 50}.25"}


def exact(sock, n):
    out = b""
    while len(out) < n:
        chunk = sock.recv(n - len(out))
        if not chunk:
            raise OSError("closed")
        out += chunk
    return out


def recv(sock):
    head = exact(sock, 2)
    n = head[1] & 0x7F
    if n == 126:
        n = struct.unpack("!H", exact(sock, 2))[0]
    elif n == 127:
        n = struct.unpack("!Q", exact(sock, 8))[0]
    mask = exact(sock, 4) if head[1] & 0x80 else bytes(4)
    return head[0] & 0x0F, bytes(b ^ mask[i % 4] for i, b in enumerate(exact(sock, n)))


def send(sock, op, data):
    n = len(data)
    size = bytes([n]) if n < 126 else bytes([126]) + struct.pack("!H", n)
    sock.sendall(bytes([0x80 | op]) + size + data)


class Handler(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *args):
        pass

    def answer(self, status, body):
        data = json.dumps(body).encode()
        self.send_response(status)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        url = urllib.parse.urlsplit(self.path)
        query = dict(urllib.parse.parse_qsl(url.query))
        header_ok = self.headers.get("x-api-key") == KEY
        if url.path == "/v1/check":
            return self.answer(200, {}) if header_ok else self.answer(401, {"message": "a valid x-api-key is required"})
        if url.path == "/v1/rows":
            return self.answer(200, ROWS) if query.get("apikey") == KEY else self.answer(401, {"message": "a valid apikey is required"})
        if url.path == "/v1/stream":
            return self.stream() if header_ok else self.answer(401, {"message": "a valid x-api-key is required"})
        if url.path == "/v1/socket":
            return self.socket() if query.get("token") == KEY else self.answer(401, {"message": "a valid token is required"})
        self.answer(404, {"message": "no such path"})

    def chunk(self, data):
        self.wfile.write(f"{len(data):x}\r\n".encode() + data + b"\r\n")
        self.wfile.flush()

    def stream(self):
        self.send_response(200)
        self.send_header("content-type", "application/x-ndjson")
        self.send_header("transfer-encoding", "chunked")
        self.end_headers()
        self.close_connection = True
        log("stream open")
        half = len(KEY) // 2
        try:
            self.chunk(('{"hello":"' + KEY[:half]).encode())
            time.sleep(TICK)
            self.chunk((KEY[half:] + '"}\n').encode())
            n = 0
            while True:
                time.sleep(TICK)
                n += 1
                self.chunk(json.dumps(tick(n)).encode() + b"\n")
        except OSError:
            log("stream closed")

    def socket(self):
        accept = base64.b64encode(hashlib.sha1((self.headers.get("sec-websocket-key", "") + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode()).digest()).decode()
        self.send_response(101)
        self.send_header("upgrade", "websocket")
        self.send_header("connection", "Upgrade")
        self.send_header("sec-websocket-accept", accept)
        self.end_headers()
        self.close_connection = True
        sock, opened = self.connection, False
        try:
            sock.settimeout(10)
            op, payload = recv(sock)
            try:
                auth = json.loads(payload)
            except ValueError:
                auth = {}
            if op != 1 or auth.get("action") != "auth" or auth.get("key") != KEY:
                return send(sock, 8, struct.pack("!H", 1008))
            sock.settimeout(None)
            log("socket open")
            opened = True
            send(sock, 1, json.dumps({"authed": True, "key": KEY}).encode())
            n = 0
            while True:
                time.sleep(TICK)
                n += 1
                send(sock, 1, json.dumps(tick(n)).encode())
        except OSError:
            if opened:
                log("socket closed")


if __name__ == "__main__":
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    server.daemon_threads = True
    with open(f"{DIR}/vendor.port", "w") as f:
        f.write(str(server.server_address[1]))
    server.serve_forever()
