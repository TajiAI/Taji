#!/usr/bin/env python3
"""read_gate.py's percentiles, rows and budgets over fake samples: `python3 read_gate_test.py`."""
import os, socket, sys, unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import read_gate


class Rows(unittest.TestCase):
    def test_percentiles_are_nearest_rank(self):
        ms = [float(x) for x in range(100, 0, -1)]  # 100 .. 1, unsorted
        self.assertEqual(read_gate.pct(ms, 50), 50.0)
        self.assertEqual(read_gate.pct(ms, 99), 99.0)
        self.assertEqual(read_gate.pct([7.0], 99), 7.0)
        self.assertEqual(read_gate.pct([1.0, 2.0, 3.0], 50), 2.0)
        self.assertEqual(read_gate.pct([1.0] * 198 + [40.0] * 2, 99), 1.0)  # two outliers in 200 are past p99
        self.assertEqual(read_gate.pct([1.0] * 197 + [40.0] * 3, 99), 40.0)  # a third is p99

    def test_a_row_prints_n_p50_p99_max_and_bytes(self):
        r = read_gate.summary("GET /read/ui", [0.5, 0.25, 2.0, 0.75], 52)
        self.assertEqual(read_gate.line(r),
                         "GET /read/ui                                          n=4    p50    0.500 ms  p99    2.000 ms  max    2.000 ms  bytes 52")
        r = read_gate.summary("GET /read/link", [1.0], 900, errors=1)
        self.assertTrue(read_gate.line(r).endswith("bytes 900  errors 1"))

    def test_the_budgets_hold_reads_concurrent_reads_and_verbs(self):
        rows = [read_gate.summary("GET /read/ui", [0.4] * 200, 52),
                read_gate.summary("GET /read/ui x20", [0.9] * 190 + [6.0] * 10, 52, concurrent=20),
                read_gate.summary("GET /", [30.0] * 200, 9000),  # printed, never gated
                read_gate.summary("POST /verb/desk/<active>/chart/<pane>/add_annotation", [3.0] * 50, 80),
                read_gate.summary("GET /read/link", [0.2] * 200, 900, errors=1)]
        got = [(ok, b["name"]) for ok, _, b in read_gate.judge(rows)]
        self.assertEqual(got, [(True, "GET /read/ui p50"), (True, "GET /read/ui x20 p50"), (False, "GET /read/ui x20 p99"),
                               (True, "POST /verb/desk/<active>/chart/<pane>/add_annotation p99"), (False, "GET /read/link p50")])
        budget = read_gate.judge(rows[:1])[0][2]
        self.assertEqual({k: budget[k] for k in ("name", "p50", "p99", "n")}, {"name": "GET /read/ui p50", "p50": 0.4, "p99": 0.4, "n": 200})

    def test_concurrent_rows_are_held_over_the_client_floor(self):
        control = "GET " + read_gate.CONTROL
        rows = [read_gate.summary(control, [0.2] * 200, 2),
                read_gate.summary("GET /read/ui x20", [1.5] * 190 + [8.5] * 10, 52, concurrent=20),
                read_gate.summary("GET /read/link x20", [4.0] * 190 + [12.0] * 10, 900, concurrent=20),
                read_gate.summary(control + " x20", [0.8] * 190 + [4.0] * 10, 2, concurrent=20)]
        got = [(ok, b["name"], b["floor_ms"]) for ok, _, b in read_gate.judge(rows)]
        self.assertEqual(got, [(True, control + " p50", None),
                               (True, "GET /read/ui x20 p50", 0.8), (True, "GET /read/ui x20 p99", 4.0),
                               (False, "GET /read/link x20 p50", 0.8), (False, "GET /read/link x20 p99", 4.0)])
        self.assertIn("- client floor 0.800 ms = 0.700 ms <= 1 ms", read_gate.judge(rows)[1][1])

    def test_a_floor_above_the_row_holds_zero(self):
        control = "GET " + read_gate.CONTROL + " x20"
        rows = [read_gate.summary("GET /read/ui x20", [0.6] * 200, 52, concurrent=20),
                read_gate.summary(control, [0.9] * 190 + [4.0] * 10, 2, concurrent=20)]
        p50, p99 = read_gate.judge(rows)
        self.assertTrue(p50[0] and p99[0])
        self.assertIn("- client floor 0.900 ms = 0.000 ms <= 1 ms", p50[1])
        self.assertIn("- client floor 4.000 ms = 0.000 ms <= 5 ms", p99[1])

    def test_a_floor_over_the_budget_is_undecided_and_fails_the_gate(self):
        control = "GET " + read_gate.CONTROL + " x20"
        rows = [read_gate.summary("GET /read/ui x20", [10.0] * 200, 52, concurrent=20),
                read_gate.summary(control, [44.0] * 200, 2, concurrent=20)]
        verdicts = read_gate.judge(rows)
        self.assertEqual([(ok, b["pass"], b["reason"]) for ok, _, b in verdicts],
                         [(False, False, "client floor 44.000 ms over the 1 ms budget: this Python's 20 threads under one GIL; measure with a lower-floor client (one process per worker) or on the kernel side"),
                          (False, False, "client floor 44.000 ms over the 5 ms budget: this Python's 20 threads under one GIL; measure with a lower-floor client (one process per worker) or on the kernel side")])
        lines, fails, undecided = read_gate.gate_lines(verdicts)
        self.assertEqual((fails, undecided), (0, 2))
        self.assertTrue(lines[0].startswith("UNDECIDED · GET /read/ui x20 p50 10.000 ms"), lines[0])
        self.assertTrue(lines[0].endswith("client floor 44.000 ms over the 1 ms budget: this Python's 20 threads under one GIL; measure with a lower-floor client (one process per worker) or on the kernel side"), lines[0])
        decided = read_gate.judge([read_gate.summary("GET /read/ui", [0.4] * 200, 52)])
        self.assertEqual(decided[0][2]["reason"], None)
        self.assertEqual(read_gate.gate_lines(decided), (["PASS · GET /read/ui p50 0.400 ms <= 1 ms"], 0, 0))

    def test_release_floors_are_undecided_not_failed(self):
        # control x20 p50 floors over the 1 ms budget, idle and contended
        for floor in (2.050, 5.055):
            control = "GET " + read_gate.CONTROL + " x20"
            rows = [read_gate.summary("GET /read/ui x20", [floor + 0.2] * 200, 52, concurrent=20),
                    read_gate.summary(control, [floor] * 200, 2, concurrent=20)]
            _, fails, undecided = read_gate.gate_lines(read_gate.judge(rows))
            self.assertEqual((fails, undecided), (0, 1 if floor < 5 else 2))

    def test_a_row_short_of_its_count_fails(self):
        rows = [read_gate.summary("GET /read/ui x20", [0.1] * 150, 52, concurrent=20, expected=200)]
        (ok, text, _), _ = read_gate.judge(rows)
        self.assertFalse(ok)
        self.assertTrue(text.endswith("n 150 < 200"))

    def test_a_refused_connection_is_an_error_on_its_concurrent_row(self):
        s = socket.socket(); s.bind(("127.0.0.1", 0)); port = s.getsockname()[1]; s.close()  # nothing listens
        wire = object.__new__(read_gate.Wire); wire.port, wire.token = port, "t"
        r = read_gate.concurrent(wire, "/read/ui", "/read/ui")
        self.assertEqual((r["n"], r["errors"], r["expected"]), (200, 200, 200))
        self.assertFalse(read_gate.judge([r])[0][0])

    def test_the_out_path_names_the_date_build_and_mode(self):
        self.assertEqual(read_gate.out_path("/r", "2026-10-29", "release", None), "/r/target/perf/2026-10-29-release-idle.json")
        self.assertEqual(read_gate.out_path("/r", "2026-10-29", "release", "0"), "/r/target/perf/2026-10-29-release-idle.json")
        self.assertEqual(read_gate.out_path("/r", "2026-10-29", "debug", "1"), "/r/target/perf/2026-10-29-debug-contend.json")
        self.assertEqual(read_gate.out_path("/r", "2026-10-29", "release", "build"), "/r/target/perf/2026-10-29-release-contend.json")


if __name__ == "__main__":
    unittest.main()
