"""`python -I packages/taji-py/now_test.py`: `taji.now()` is the real clock, or the pin a debug kernel passes on: a bare instant read the same every time, an anchored one flowing from it."""

import os
import subprocess
import sys
import time
import unittest

SRC = os.path.join(os.path.dirname(os.path.abspath(__file__)), "src")
PIN = "2026-12-04T15:30:00Z"


def now(env):
    code = f"import sys; sys.path.insert(0, {SRC!r}); import taji; print(taji.now())"
    out = subprocess.run([sys.executable, "-I", "-c", code], env=env, capture_output=True, text=True)
    if out.returncode:
        raise RuntimeError(out.stderr)
    return float(out.stdout)


class Now(unittest.TestCase):
    def test_unpinned_is_the_real_clock(self):
        before = time.time()
        read = now({})
        self.assertTrue(before <= read <= time.time())

    def test_a_pin_reads_at_its_anchor_whenever_the_process_starts(self):
        anchor = time.time() - 30
        read = now({"TAJI_CLOCK": f"{PIN}@{anchor}"})
        # It flows on from the anchor: 30 s and however long the process took to start.
        self.assertGreaterEqual(read, 1796398200 + 30)
        self.assertLess(read, 1796398200 + 30 + 60)

    def test_a_bare_instant_reads_the_same_twice(self):
        code = f"import sys, time; sys.path.insert(0, {SRC!r}); import taji; a = taji.now(); time.sleep(0.05); print(a, taji.now())"
        out = subprocess.run([sys.executable, "-I", "-c", code], env={"TAJI_CLOCK": PIN}, capture_output=True, text=True)
        self.assertEqual(out.returncode, 0, out.stderr)
        self.assertEqual(out.stdout.split(), ["1796398200.0", "1796398200.0"])

    def test_garbage_is_refused_naming_it(self):
        with self.assertRaisesRegex(RuntimeError, "TAJI_CLOCK='garbage'"):
            now({"TAJI_CLOCK": "garbage"})


if __name__ == "__main__":
    unittest.main()
