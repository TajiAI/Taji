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
in the plugin's log and its place, the innermost frame in the plugin's directory, as the refusal's
`at` `{file, line, column}`, except one whose class is named `RateLimited`, which answers `429 rate_limited`
(a vendor library's own, as `edgar`'s). fd 1 is the plugin's log: `print` lands there, never in
the protocol.

A data source registers its calls the same way. Its manifest needs a `read` for each product of its `[[sources]]`,
a `stream` where a read is `live`, and a `check` where it has `[sign_in]`; `run()` refuses to start without them:

    @p.check                       # def check(): one authenticated read; raise taji.Refused(401 or 403, error, the vendor's words)
    @p.read("acme.levels")         # def read(ask) -> rows, or a dict, the answer whole ({"rows", "spot", "knowable_utc"} for chains); `ask` is schema ReadAsk; one handler a product
    @p.stream                      # async def stream(sub): one task per sub, until it returns, raises or leaves the set
    p.push(sub, rows); p.end(sub, status, reason); p.shut(sub, reason); p.orders(sub, events)

On a `depth` sub of a class the manifest reads `by_order`, send `p.orders` and never `p.push`; at most 128 events a call.

`check` and `read` follow the verb rule (a plain function runs on a thread). The SDK answers `subscribe` ok {},
diffs each set by sub id, starts `stream` for each new sub and cancels only the subs the set drops (an empty set drops
all). If `stream` raises, the SDK ends that sub alone `500 Type: message`. In an `async def` handler, `await p.get(product, query)` reads the hub as
`GET /get/<product>?<query>` does (a product its `[grants] reads` or its own `[[sources]]` names) and returns
the answer `{status, content_type, body_b64}`, or raises `Refused` with the kernel's refusal. A `[sign_in]` plugin's `p.login` is the
hello's: None while unlinked, else `{"id", "label", "secrets": {field: marker}}`, never a value; `taji.net.relay_http(host)`
and `taji.net.relay_ws(host, path)` are the relay's urls for a vendor's own client library to be given with the markers.

`taji.now()` is the kernel's wall clock, UTC seconds: read it, not `time.time()`, so a debug kernel's pin (`TAJI_CLOCK`,
which it passes on, a bare instant frozen or `<instant>@<unix seconds>` flowing) holds in the plugin too.

The rest is the Rust SDK's (`packages/taji-rs`) under Python names. A `[[kernel.nodes]]` path holding `{` needs a pull,
and the kernel's other calls each a hook; any hook may be `async def`, and a plain one runs on a thread:

    @p.pull("desk/{desk}/acme/levels")  # def levels(read): {path, bindings, query} -> the node's value
    @p.on_desk                          # def moved(kind, desk): "made", "restored" or "deleted", told in order
    @p.on_ended                         # def ended(child): {child, status, why}, a child's end
    p.desks; p.records                  # the kernel's desk ids, sorted; whether it keeps desk record folders
    p.replay                            # whether the feeds are played from fixtures (`taji plugin check`): wait for a batch, never a clock
    p.changed(path); p.field(node, key, value); p.event(title, words, node); p.notice(title, words, node)
    p.search(desk, texts, found); p.busy(items)

Each ask is awaited, holding one of the eight places until the kernel answers:

    await p.get(product, query, rows=True)                # Arrow decoded: {rows, knowable_utc, cursor?, …}
    async with p.feed("trades", "symbols=equity:SPY") as feed:     # a live stream; `feed.ended` its end
        async for frame in feed: ...                      # {seq, rows, …}, a `gap` folded into the next
    async with p.scan("chains", ["equity:SPY"], at, from_=t) as scan:  # the store's history as of `at`
        async for frame in scan: ...                      # {seq, symbol, knowable_utc, rows}; then `scan.missing`
    await p.held(product, symbols)                        # what the store holds: its rows
    await p.buy(product, {"symbols": "equity:SPY"}, quote=False)  # inside the verb call it runs in, bound to a desk
    await p.child(["code/tool"], read=[], write=[], env={}, net="none")  # {child, dir}

Leaving an `async with` sends `unsubscribe` or `stop`; a feed opened in `stream` is closed as its sub leaves the set.
A plugin declaring `[orders]` proposes automations, `await p.propose(proposal)` and `await p.check_proposal(proposal)`
(Rust's `Cx::check`: `p.check` is the sign-in's), holds its own with `await p.hold(automation, reason)` and
`await p.release(automation)`, and trades its `process` rows through `p.automation("<desk>/<name>")`, a
`taji.automation.Lane`; `@p.on_park` and `@p.on_seated` hear their calls."""

import asyncio
import contextvars
import datetime
import inspect
import itertools
import json
import linecache
import os
import sys
import threading
import time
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
# The id of the verb call a handler runs in, which a `buy` names.
_calling = contextvars.ContextVar("calling", default=None)
# The feeds a sub's `stream` opened, closed as the sub leaves the set.
_opened = contextvars.ContextVar("opened", default=None)
# The most frames a scan may have outstanding.
CREDIT = 16
# The pin (`TAJI_CLOCK`): a bare `<RFC 3339 instant>` reads that instant on every call; `<instant>@<unix seconds>` flows from it,
# `now` adding the instant less its anchor to the real clock. Unset: the real clock.
def _read_clock(pin):
    if pin is None:
        return time.time
    instant, at, anchor = pin.partition("@")
    try:
        pinned = datetime.datetime.fromisoformat(instant).timestamp()
        offset = pinned - float(anchor) if at else 0.0
    except ValueError:
        raise ValueError(f"TAJI_CLOCK={pin!r} is not <RFC 3339 instant>[@<unix seconds>]") from None
    return (lambda: time.time() + offset) if at else (lambda: pinned)


now = _read_clock(os.environ.get("TAJI_CLOCK"))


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


def _place(e, dir):
    """`e`'s innermost traceback frame in the plugin's directory `dir`: `{file, line, column}`, the file `/`-separated
    from `dir`, line and column from 1; None where no frame is there."""
    for frame in reversed(traceback.extract_tb(e.__traceback__)):
        if frame.filename.startswith("<"):
            continue
        try:
            file = os.path.relpath(os.path.realpath(frame.filename), dir)
        except ValueError:
            # Another drive than the plugin's, on Windows.
            continue
        if file.split(os.sep)[0] == os.pardir:
            continue
        if not frame.lineno or frame.colno is None:
            # Compiled without positions (`-X no_debug_ranges`): its place is not known, and an outer frame is not it.
            return None
        # colno counts UTF-8 bytes into the line; the column counts characters, as the checkers' do.
        text = linecache.getline(frame.filename, frame.lineno)
        column = len(text.encode()[: frame.colno].decode(errors="ignore")) + 1 if text else frame.colno + 1
        return {"file": file.replace(os.sep, "/"), "line": frame.lineno, "column": column}
    return None


def _refusal(id, e, dir=None):
    """`e` as the refusal of call `id`; one that is neither `Refused` nor `RateLimited` carries its place in `dir`."""
    at = None
    if isinstance(e, Refused):
        status, error, reason = e.status, e.error, e.reason
    elif type(e).__name__ == "RateLimited":
        status, error, reason = 429, "rate_limited", str(e)
    else:
        traceback.print_exception(e, file=sys.stderr)
        status, error, reason = 500, "python", f"{type(e).__name__}: {e}"
        at = _place(e, dir) if dir else None
    refusal = {"status": status, "error": error, "reason": reason[:2000]}
    if at:
        refusal["at"] = at
    return {"id": id, "refusal": refusal}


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


async def _invoke(handler, *args):
    """`handler(*args)`: awaited where it is `async def`, else run on a thread."""
    if inspect.iscoroutinefunction(handler):
        return await handler(*args)
    return await asyncio.to_thread(handler, *args)


def _refused(r):
    """The kernel's refusal body as `Refused`."""
    return Refused(r.get("status", 502), r.get("error", "bad_answer"), r.get("reason", ""))


class _Lines:
    """The lines of a feed or a scan the kernel opened: an async iterator, and an async context manager that opens
    it on entry and closes it on exit."""

    def __init__(self, plugin, opening):
        self._plugin = plugin
        self._opening = opening
        self._queue = None
        self._done = False
        self.n = None
        # The kernel's refusal that ended it; None while open, or when this side ended it.
        self.ended = None

    async def _open(self):
        if self._queue is None:
            self.n, self._queue = await self._opening()
            opened = _opened.get()
            if opened is not None:
                opened.append(self)
        return self

    async def __aenter__(self):
        return await self._open()

    async def __aexit__(self, *_):
        self.close()

    def __await__(self):
        return self._open().__await__()

    def __aiter__(self):
        return self

    async def _next(self):
        """The next line, None once it has ended; a cancel closes it."""
        if self._done:
            return None
        await self._open()
        try:
            msg = await self._queue.get()
        except asyncio.CancelledError:
            self.close()
            raise
        if "end" in msg:
            self._done = True
            if msg["end"] is not None:
                self.ended = _refused(msg["end"])
        return msg

    def close(self):
        """Ends it where it is still open; nothing of it follows."""
        self._done = True


class Feed(_Lines):
    """A live stream `Plugin.feed` opened: each rows frame as the kernel sends it less `feed`, a `gap` before it
    folded in as `gap: {from_seq, to_seq}`, and a `depth` symbol's `shut` frame as `{shut: {symbol, reason}, …}`."""

    def __init__(self, plugin, opening):
        super().__init__(plugin, opening)
        self._gap = None

    async def __anext__(self):
        while (msg := await self._next()) is not None:
            if "end" in msg:
                break
            if "gap" in msg:
                gap = msg["gap"]
                self._gap = gap if self._gap is None else {**self._gap, "to_seq": gap["to_seq"]}
                continue
            frame = {k: v for k, v in msg.items() if k not in ("feed", "bars")}
            if self._gap is not None and "shut" not in msg:
                frame["gap"], self._gap = self._gap, None
            return frame
        raise StopAsyncIteration

    def close(self):
        super().close()
        if self.n is not None:
            self._plugin._unsubscribe(self.n)


class Scan(_Lines):
    """A scan `Plugin.scan` opened: each frame `{seq, symbol, knowable_utc, rows}`; at its end `missing` holds each
    symbol the store does not hold over the span. Taking half its credit of frames sends `more` before it waits."""

    def __init__(self, plugin, opening, credit):
        super().__init__(plugin, opening)
        self._credit = credit
        self._taken = 0
        self.missing = None

    async def __anext__(self):
        if not self._done and self._queue is not None and self._queue.empty() and self._taken >= max(self._credit // 2, 1):
            send({"more": {"scan": self.n, "credit": self._taken}})
            self._taken = 0
        msg = await self._next()
        if msg is None:
            raise StopAsyncIteration
        if "end" in msg:
            self.missing = msg.get("missing", [])
            raise StopAsyncIteration
        self._taken += 1
        return {k: v for k, v in msg.items() if k != "scan"}

    def close(self):
        super().close()
        if self.n is not None and self._plugin._scans.pop(self.n, None) is not None:
            send({"stop": {"scan": self.n}})


class Plugin:
    def __init__(self, manifest=None):
        manifest = manifest or os.path.join(os.path.dirname(os.path.abspath(sys.argv[0])), "taji-plugin.toml")
        with open(manifest, "rb") as f:
            m = tomllib.load(f)
        self.id, self.version = m["id"], m["version"]
        self._dir = os.path.dirname(os.path.realpath(manifest))
        self._declared = {v["route"] for v in m.get("kernel", {}).get("verbs", [])}
        self._pulled = {n["path"] for n in m.get("kernel", {}).get("nodes", []) if "{" in n["path"]}
        reads = [r for source in m.get("sources", []) for r in source["reads"]]
        self._products = {r["product"] for r in reads}
        self._live = any(r["span"] == "live" for r in reads)
        self._signs_in = "sign_in" in m
        self._verbs = {}
        self._pulls = {}
        self._reads = {}
        self._check = None
        self._on_stream = None
        self._on_desk = None
        self._on_ended = None
        self._on_park = None
        self._on_seated = None
        self._streams = {}
        self.login = None
        self._desks = set()
        self.records = False
        self.replay = False
        self._asks = itertools.count()
        self._asking = {}
        # Each open feed's (and order feed's) lines, and each open scan's, by the kernel's number.
        self._feeds = {}
        self._scans = {}
        self._lanes = {}
        # The kernel holds eight asks at a time and drops the rest unanswered.
        self._places = asyncio.Semaphore(8)
        # Desk moves are told in order, and `park` and `seated` calls one at a time.
        self._moving = asyncio.Lock()
        self._seating = asyncio.Lock()

    def verb(self, route):
        def add(handler):
            self._verbs[route] = handler
            return handler

        return add

    def pull(self, path):
        """Answers each read of the `[[kernel.nodes]]` path `path`, one holding `{`: `handler(read)`, `read` the
        call's `{path, bindings, query}`, returns the node's value. Taji keeps the answers until `changed` names
        the path read."""

        def add(handler):
            self._pulls[path] = handler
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

    def on_desk(self, handler):
        """Told each desk the kernel makes, restores or deletes, `handler(kind, desk)`, in order; `p.desks` already
        holds the move. An exception is logged, and the move stands."""
        self._on_desk = handler
        return handler

    def on_ended(self, handler):
        """Told each end of a child `child` started, `handler({child, status, why})`; unset, an end is answered and
        dropped."""
        self._on_ended = handler
        return handler

    def on_park(self, handler):
        """Told each `park` of one of its `process` automations, `handler(park)`, `park["automation"]` naming it,
        once that automation's turn in progress ends; the call is answered when it returns."""
        self._on_park = handler
        return handler

    def on_seated(self, handler):
        """Told each `seated` of one of its `process` automations, `handler(turn, seated)`, in a turn of that
        automation; the call is answered when it returns."""
        self._on_seated = handler
        return handler

    @property
    def desks(self):
        """The desks the kernel holds, sorted: its hello's, moved by each `desk` call since."""
        return sorted(self._desks)

    def set(self, node, value):
        send({"set": {"node": node, "value": value}})

    def changed(self, path):
        """The value at `path`, which binds one of its pulled nodes (`desk/<id>/<claim>/levels`), moved: Taji drops
        the reads it keeps there."""
        send({"changed": {"path": path}})

    def field(self, node, key, value):
        """Sets the declared `[[kernel.fields]]` `key` on `node` (`""` the root, `desk/<id>` a desk's summary)
        until the process exits; None removes it. At most 4 KiB as JSON."""
        send({"field": {"node": node, "key": key, "value": value}})

    def event(self, title, words=None, node=None):
        """A row in the events log under the plugin's id: `title` at most 120 characters, `words` 1,000."""
        send({"event": {"title": title, "words": words, "node": node, "notice": False}})

    def notice(self, title, words=None, node=None):
        """`event`, also toasted in Taji's window where the manifest says `notices = true`, at most once every 30 s."""
        send({"event": {"title": title, "words": words, "node": node, "notice": True}})

    def search(self, desk, texts, found=None):
        """Replaces its search texts for `desk`, and `found`, shown on the desk's row; at most 16 KiB together."""
        send({"search": {"desk": desk, "texts": list(texts), "found": found}})

    def busy(self, items):
        """Replaces its items in the root's `busy`, which Quit names: at most 8 of 80 characters."""
        send({"busy": {"items": list(items)}})

    def push(self, sub, rows):
        send({"push": {"sub": sub, "rows": rows}})

    def orders(self, sub, events):
        send({"orders": {"sub": sub, "events": events}})

    def end(self, sub, status, reason):
        send({"end": {"sub": sub, "status": status, "reason": reason}})

    def shut(self, sub, reason):
        send({"shut": {"sub": sub, "reason": reason}})

    async def ask(self, kind, body, opens=None):
        """Sends `{ask: n, <kind>: body}` and waits for its `ok`, else raises `Refused`; `opens`, the key of an ok
        that opens lines (`feed`, `scan`, `bars`), answers `(n, queue)`, the queue made as the answer is read."""
        async with self._places:
            n = next(self._asks)
            answer = asyncio.get_running_loop().create_future()
            self._asking[n] = (answer, opens)
            try:
                send({"ask": n, kind: body})
                return await answer
            finally:
                self._asking.pop(n, None)

    async def get(self, product, query="", rows=False):
        """The hub's answer to `GET /get/<product>?<query>`: `{status, content_type, body_b64}`, else `Refused`;
        with `rows`, Arrow decoded, `{rows, knowable_utc, spot?, scope?, cursor?, provider?, sampled?, delay_s?}`,
        `delay_s` how late a delayed feed runs."""
        body = {"product": product, "query": query}
        if rows:
            body["rows"] = True
        return await self.ask("get", body)

    def feed(self, product, query=""):
        """A live stream of `product` (`chains`, `depth`, `trades`), queried as a `get`: `async with` it, then
        `async for` its frames until the kernel ends it (`feed.ended`) or the block is left."""
        return Feed(self, lambda: self.ask("stream", {"product": product, "query": query}, opens="feed"))

    def scan(self, product, symbols, at, *, from_=None, timeframe=None, adjustment=None, session=None, provider=None,
             limit=None, words=None, credit=CREDIT):
        """The store's history of `product` (`bars`, `chains`, `series`, `news`) across `symbols` as of `at`, UTC
        seconds; it buys nothing. `credit`, 1 to 16, is the frames Taji may send before this side takes them."""
        if not 1 <= credit <= CREDIT:
            raise Refused(400, "bad_ask", f"a scan's credit is 1 to {CREDIT}, not {credit}")
        body = {"product": product, "symbols": list(symbols), "at": at}
        for key, value in (("from", from_), ("timeframe", timeframe), ("adjustment", adjustment), ("session", session),
                           ("provider", provider), ("limit", limit), ("words", words)):
            if value is not None:
                body[key] = value
        body["credit"] = credit
        return Scan(self, lambda: self.ask("scan", body, opens="scan"), credit)

    async def held(self, product, symbols=()):
        """What the store holds of `product` (`bars`, `chains`, `series`) over `symbols`, every series where none
        are named: a row a series, `{dataset, product, provider, symbol, timeframe, adjustment, spans, rows}`."""
        return (await self.ask("held", {"product": product, "symbols": list(symbols)}))["rows"]

    async def buy(self, product, query=None, *, quote=False):
        """Buys `product` as `POST /fetch` does, `query` its other words (`symbols`, `timeframe`, `from`, `to`), or
        with `quote` prices it alone, inside the verb call it runs in while that call is open and bound to a desk;
        answers `/fetch`'s answer once the store has landed it."""
        call = _calling.get()
        if call is None:
            raise Refused(400, "bad_ask", "a buy runs only inside a verb call")
        ok = await self.ask("buy", {"call": call, "product": product, "query": query or {}, "dry_run": quote})
        if "fetched" not in ok:
            raise Refused(502, "bad_answer", "the kernel's buy answer has no `fetched`")
        return ok["fetched"]

    async def child(self, argv, *, read=(), write=(), env=None, net="none"):
        """Asks the kernel to start `argv` in the sandbox, as `[process.children]` allows: each path `code/<path>` or
        `data/<path>`, `write`'s `data/<path>` alone, `net` `"parent"` or `"none"`. Answers `{child, dir}` once it
        runs; its end reaches `on_ended`."""
        body = {"argv": list(argv), "read": list(read), "write": list(write), "env": env or {}, "net": net}
        return await self.ask("child", body)

    def automation(self, automation):
        """Its `process` automation `<desk>/<name>`: a `taji.automation.Lane`, each ask naming it."""
        lane = self._lanes.get(automation)
        if lane is None:
            lane = self._lanes[automation] = _automation.Lane(self, automation)
        return lane

    async def propose(self, proposal):
        """Proposes `proposal` for you to arm in Taji's window: answers `{key, state, digest}`."""
        return await self.ask("propose", proposal)

    async def check_proposal(self, proposal):
        """What an arm of `proposal` would meet now, each `{error, reason}`; empty when it is armable."""
        return (await self.ask("check", proposal))["refusals"]

    async def hold(self, automation, reason):
        """Holds its own `automation`, `<desk>/<name>`, as its source: answers what the hold did."""
        return await self.ask("hold", {"automation": automation, "reason": reason})

    async def release(self, automation):
        """Lifts its own hold of `automation`, never another holder's: False where it held none."""
        return (await self.ask("release", {"automation": automation}))["released"]

    def _unsubscribe(self, n):
        if self._feeds.pop(n, None) is not None:
            send({"ask": next(self._asks), "unsubscribe": {"feed": n}})

    def run(self):
        if set(self._verbs) != self._declared:
            sys.exit(f"taji-plugin: it registers {sorted(self._verbs)}; its taji-plugin.toml declares {sorted(self._declared)}")
        if set(self._pulls) != self._pulled:
            sys.exit(f"taji-plugin: it pulls {sorted(self._pulls)}; its taji-plugin.toml declares {sorted(self._pulled)}")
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

    def _greeted(self, hello):
        self.login = hello.get("login")
        self._desks = set(hello.get("desks") or [])
        self.records = hello.get("records") is True
        self.replay = hello.get("replay") is True

    async def _serve(self):
        reader = asyncio.StreamReader(limit=MAX_LINE + 1)
        await _stdin(reader)
        self._greeted(read_hello(await reader.readline()))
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
            self._unasked(msg)
        elif "subscribe" in msg and self._on_stream:
            self._resubscribe(id, msg["subscribe"]["subs"])
        elif "verb" in msg:
            return self._call(id, msg["verb"])
        elif "read" in msg and msg["read"]["product"] in self._reads:
            return self._run(id, self._reads[msg["read"]["product"]], msg["read"], wrap=lambda ok: ok if isinstance(ok, dict) else {"rows": ok})
        elif "check" in msg and self._check:
            return self._run(id, self._check, wrap=lambda _: {})
        elif "node" in msg:
            return self._pull(id, msg["node"])
        elif "desk" in msg:
            return self._desk(id, msg["desk"])
        elif "ended" in msg:
            return self._ended(id, msg["ended"])
        elif "park" in msg:
            return self._park(id, msg["park"])
        elif "seated" in msg:
            return self._seated(id, msg["seated"])
        else:
            unknown_kind(id, msg)

    def _unasked(self, msg):
        """A kernel line with no `id`: an ask's answer, a feed's or a scan's line; any other is ignored."""
        if "ask" in msg:
            self._answered(msg)
            return
        for key, lines in (("feed", self._feeds), ("bars", self._feeds), ("scan", self._scans)):
            n = msg.get(key)
            if isinstance(n, int):
                queue = lines.pop(n, None) if "end" in msg else lines.get(n)
                if queue is not None:
                    queue.put_nowait(msg)
                return

    def _answered(self, msg):
        """The kernel's answer to an `ask` of this plugin's: one that opens lines has their queue made before the
        next line is read."""
        asked = self._asking.get(msg.get("ask"))
        if asked is None or asked[0].done():
            return
        answer, opens = asked
        if "ok" in msg:
            ok = msg["ok"]
            if opens is None:
                answer.set_result(ok)
            elif not isinstance(ok, dict) or not isinstance(ok.get(opens), int):
                answer.set_exception(Refused(502, "bad_answer", f"the kernel's answer has no `{opens}`"))
            else:
                queue = asyncio.Queue()
                (self._scans if opens == "scan" else self._feeds)[ok[opens]] = queue
                answer.set_result((ok[opens], queue))
        elif "refusal" in msg:
            answer.set_exception(_refused(msg["refusal"]))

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
        opened = []
        _opened.set(opened)
        try:
            await self._on_stream(sub)
        except Exception as e:
            traceback.print_exception(e, file=sys.stderr)
            self.end(sub["sub"], 500, f"{type(e).__name__}: {e}"[:2000])
        finally:
            for lines in opened:
                lines.close()

    async def _call(self, id, verb):
        handler = self._verbs.get(verb["route"])
        if handler is None:
            send(_refusal(id, Refused(404, "no_verb", f"no [[kernel.verbs]] declares `{verb['route']}`")))
            return
        _calling.set(id)
        await self._run(id, handler, verb["args"], verb["bindings"])

    async def _pull(self, id, node):
        handler = self._pulls.get(node.get("path"))
        if handler is None:
            send(_refusal(id, Refused(404, "no_node", f"no pull answers the [[kernel.nodes]] path `{node.get('path')}`")))
            return
        await self._run(id, handler, {"path": node["path"], "bindings": node.get("bindings") or {}, "query": node.get("query") or {}})

    async def _desk(self, id, body):
        kind, desk = next(iter(body.items())) if isinstance(body, dict) and len(body) == 1 else (None, None)
        if kind not in ("made", "restored", "deleted") or not isinstance(desk, str):
            send({"id": id, "refusal": {"status": 400, "error": "bad_ask", "reason": "a `desk` call is {made | restored | deleted: <desk id>}"}})
            return
        async with self._moving:
            if kind == "deleted":
                self._desks.discard(desk)
            else:
                self._desks.add(desk)
            if self._on_desk:
                try:
                    await _invoke(self._on_desk, kind, desk)
                except Exception as e:
                    traceback.print_exception(e, file=sys.stderr)
            send({"id": id, "ok": None})

    async def _ended(self, id, body):
        if self._on_ended:
            try:
                await _invoke(self._on_ended, body)
            except Exception as e:
                traceback.print_exception(e, file=sys.stderr)
        send({"id": id, "ok": None})

    async def _park(self, id, park):
        async with self._seating:
            lane = self.automation(park.get("automation"))
            async with lane._between():
                if self._on_park:
                    try:
                        await _invoke(self._on_park, park)
                    except Exception as e:
                        traceback.print_exception(e, file=sys.stderr)
            send({"id": id, "ok": None})

    async def _seated(self, id, seated):
        async with self._seating:
            lane = self.automation(seated.get("automation"))
            lane.seated = seated
            async with lane._between():
                if self._on_seated:
                    try:
                        await _invoke(self._on_seated, _automation.Turn(lane), seated)
                    except Exception as e:
                        traceback.print_exception(e, file=sys.stderr)
            send({"id": id, "ok": None})

    async def _run(self, id, handler, *args, wrap=lambda ok: ok):
        try:
            ok = await _invoke(handler, *args)
        except Exception as e:
            send(_refusal(id, e, self._dir))
            return
        answer(id, lambda: wrap(ok))


def plugin(manifest=None):
    return Plugin(manifest)


from . import automation as _automation  # noqa: E402
from .automation import Decision, Lane  # noqa: E402, F401
