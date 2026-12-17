#!/usr/bin/env python3
"""A CPU hog around a measured section, so a gate's numbers can be taken idle and contended (`read_gate.py`, `ws_gate.py`).

    import contend
    contend.with_hog(os.environ.get("CONTEND"), lambda: measure())

`CONTEND` unset, empty or `0`: the section runs bare. `CONTEND=1`: one spinner per core but one, killed and joined when the
section ends, a raise or a SIGTERM included. `CONTEND=build`: a real cold `cargo build --release` of `substrate/taji-types` (`$TAJI_CARGO`
else `cargo`) into a fresh temp `CARGO_TARGET_DIR`, never the repo's `target/`, its whole process group killed when the section
ends; refused unless `CONTEND_OK=1`, since it is a Rust build on a shared box. Either prints `os.getloadavg()` before and after.

Usage: contend.py <seconds> holds the hog (`CONTEND`, default `1`) that long by hand.
"""
import multiprocessing, os, select, shutil, signal, subprocess, sys, tempfile, time

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(os.path.dirname(os.path.dirname(HERE))))
CRATE = os.path.join(REPO, "substrate/taji-types/Cargo.toml")

# fork on Linux: under forkserver (3.14's default) a spinner's parent is the server, and its orphan check would end it at once
_mp = multiprocessing.get_context("fork") if sys.platform.startswith("linux") else multiprocessing.get_context()
_procs = []  # the live hog: spinner processes, or the build's Popen

def spawned():
    """The pids the hog holds now; empty outside a section."""
    return [p.pid for p in _procs]

def _spin(parent):
    signal.signal(signal.SIGINT, signal.SIG_IGN)  # the parent's Ctrl-C ends the section, which ends us
    signal.signal(signal.SIGTERM, signal.SIG_DFL)
    while os.getppid() == parent:  # an orphan stops on its own: a SIGKILLed parent never joins it
        deadline = time.monotonic() + 0.5
        while time.monotonic() < deadline: pass

def _load():
    return " ".join(f"{x:.2f}" for x in os.getloadavg())

def _start(mode):
    if mode == "1":
        n = max(1, (os.cpu_count() or 2) - 1)
        for _ in range(n):
            p = _mp.Process(target=_spin, args=(os.getpid(),), daemon=True)
            p.start(); _procs.append(p)
        return f"spinners={n}", None
    if mode == "build":
        target = tempfile.mkdtemp(prefix="contend-target-")  # under TMPDIR: a tmpfs /tmp puts the target in RAM
        cargo = os.environ.get("TAJI_CARGO") or "cargo"
        env = dict(os.environ, CARGO_TARGET_DIR=target)
        try:
            _procs.append(subprocess.Popen([cargo, "build", "--release", "--manifest-path", CRATE], env=env, cwd=REPO,
                                           stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                                           start_new_session=True))  # its own group: cargo's rustc children die with it
        except BaseException:
            shutil.rmtree(target, ignore_errors=True); raise
        return f"cargo={cargo} target={target}", target

def _stop():
    while _procs:
        p = _procs.pop()
        if isinstance(p, subprocess.Popen):
            if p.poll() is None:
                try: os.killpg(p.pid, signal.SIGTERM)
                except ProcessLookupError: pass
                try: p.wait(5)
                except subprocess.TimeoutExpired:
                    try: os.killpg(p.pid, signal.SIGKILL)
                    except ProcessLookupError: pass
                    p.wait()
            else:
                print(f"CONTEND build ended before the section, rc={p.returncode}: the tail ran uncontended", flush=True)
        else:
            p.kill(); p.join()  # a spinner holds nothing; a SIGTERM to one still in fork bootstrap can be lost

def with_hog(mode, fn):
    """`fn()` under the hog `mode` names (the `CONTEND` values), its answer returned; the hog is gone when this returns."""
    if mode in (None, "", "0"): return fn()
    if mode not in ("1", "build"): sys.exit(f"FAIL · CONTEND={mode!r}: unset, 0, 1 or build")
    if mode == "build" and os.environ.get("CONTEND_OK") != "1":
        sys.exit("FAIL · CONTEND=build is a real Rust build on a shared box: ask first, then set CONTEND_OK=1")
    term = None
    if _mp.current_process().name == "MainProcess":
        owner = os.getpid()  # a spinner forks with this handler: in it, a SIGTERM exits without unwinding the parent's finally
        def on_term(*_):
            if os.getpid() != owner: os._exit(143)
            sys.exit(143)  # a SIGTERM unwinds through the finally
        try: term = signal.signal(signal.SIGTERM, on_term)
        except ValueError: pass  # not the main thread: the caller owns its signals
    print(f"CONTEND mode={mode} loadavg before {_load()}", flush=True)
    t0, target = time.monotonic(), None
    try:
        what, target = _start(mode)
        print(f"CONTEND mode={mode} {what}", flush=True)
        return fn()
    finally:
        held = time.monotonic() - t0  # the section's span, before the teardown
        _stop()
        if target: shutil.rmtree(target, ignore_errors=True)
        print(f"CONTEND after mode={mode} held {held:.1f}s loadavg {_load()}", flush=True)
        if term is not None: signal.signal(signal.SIGTERM, term)

if __name__ == "__main__":
    if len(sys.argv) != 2: sys.exit("usage: contend.py <seconds>  (CONTEND=1|build, default 1)")
    seconds = float(sys.argv[1])
    def hold():
        # a SIGTERM landing between print and the sleep's syscall would run its handler only once the sleep ended: the
        # wakeup fd, written by the signal itself, ends the wait
        r, w = os.pipe(); os.set_blocking(w, False); signal.set_wakeup_fd(w)
        print("CONTEND pids " + " ".join(map(str, spawned())), flush=True)
        select.select([r], [], [], seconds)
    with_hog(os.environ.get("CONTEND") or "1", hold)
