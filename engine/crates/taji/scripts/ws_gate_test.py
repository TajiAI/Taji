#!/usr/bin/env python3
"""ws_gate.py's counters over fake frames, and wslive.py's envelope reader: `python3 ws_gate_test.py`."""
import contextlib, io, json, os, socket, struct, sys, tempfile, unittest
from unittest import mock

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import ws_gate, wslive


def served(header):
    """One kernel frame on the wire: a binary WebSocket frame, unmasked, of `header` and no Arrow."""
    body = json.dumps(header).encode()
    payload = struct.pack("<I", len(body)) + body
    n = len(payload)
    head = bytes([0x82]) + (bytes([n]) if n < 126 else bytes([126]) + struct.pack(">H", n))
    return head + payload


class Window(unittest.TestCase):
    def test_a_burst_straddling_a_16ms_boundary_counts_whole(self):
        # 0.010 to 0.020 crosses 0.016: a fixed bucket would split the burst 3 / 2
        self.assertEqual(ws_gate.max_in_window([0.010, 0.012, 0.015, 0.017, 0.020]), 5)

    def test_frames_16ms_apart_never_share_a_window(self):
        self.assertEqual(ws_gate.max_in_window([0.0, 0.016, 0.032, 0.048]), 1)

    def test_none_is_zero_and_one_is_one(self):
        self.assertEqual(ws_gate.max_in_window([]), 0)
        self.assertEqual(ws_gate.max_in_window([5.0]), 1)

    def test_every_type_counts_apart_and_an_envelope_is_one_frame(self):
        frames = [(1.000, {"type": "changed", "seq": 2, "paths": [{"path": "ui/settings"}, {"path": "desk/d1"}]}, 70),
                  (1.004, {"type": "failed", "path": "desk/d1/chart", "err": "no", "seq": 3}, 50),
                  (1.008, {"type": "changed", "path": "link", "record": "alpaca", "seq": 4}, 60),
                  (1.010, {"type": "changed", "seq": 9, "paths": [{"path": "link", "node": "link", "value": {"rows": []}},
                                                                   {"path": "desk/d1"}, {"path": "desk/d1"}]}, 90),
                  (1.012, {"type": "lagged", "seq": 12}, 30),
                  (2.000, {"type": "changed", "seq": 11, "paths": [{"path": "ui/settings"}]}, 40)]
        s = ws_gate.summary(frames, 60, since=1)
        self.assertEqual(s["max_16ms"], {"all": 5, "envelope": 2, "failed": 1, "link": 1, "lagged": 1})
        self.assertEqual(s["seq_falls"], [(12, 11)])
        self.assertEqual(s["duplicate_paths"], 1)
        self.assertEqual(s["carried"], {"link": 1})
        self.assertEqual(s["histogram"], {"changed desk/d1": 3, "changed ui/settings": 2, "failed desk/d1/chart": 1,
                                          "changed link alpaca": 1, "changed link (value)": 1, "lagged -": 1})
        self.assertEqual((s["frames"], s["bytes"], s["per_minute"]), (6, 340, 6.0))


class Chart(unittest.TestCase):
    def test_a_desk_of_several_chart_panes_names_its_first_by_the_layouts_pane_id(self):
        layout = {"panes": [{"paneId": 3, "kind": "watchlist"}, {"paneId": 4, "kind": "chart"}, {"paneId": 7, "kind": "chart"}]}
        self.assertEqual(ws_gate.chart_of("d1", layout), "desk/d1/chart/4")

    def test_one_chart_pane_or_no_layout_is_the_bare_path(self):
        self.assertEqual(ws_gate.chart_of("d1", {"panes": [{"paneId": 1, "kind": "chart"}, {"paneId": 2, "kind": "book"}]}), "desk/d1/chart")
        self.assertEqual(ws_gate.chart_of("d1", None), "desk/d1/chart")


class Changes(unittest.TestCase):
    def test_an_envelope_is_one_header_a_path_and_the_rest_pass_whole(self):
        kernel, client = socket.socketpair()
        for header in [{"type": "changed", "seq": 5, "paths": [{"path": "desk/d1"}, {"path": "link", "node": "link", "value": 1}]},
                       {"type": "failed", "seq": 6, "path": "desk/d1", "err": "no"}]:
            kernel.sendall(served(header))
        kernel.close()
        self.assertEqual(list(wslive.changes(client, 5)), [
            {"type": "changed", "seq": 5, "path": "desk/d1"},
            {"type": "changed", "seq": 5, "path": "link", "node": "link", "value": 1},
            {"type": "failed", "seq": 6, "path": "desk/d1", "err": "no"}])


class Exit(unittest.TestCase):
    def run_main(self, resync):
        """`main()` against a kernel that answers 200 `{}` and a reconnect that does or does not resync; its return."""
        class Reply:
            status = 200
            def __enter__(self): return self
            def __exit__(self, *a): pass
            def read(self): return b"{}"
        class Sock:
            def close(self): pass
        dials = iter([(Sock(), {"seq": 1}), (Sock(), {"seq": 1, "resync": resync})])
        with tempfile.TemporaryDirectory() as d, contextlib.redirect_stdout(io.StringIO()):
            open(os.path.join(d, "wire-token"), "w").write("t")
            with mock.patch.dict(os.environ, {"TAJI_STATE_DIR": d}), mock.patch.object(sys, "argv", ["ws_gate.py", "1", "--seconds", "0"]), \
                 mock.patch.object(ws_gate.urllib.request, "urlopen", lambda *a, **k: Reply()), \
                 mock.patch.object(ws_gate.wslive, "_dial", lambda *a, **k: next(dials)), \
                 mock.patch.object(ws_gate.wslive, "sized", lambda *a, **k: iter(())):
                return ws_gate.main()

    def test_a_resync_on_reconnect_is_one_fail(self):
        self.assertEqual(self.run_main(True), 1)

    def test_a_clean_run_is_zero_fails(self):
        self.assertEqual(self.run_main(False), 0)


if __name__ == "__main__":
    unittest.main()
