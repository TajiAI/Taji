#!/usr/bin/env python3
"""remote_walk.py's judging against a local stand-in for the public door, no network: `python3 remote_walk_test.py`."""
import http.client
import http.server
import os
import struct
import sys
import threading
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import remote_walk as rw

ROWS = [{"method": "GET", "route": "/read/remote"}, {"method": "GET", "route": "/read/desks/<id>"},
        {"method": "POST", "route": "/verb/orders/place"}, {"method": "GET", "route": "/app/"},
        {"method": "GET", "route": "/ws/events"}, {"method": "POST", "route": "/verb/remote/pair"}]


class Door(http.server.BaseHTTPRequestHandler):
    """What the sidecar and kernel answer, `leak` paths aside."""
    leak = ()
    logo = True
    pages = (b"<html>", b"{}")

    def log_message(self, *a): pass

    def reply(self, status, body=b"", **headers):
        self.send_response(status)
        for k, v in headers.items(): self.send_header(k.replace("_", "-"), v)
        self.send_header("content-length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def handle_any(self):
        tokens = self.headers.get_all("x-taji-token") or []
        n = int(self.headers.get("content-length") or 0)
        self.rfile.read(n)
        p, post = self.path, self.command == "POST"
        if len(tokens) > 1: return self.reply(400)
        if tokens: return self.reply(401, b'{"error":"token"}')
        if p in self.leak: return self.reply(200, b"secret")
        if p == "/" and not post: return self.reply(302, location="/app/")
        if not post and p in rw.PAGES: return self.reply(200, b"<html>")
        if not post and p == rw.LOGO and self.logo: return self.reply(200, b"\x89PNG", content_type="image/png")
        if post and p == "/verb/remote/challenge": return self.reply(200, b'{"id":"1","publicKey":{"allowCredentials":[]}}')
        if post and p in rw.POSTS: return self.reply(404, b'"no_code"')
        self.reply(404)

    do_GET = do_POST = handle_any


def serve(**attrs):
    handler = type("D", (Door,), attrs)
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server


def stop(server):
    server.shutdown()
    server.server_close()


def walk_against(server):
    fetch = rw.fetcher(lambda: http.client.HTTPConnection("127.0.0.1", server.server_port, timeout=5))
    out = []
    return rw.walk(fetch, ROWS, say=out.append), out


class Judging(unittest.TestCase):
    def test_a_door_that_answers_as_spec_i_says_passes_every_check(self):
        server = serve()
        self.addCleanup(stop, server)
        fails, out = walk_against(server)
        self.assertEqual(fails, [], "\n".join(out))
        self.assertEqual(sum(l.startswith("PASS") for l in out), 11, "\n".join(out))

    def test_a_leaked_path_fails_the_hidden_sweeps_by_name(self):
        server = serve(leak=("/.env", "/read/desks/x"))
        self.addCleanup(stop, server)
        fails, out = walk_against(server)
        self.assertEqual(len(fails), 2, "\n".join(out))
        self.assertTrue(any("GET /.env -> 200" in l for l in out) and any("GET /read/desks/x -> 200" in l for l in out))

    def test_a_logo_the_sidecar_refuses_fails(self):
        server = serve(logo=False)
        self.addCleanup(stop, server)
        fails, out = walk_against(server)
        self.assertEqual(len(fails), 1, "\n".join(out))
        self.assertTrue(fails[0].startswith(f"GET {rw.LOGO}"), fails)

    def test_status_and_body_judging_per_kind(self):
        self.assertTrue(rw.hidden(404, b"") and not rw.hidden(404, b"x") and not rw.hidden(200, b""))
        self.assertTrue(rw.unauthorized(401, b"") and not rw.unauthorized(404, b""))
        self.assertTrue(rw.refused(404, b'"no_code"') and rw.refused(401, b"x"))
        self.assertFalse(rw.refused(200, b"x") or rw.refused(429, b"x") or rw.refused(404, b"") or rw.refused(502, b"x"))
        self.assertTrue(rw.judge_challenge(200, b'{"publicKey":{"allowCredentials":[]}}'))
        self.assertFalse(rw.judge_challenge(200, b'{"publicKey":{"allowCredentials":[{"id":"a"}]}}'))
        self.assertFalse(rw.judge_challenge(404, b"") or rw.judge_challenge(200, b"nope"))

    def test_the_catalog_binds_placeholders_and_the_sidecars_own_gets_leave_the_sweep(self):
        self.assertEqual(rw.paths([{"method": "GET", "route": "/read/desks/<id>/<name>"}]),
                         [("GET", "/read/desks/x/x")])
        self.assertTrue(all(map(rw.tokenless_get, ("/", "/app/pair", "/app/assets/a.js", "/app/icon-192.png"))))
        self.assertFalse(any(map(rw.tokenless_get, ("/app/sounds/x", "/app/assets/", "/read/remote"))))


class Dns(unittest.TestCase):
    def test_an_a_record_is_read_past_a_compressed_name_and_a_cname(self):
        q = b"\x05taji0\x02ts\x03net\x00"
        head = struct.pack(">HHHHHH", 7, 0x8180, 1, 2, 0, 0)
        cname = b"\xc0\x0c" + struct.pack(">HHIH", 5, 1, 60, 2) + b"\xc0\x0c"
        a = b"\xc0\x0c" + struct.pack(">HHIH", 1, 1, 60, 4) + bytes([203, 0, 113, 9])
        self.assertEqual(rw.a_records(head + q + struct.pack(">HH", 1, 1) + cname + a, 7), ["203.0.113.9"])
        self.assertEqual(rw.a_records(head + q + struct.pack(">HH", 1, 1) + a, 8), [])


class Fake:
    """A clock that only `sleep` moves."""
    def __init__(self): self.t = 0.0
    def clock(self): return self.t
    def sleep(self, s): self.t += s


def remote(devices=(), state="on", host="h.ts.net", error=None):
    return {"state": state, "host": host, "error": error, "devices": list(devices)}


def dev(id, seen="2026-11-23T10:00:00Z", name="iPhone"):
    return {"id": id, "name": name, "paired_utc": "2026-11-22T10:00:00Z", "seen_utc": seen, "synced": False}


class Waiting(unittest.TestCase):
    def test_link_waits_for_on_with_a_host_and_names_the_last_state_at_the_limit(self):
        f = Fake()
        seq = iter([remote(state="linking"), remote(state="linking"), remote()])
        got, took, _ = rw.wait_on(lambda: next(seq), f.clock, f.sleep, 900, rw.ready)
        self.assertTrue(got)
        self.assertEqual(took, 2)
        f = Fake()
        got, took, last = rw.wait_on(lambda: remote(state="linking", host=None, error="denied"), f.clock, f.sleep, 900, rw.ready)
        self.assertIsNone(got)
        self.assertEqual((took, last["state"], last["error"]), (900, "linking", "denied"))

    def test_pair_finds_the_one_new_id_among_existing_ones_and_fails_at_the_limit(self):
        f = Fake()
        before = {"a", "b"}
        seq = iter([remote([dev("a"), dev("b")]), remote([dev("a"), dev("b"), dev("c")])])
        got, took, _ = rw.wait_on(lambda: next(seq), f.clock, f.sleep, 600, lambda r: rw.new_device(before, r))
        self.assertEqual((got["id"], took), ("c", 1))
        f = Fake()
        got, took, _ = rw.wait_on(lambda: remote([dev("a"), dev("b")]), f.clock, f.sleep, 600, lambda r: rw.new_device(before, r))
        self.assertEqual((got, took), (None, 600))


class Picking(unittest.TestCase):
    devices = [dev("a", "2026-11-23T09:00:00Z"), dev("b", "2026-11-23T11:00:00Z"), dev("c", "2026-11-23T10:00:00Z")]

    def test_the_latest_seen_a_named_id_and_an_unknown_one(self):
        self.assertEqual(rw.pick(self.devices, None)["id"], "b")
        self.assertEqual(rw.pick(self.devices, "c")["id"], "c")
        with self.assertRaises(ValueError): rw.pick(self.devices, "zzz")
        with self.assertRaises(ValueError): rw.pick([], None)


class Forgetting(unittest.TestCase):
    def run_forget(self, listings, answers, status=200):
        f, posted, asked = Fake(), [], []
        seq = iter(listings)
        last = [listings[-1]]

        def read():
            last[0] = next(seq, last[0])
            return last[0]

        def post(id):
            posted.append(id)
            return status

        def ask(q):
            asked.append(q)
            return next(answers)

        out = []
        fails = rw.forget(read, post, f.clock, f.sleep, ask, out.append, dev("a"))
        return fails, out, posted, asked

    def test_a_200_then_a_listing_without_the_id_and_two_yeses_pass(self):
        fails, out, posted, asked = self.run_forget([remote([dev("a")]), remote([])], iter(["", "y", "y"]))
        self.assertEqual(fails, [], "\n".join(out))
        self.assertEqual(posted, ["a"])
        self.assertEqual(sum(l.startswith("PASS") for l in out), 4, "\n".join(out))
        self.assertIn("iPhone", asked[0])

    def test_a_listing_that_keeps_the_id_past_two_seconds_fails(self):
        fails, out, _, _ = self.run_forget([remote([dev("a")])], iter(["", "y", "y"]))
        self.assertEqual(len(fails), 1, "\n".join(out))
        self.assertIn("no longer lists", fails[0])

    def test_an_n_answer_fails_its_check_and_a_non_200_fails_the_post(self):
        fails, out, _, _ = self.run_forget([remote([])], iter(["", "n", "y"]))
        self.assertEqual(len(fails), 1, "\n".join(out))
        self.assertIn("close", fails[0])
        fails, out, _, _ = self.run_forget([remote([])], iter(["", "y", "y"]), status=404)
        self.assertEqual(len(fails), 1, "\n".join(out))


if __name__ == "__main__":
    unittest.main()
