"""The worker of a compiled-in source (`boot.py --worker`), which has no script
of its own: its owner sends each module's source once, `{id, load: {module,
file, source}}`, answered `ok {}`, then calls its functions by name,
`{id, call: {module, lane, name, args, within}}`, answered `ok <the function's
JSON answer>`. Each lane is one thread running its calls in order, with its own
copy of each module: a module's top-level code runs once a lane, and when it
raises, that exception answers every later call of the module on that lane. A
call of a module not loaded is refused `404 no_module` (a restarted worker: the
owner loads it and calls again); an exception whose type is named `RateLimited`
`429 rate_limited`; any other `500 python` (`<Type>: <message>`), its traceback
in the worker's log. `within` is the seconds the caller waits: a call still
queued behind another when they have passed since it arrived is not run and is
refused `504 timeout`, which nobody is waiting to read."""

import json
import os
import queue
import sys
import threading
import time
import types

from . import MAX_LINE, PROTOCOL, __version__, _refusal, answer, read_hello, send, unknown_kind

# Each module's file name and compiled source, by key.
_loaded = {}
_lanes = {}


def _lane(name):
    lane = _lanes.get(name)
    if lane is None:
        lane = _lanes[name] = queue.SimpleQueue()
        threading.Thread(target=_run, args=(lane,), name=name, daemon=True).start()
    return lane


def _module(modules, key):
    """This lane's copy of `key`, run on its first call here; the exception its top-level code raised, kept
    and raised again without running it a second time."""
    module = modules.get(key)
    if module is None:
        file, code = _loaded[key]
        module = types.ModuleType(key)
        module.__file__ = file
        sys.modules[key] = module
        try:
            exec(code, module.__dict__)
        except Exception as e:
            module = e
        modules[key] = module
    if isinstance(module, Exception):
        raise module
    return module


def _run(lane):
    modules = {}
    while True:
        id, call, due = lane.get()
        if due is not None and time.monotonic() > due:
            reason = f"{call['module']}.{call['name']} was still queued when its caller stopped waiting"
            send({"id": id, "refusal": {"status": 504, "error": "timeout", "reason": reason}})
            continue
        try:
            function = getattr(_module(modules, call["module"]), call["name"])
        except Exception as e:
            send(_refusal(id, e))
            continue
        answer(id, lambda: function(*call["args"]))


def _load(id, load):
    def compiled():
        _loaded[load["module"]] = (load["file"], compile(load["source"], load["file"], "exec"))
        return {}

    answer(id, compiled)


def main():
    send({"hello": PROTOCOL, "id": os.environ.get("TAJI_PLUGIN", ""), "version": __version__})
    from . import _in as stdin
    read_hello(stdin.readline(MAX_LINE + 1))
    while line := stdin.readline(MAX_LINE + 1):
        if not line.endswith(b"\n") and len(line) > MAX_LINE:
            sys.exit(f"taji-plugin: the kernel sent a line over {MAX_LINE >> 20} MiB")
        msg = json.loads(line)
        id = msg.get("id")
        if not isinstance(id, int):
            continue
        if "load" in msg:
            _load(id, msg["load"])
        elif "call" not in msg:
            unknown_kind(id, msg)
        elif msg["call"]["module"] not in _loaded:
            module = msg["call"]["module"]
            send({"id": id, "refusal": {"status": 404, "error": "no_module", "reason": f"{module} is not loaded"}})
        else:
            within = msg["call"].get("within")
            due = None if within is None else time.monotonic() + within
            _lane(msg["call"]["lane"]).put((id, msg["call"], due))
