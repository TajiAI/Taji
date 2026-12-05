"""What every walk shares about its state dir. `state_dir()` is `TAJI_STATE_DIR`, and exits 2 when it is unset:
the kernel's default is the person's own Taji. `tee(state_dir, name)` also writes everything printed after it to
`<state dir>/<name>-<UTC instant>.txt`."""
import datetime, os, sys


def state_dir():
    d = os.environ.get("TAJI_STATE_DIR")
    if not d:
        print("Set TAJI_STATE_DIR to the state dir of the kernel on <port>; the walk never defaults to your own Taji. Nothing was called.")
        sys.exit(2)
    return d


class _Tee:
    def __init__(self, *outs): self.outs = outs
    def write(self, s):
        for o in self.outs: o.write(s)
    def flush(self):
        for o in self.outs: o.flush()


def tee(state_dir, name):
    stamp = datetime.datetime.now(datetime.timezone.utc).strftime("%Y%m%dT%H%M%SZ")
    sys.stdout = _Tee(sys.stdout, open(os.path.join(state_dir, f"{name}-{stamp}.txt"), "w"))
