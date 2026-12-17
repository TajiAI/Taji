"""Windows' event loop without its socket pair. asyncio wakes a waiting loop by writing to a `socket.socketpair()`,
which Windows builds from a loopback TCP connection, and a confined plugin has no loopback: the pair never connects.
This loop waits on a Win32 event instead and is woken by setting it. It overrides the four private methods of
CPython 3.15's `BaseProactorEventLoop` that hold the pair; the SDK ships with the Python it runs on, and
`python.rs`'s tests run it confined."""

import asyncio
import threading

import _overlapped
import _winapi


class _NoSocket:
    """What the loop names to `signal.set_wakeup_fd` as its wake-up socket: -1 installs none."""

    def fileno(self):
        return -1


class Loop(asyncio.ProactorEventLoop):
    def _make_self_pipe(self):
        # Auto-reset: one wait takes one set, and sets while none waits fold into one.
        self._wake = _overlapped.CreateEvent(None, False, False, None)
        self._waking = threading.Lock()
        self._csock = _NoSocket()
        self._internal_fds += 1

    def _close_self_pipe(self):
        if self._self_reading_future is not None:
            self._self_reading_future.cancel()
            self._self_reading_future = None
        with self._waking:
            wake, self._wake = self._wake, None
        _winapi.CloseHandle(wake)
        self._csock = None
        self._internal_fds -= 1

    def _loop_self_reading(self, f=None):
        # The base loop's, waiting on the event where it reads its socket.
        try:
            if f is not None:
                f.result()
            if self._self_reading_future is not f:
                return
            f = self._proactor.wait_for_handle(self._wake)
        except asyncio.CancelledError:
            return
        self._self_reading_future = f
        f.add_done_callback(self._loop_self_reading)

    def _write_to_self(self):
        # From any thread, and after close: the lock keeps the event open under the set.
        with self._waking:
            if self._wake is not None:
                _overlapped.SetEvent(self._wake)
