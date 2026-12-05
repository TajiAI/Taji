"""Taji's Python plugin SDK. A plugin is a script in a directory whose
`taji-plugin.toml` says `[process] run = ["main.py"]` and `python = {}` (the
standard library and this SDK) or `python = { lock = "requirements.lock" }` (a
hashed requirements file: exactly its packages). Taji runs it on its own
interpreter, confined, speaking taji-plugin/1, JSON lines on stdio both ways
(`schema/taji.json`):

    p = taji.plugin()

    @p.verb("pyecho/say")          # a [[kernel.verbs]] route
    def say(args, bindings):       # or `async def`; a plain function runs on a thread
        p.set("pyecho", {...})     # a [[kernel.nodes]] path's new value
        raise taji.Refused(400, "bad_args", "`text` is a string")

    p.run()

A test needs no kernel: build the plugin with its manifest's path, `taji.plugin(manifest)`, put `p.run()` under
`if __name__ == "__main__":`, and `p.handle(line)` takes one line the kernel would send (a `verb`, `read` or
`check`, not `subscribe`) and returns the messages the plugin sends for it, in order: its `set`s and `push`es, then the
answer.

What it registers must be exactly the verbs its manifest declares. An answer is
any JSON; an exception other than `Refused` answers `500 python`, its traceback
in the plugin's log, except one whose class is named `RateLimited`, which answers `429 rate_limited`
(a vendor library's own, as `edgar`'s). fd 1 is the plugin's log: `print` lands there, never in
the protocol.

A data source registers its calls the same way. Its manifest needs a `read` for each product of its `[[sources]]`,
a `stream` where a read is `live`, and a `check` where it has `[sign_in]`; `run()` refuses to start without them:

    @p.check                       # def check(): one authenticated read; raise taji.Refused(401 or 403, error, the vendor's words)
    @p.read("acme.levels")         # def read(ask) -> rows, or a dict, the answer whole ({"rows", "spot"} for chains); `ask` is schema ReadAsk; one handler a product
    @p.stream                      # async def stream(sub): one task per sub, until it returns, raises or leaves the set
    p.push(sub, rows); p.end(sub, status, reason); p.shut(sub, reason)

`check` and `read` follow the verb rule (a plain function runs on a thread). The SDK answers `subscribe` ok {},
diffs each set by sub id, starts `stream` for each new sub and cancels only the subs the set drops (an empty set drops
all). If `stream` raises, the SDK ends that sub alone `500 Type: message`. In an `async def` handler, `await p.get(product, query)` reads the hub as
`GET /get/<product>?<query>` does (a product its `[grants] reads` or its own `[[sources]]` names) and returns
the answer `{status, content_type, body_b64}`, or raises `Refused` with the kernel's refusal. A `[sign_in]` plugin's `p.login` is the
hello's: None while unlinked, else `{"id", "label", "secrets": {field: marker}}`, never a value; `taji.net.relay_http(host)`
and `taji.net.relay_ws(host, path)` are the relay's urls for a vendor's own client library to be given with the markers."""

import asyncio
import contextvars
import inspect
import itertools
import json
import os
import sys
import threading
import tomllib
import traceback

from . import net  # noqa: F401

__version__ = "0.1.0"
PROTOCOL = "taji-plugin/1"
# The longest line either way, before its newline; a longer one ends the session.
MAX_LINE = 16 << 20

_in = None
_out = None
_writing = threading.Lock()
# A list while `Plugin.handle` runs: `send` collects into it instead of writing. Handler threads inherit it.
_sink = contextvars.ContextVar("sink", default=None)


def _claim_stdio():
    """The protocol on duplicates of fd 0 and fd 1, then fd 1 pointed at stderr and fd 0 at the null device.
    On Windows a library loading (numpy's) asks the process's stdin handle its type, which waits behind a
    read of that pipe on another thread: the null device answers at once."""
    global _in, _out
    _in = os.fdopen(os.dup(0), "rb")
    _out = os.fdopen(os.dup(1), "w", encoding="utf-8")
    os.dup2(2, 1)
    null = os.open(os.devnull, os.O_RDONLY)
    os.dup2(null, 0)
    os.close(null)


async def _stdin(reader):
    """The kernel's bytes into `reader`. Windows' event loop reads only a pipe opened
    for overlapped I/O, which the kernel's is not: there a thread reads it."""
    loop = asyncio.get_running_loop()
    if sys.platform != "win32":
        await loop.connect_read_pipe(lambda: asyncio.StreamReaderProtocol(reader), _in)
        return

    def pump():
        try:
            while chunk := os.read(_in.fileno(), 1 << 16):
                loop.call_soon_threadsafe(reader.feed_data, chunk)
            loop.call_soon_threadsafe(reader.feed_eof)
        except (OSError, RuntimeError):
            # stdin closed under the read, or the loop already ended: the session is over either way.
            pass

    threading.Thread(target=pump, name="stdin", daemon=True).start()


def send(msg):
    """One line, whole: answers from several threads never interleave."""
    line = json.dumps(msg, allow_nan=False, separators=(",", ":")) + "\n"
    sink = _sink.get()
    if sink is not None:
        sink.append(json.loads(line))
        return
    with _writing:
        _out.write(line)
        _out.flush()


class Refused(Exception):
    """A handler's refusal: `status` 400 to 599, `error` `^[a-z_]+$`, `reason` a sentence."""

    def __init__(self, status, error, reason):
        super().__init__(reason)
        self.status = status
        self.error = error
        self.reason = reason


def _refusal(id, e):
    if isinstance(e, Refused):
        status, error, reason = e.status, e.error, e.reason
    elif type(e).__name__ == "RateLimited":
        status, error, reason = 429, "rate_limited", str(e)
    else:
        traceback.print_exception(e, file=sys.stderr)
        status, error, reason = 500, "python", f"{type(e).__name__}: {e}"
    return {"id": id, "refusal": {"status": status, "error": error, "reason": reason[:2000]}}


def answer(id, work):
    """`{id, ok: work()}`, or its refusal: one it raised, or an answer that is not JSON."""
    try:
        send({"id": id, "ok": work()})
    except Exception as e:
        send(_refusal(id, e))


def unknown_kind(id, msg):
    kind = next((k for k in msg if k != "id"), "")
    send({"id": id, "refusal": {"status": 400, "error": "unknown_kind", "reason": f"{PROTOCOL} has no `{kind}` call here"}})


def read_hello(line):
    """The kernel's first line, which must be its hello: answered as the message."""
    try:
        hello = json.loads(line)
        if hello.get("hello") == PROTOCOL:
            return hello
    except ValueError:
        pass
    sys.exit(f"taji-plugin: the kernel's first line is not its hello: {line[:200]!r}")


class Plugin:
    def __init__(self, manifest=None):
        manifest = manifest or os.path.join(os.path.dirname(os.path.abspath(sys.argv[0])), "taji-plugin.toml")
        with open(manifest, "rb") as f:
            m = tomllib.load(f)
        self.id, self.version = m["id"], m["version"]
        self._declared = {v["route"] for v in m.get("kernel", {}).get("verbs", [])}
        reads = [r for source in m.get("sources", []) for r in source["reads"]]
        self._products = {r["product"] for r in reads}
        self._live = any(r["span"] == "live" for r in reads)
        self._signs_in = "sign_in" in m
        self._verbs = {}
        self._reads = {}
        self._check = None
        self._on_stream = None
        self._streams = {}
        self.login = None
        self._asks = itertools.count()
        self._asking = {}
        # The kernel holds eight asks at a time and drops the rest unanswered.
        self._places = asyncio.Semaphore(8)

    def verb(self, route):
        def add(handler):
            self._verbs[route] = handler
            return handler

        return add

    def check(self, handler):
        self._check = handler
        return handler

    def read(self, product):
        def add(handler):
            self._reads[product] = handler
            return handler

        return add

    def stream(self, handler):
        self._on_stream = handler
        return handler

    def set(self, node, value):
        send({"set": {"node": node, "value": value}})

    def push(self, sub, rows):
        send({"push": {"sub": sub, "rows": rows}})

    def end(self, sub, status, reason):
        send({"end": {"sub": sub, "status": status, "reason": reason}})

    def shut(self, sub, reason):
        send({"shut": {"sub": sub, "reason": reason}})

    async def get(self, product, query=""):
        """The hub's answer to `GET /get/<product>?<query>`: `{status, content_type, body_b64}`, else `Refused`."""
        async with self._places:
            n = next(self._asks)
            answer = self._asking[n] = asyncio.get_running_loop().create_future()
            try:
                send({"ask": n, "get": {"product": product, "query": query}})
                return await answer
            finally:
                del self._asking[n]

    def run(self):
        if set(self._verbs) != self._declared:
            sys.exit(f"taji-plugin: it registers {sorted(self._verbs)}; its taji-plugin.toml declares {sorted(self._declared)}")
        missing = [f"read {product}" for product in sorted(self._products - set(self._reads))]
        if self._live and not self._on_stream:
            missing.append("stream")
        if self._signs_in and not self._check:
            missing.append("check")
        if missing:
            sys.exit(f"taji-plugin: its taji-plugin.toml needs a handler it does not register: {', '.join(missing)}")
        send({"hello": PROTOCOL, "id": self.id, "version": self.version})
        factory = None
        if sys.platform == "win32":
            from ._loop import Loop as factory
        asyncio.run(self._serve(), loop_factory=factory)

    async def _serve(self):
        reader = asyncio.StreamReader(limit=MAX_LINE + 1)
        await _stdin(reader)
        self.login = read_hello(await reader.readline()).get("login")
        tasks = set()
        while True:
            try:
                line = await reader.readuntil(b"\n")
            except asyncio.IncompleteReadError:
                return
            except asyncio.LimitOverrunError:
                sys.exit(f"taji-plugin: the kernel sent a line over {MAX_LINE >> 20} MiB")
            work = self._dispatch(json.loads(line))
            if work:
                task = asyncio.create_task(work)
                tasks.add(task)
                task.add_done_callback(tasks.discard)

    def handle(self, line):
        """One kernel line, run to its answer with nothing written: the messages the plugin sends for it, in order.
        A test's seam for `verb`, `read` and `check`; `subscribe`'s stream ends with the call."""
        sent = []

        async def one():
            work = self._dispatch(json.loads(line))
            if work:
                await work

        token = _sink.set(sent)
        try:
            asyncio.run(one())
        finally:
            _sink.reset(token)
        return sent

    def _dispatch(self, msg):
        """A kernel line's work, a coroutine to run as a task; None where it was done on the spot."""
        id = msg.get("id")
        if not isinstance(id, int):
            self._answered(msg)
        elif "subscribe" in msg and self._on_stream:
            self._resubscribe(id, msg["subscribe"]["subs"])
        elif "verb" in msg:
            return self._call(id, msg["verb"])
        elif "read" in msg and msg["read"]["product"] in self._reads:
            return self._run(id, self._reads[msg["read"]["product"]], msg["read"], wrap=lambda ok: ok if isinstance(ok, dict) else {"rows": ok})
        elif "check" in msg and self._check:
            return self._run(id, self._check, wrap=lambda _: {})
        else:
            unknown_kind(id, msg)

    def _answered(self, msg):
        """The kernel's answer to an `ask` of this plugin's; any other line without an `id` is ignored."""
        answer = self._asking.get(msg.get("ask"))
        if answer is None or answer.done():
            return
        if "ok" in msg:
            answer.set_result(msg["ok"])
        elif "refusal" in msg:
            r = msg["refusal"]
            answer.set_exception(Refused(r["status"], r["error"], r["reason"]))

    def _resubscribe(self, id, subs):
        send({"id": id, "ok": {}})
        kept = {sub["sub"] for sub in subs}
        for sub in [sub for sub in self._streams if sub not in kept]:
            self._streams.pop(sub).cancel()
        for sub in subs:
            # A sub that ended on its own stays here until the kernel drops it, so it is not started again.
            if sub["sub"] not in self._streams:
                self._streams[sub["sub"]] = asyncio.create_task(self._stream(sub))

    async def _stream(self, sub):
        try:
            await self._on_stream(sub)
        except Exception as e:
            traceback.print_exception(e, file=sys.stderr)
            self.end(sub["sub"], 500, f"{type(e).__name__}: {e}"[:2000])

    async def _call(self, id, verb):
        handler = self._verbs.get(verb["route"])
        if handler is None:
            send(_refusal(id, Refused(404, "no_verb", f"no [[kernel.verbs]] declares `{verb['route']}`")))
            return
        await self._run(id, handler, verb["args"], verb["bindings"])

    async def _run(self, id, handler, *args, wrap=lambda ok: ok):
        try:
            if inspect.iscoroutinefunction(handler):
                ok = await handler(*args)
            else:
                ok = await asyncio.to_thread(handler, *args)
        except Exception as e:
            send(_refusal(id, e))
            return
        answer(id, lambda: wrap(ok))


def plugin(manifest=None):
    return Plugin(manifest)
