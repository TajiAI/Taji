# The vendor, stood in on loopback at the host the plugin's manifest names: `/short_interest` answers three settlement
# dates as CSV. The capture ends it with the kernel.
"$TAJI_PYTHON/python" -I - > /dev/null 2>&1 <<'PY' &
import http.server

CSV = b"settlement_date,short_interest\n2026-10-30,98213456\n2026-11-14,101554322\n2026-11-28,97611004\n"


class Vendor(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        body = CSV if self.path.split("?")[0] == "/short_interest" else b""
        self.send_response(200 if body else 404)
        self.send_header("Content-Type", "text/csv")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_):
        pass


http.server.ThreadingHTTPServer(("127.0.0.1", 47391), Vendor).serve_forever()
PY
for _ in $(seq 1 50); do
  curl -sf "127.0.0.1:47391/short_interest" | grep -q '^settlement_date' && exit 0
  sleep 0.2
done
echo "the stand-in vendor did not answer on 127.0.0.1:47391 (is the port taken?)"
exit 1
