#!/usr/bin/env python3
"""contend.py's hog, against its own spinners and a fake cargo: `python3 contend_test.py`."""
import os, signal, stat, subprocess, sys, tempfile, time, unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import contend

SCRIPT = os.path.join(HERE, "contend.py")


def alive(pid):
    """True while `pid` runs (a zombie is gone: it holds no CPU). Reads /proc: the suite runs on Linux."""
    try:
        with open(f"/proc/{pid}/stat") as f: return f.read().rsplit(")", 1)[1].split()[0] != "Z"
    except OSError:
        return False


def gone_within(pids, seconds=60):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline and any(alive(p) for p in pids): time.sleep(0.05)
    return [p for p in pids if alive(p)]


class Hog(unittest.TestCase):
    def test_the_hog_releases_every_process_it_spawned(self):
        seen = []
        out = contend.with_hog("1", lambda: seen.extend(contend.spawned()) or "answered")
        self.assertEqual(out, "answered")
        self.assertEqual(len(seen), max(1, (os.cpu_count() or 2) - 1))
        self.assertEqual(gone_within(seen, 0), [], "a spinner outlived its section")
        self.assertEqual(contend.spawned(), [])

    def test_the_hog_kills_and_joins_its_spinners(self):
        """A spinner holds nothing, so its stop is a SIGKILL: a SIGTERM to a just-forked one can be lost."""
        for _ in range(5):
            held = contend.with_hog("1", lambda: list(contend._procs))
            self.assertTrue(held)
            # an exitcode is set only once the spinner is reaped
            self.assertEqual([p.exitcode for p in held], [-signal.SIGKILL] * len(held))

    def test_a_raising_section_still_releases_its_spinners(self):
        seen = []
        def boom():
            seen.extend(contend.spawned()); raise RuntimeError("section failed")
        with self.assertRaises(RuntimeError): contend.with_hog("1", boom)
        self.assertTrue(seen)
        self.assertEqual(gone_within(seen, 0), [])

    def test_a_sigterm_on_the_cli_releases_its_spinners(self):
        p = subprocess.Popen([sys.executable, SCRIPT, "60"], stdout=subprocess.PIPE, text=True)
        pids = []
        for line in p.stdout:
            if line.startswith("CONTEND pids "): pids = [int(x) for x in line.split()[2:]]; break
        self.assertTrue(pids, "the CLI never printed its pids")
        self.assertTrue(all(alive(x) for x in pids))
        p.send_signal(signal.SIGTERM)
        rest = p.communicate(timeout=60)[0]
        self.assertEqual(gone_within(pids), [], rest)
        self.assertIn("CONTEND after", rest)

    def test_no_mode_runs_the_section_bare(self):
        for mode in (None, "", "0"):
            self.assertEqual(contend.with_hog(mode, lambda: contend.spawned()), [])

    def test_an_unknown_mode_is_refused(self):
        with self.assertRaises(SystemExit): contend.with_hog("2", lambda: None)

    def test_a_build_is_refused_without_contend_ok(self):
        env = {k: v for k, v in os.environ.items() if k != "CONTEND_OK"}
        ran = []
        old = os.environ.copy()
        try:
            os.environ.clear(); os.environ.update(env)
            with self.assertRaises(SystemExit) as e: contend.with_hog("build", lambda: ran.append(1))
        finally:
            os.environ.clear(); os.environ.update(old)
        self.assertEqual(ran, [])
        self.assertIn("CONTEND_OK=1", str(e.exception.code))

    def test_a_build_runs_in_its_own_target_and_dies_with_the_section(self):
        """A fake cargo (`TAJI_CARGO`) that forks a child, as cargo forks rustc: both die, the target dir goes."""
        with tempfile.TemporaryDirectory() as d:
            cargo, record = os.path.join(d, "cargo"), os.path.join(d, "record")
            with open(cargo, "w") as f:
                f.write(f'#!/bin/sh\necho "$CARGO_TARGET_DIR $*" > {record}\nsleep 3600 &\necho $! >> {record}\nwait\n')
            os.chmod(cargo, stat.S_IRWXU)
            old = os.environ.copy()
            try:
                os.environ.update(TAJI_CARGO=cargo, CONTEND_OK="1")
                def section():
                    deadline = time.monotonic() + 60
                    while time.monotonic() < deadline:
                        try:
                            with open(record) as f: lines = f.read().split("\n")
                            if len(lines) > 2: return lines, contend.spawned()
                        except OSError: pass
                        time.sleep(0.05)
                    self.fail("the fake cargo never ran")
                (lines, pids) = contend.with_hog("build", section)
            finally:
                os.environ.clear(); os.environ.update(old)
            child = int(lines[1])
            self.addCleanup(lambda: os.kill(child, signal.SIGKILL) if alive(child) else None)
            target, args = lines[0].split(" ", 1)
            self.assertEqual(args, "build --release --manifest-path " + os.path.join(contend.REPO, "substrate/taji-types/Cargo.toml"))
            self.assertFalse(os.path.realpath(target).startswith(os.path.realpath(contend.REPO) + os.sep), target)
            self.assertFalse(os.path.exists(target), "the build's target dir outlived its section")
            self.assertEqual(gone_within(pids + [child]), [], "cargo or its child outlived the section")


if __name__ == "__main__":
    unittest.main()
