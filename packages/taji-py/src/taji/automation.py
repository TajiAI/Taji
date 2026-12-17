"""A plugin's `process` automation, `p.automation("<desk>/<name>")`: the Rust SDK's `Lane` (`packages/taji-rs/src/
automation.rs`), each ask naming the automation. Asks run inside a turn, `async with lane.turn() as t:`; a `park` waits
for the turn in progress to end, then reaches `@p.on_park` and is answered; a `seated` runs `@p.on_seated` in a turn
of its own. An answer's shape is the kernel's JSON as it is, and each refusal raises `taji.Refused` by its word
(`403 lane`, `409 side`, `409 held`, `409 parked`, `400 bad_ask`, `409 replaced`, the door's).

    d = taji.Decision(next_id(), "buy").order(order)
    async with lane.turn() as t:
        decided = await t.decide(d)
        for intent in decided.unplaced():
            await t.place(intent)

A place names an intent of a `Decided` alone: `decide` records the decision and its intent ids under
`taji-sdk/<hex of desk/name>/` in `HOME` before it asks, and each place answered is marked there, so a restarted
plugin sends them again from `lane.pending()`: the kernel answers the first stamp and places nothing twice.
`lane.feed()` resumes after the last fact it yielded, its cursor kept in the same directory. The kernel holds one
fact feed and one bars feed a row: its next ends the one before `409 replaced`."""

import asyncio
import contextlib
import json
import os
import sys
import uuid

from . import Feed, Refused


def _hex(text):
    return text.encode().hex()


class Decision:
    """A decision to make before any of its orders is placed: its id, the plugin's own, names it across restarts."""

    def __init__(self, id, decision, detail=None):
        self.id = id
        self.decision = decision
        self.detail = detail
        # Each `{decision, intent, order}`, `order` the kernel's `OrderKind` JSON.
        self.intents = []
        # The intent ids a place was answered for.
        self.placed = []

    def order(self, order):
        """`order` under a new intent id; returns the decision."""
        self.intents.append({"decision": self.id, "intent": str(uuid.uuid4()), "order": order})
        return self

    @property
    def intent_ids(self):
        return [i["intent"] for i in self.intents]

    def _json(self):
        return {"id": self.id, "decision": self.decision, "detail": self.detail, "intents": self.intents, "placed": self.placed}

    @classmethod
    def _of(cls, kept):
        d = cls(kept["id"], kept["decision"], kept.get("detail"))
        d.intents = kept["intents"]
        d.placed = kept.get("placed", [])
        return d


class Decided:
    """A decision the kernel stamped at `at`: only its intents can be placed."""

    def __init__(self, decision, at):
        self.decision = decision
        self.at = at

    @property
    def id(self):
        return self.decision.id

    @property
    def intents(self):
        return self.decision.intents

    def unplaced(self):
        """The intents no place was answered for when it was decided."""
        return [i for i in self.decision.intents if i["intent"] not in self.decision.placed]


class _Store:
    """A lane's decisions and feed cursor on disk: `decisions/<hex id>.json` and `cursor.json`, each replaced whole."""

    def __init__(self, dir):
        self.dir = dir

    def decision(self, id):
        return os.path.join(self.dir, "decisions", f"{_hex(id)}.json")

    @staticmethod
    def read(path):
        try:
            with open(path, "rb") as f:
                return json.load(f)
        except (OSError, ValueError):
            return None

    @staticmethod
    def write(path, value):
        os.makedirs(os.path.dirname(path), exist_ok=True)
        tmp = os.path.splitext(path)[0] + ".tmp"
        with open(tmp, "w", encoding="utf-8") as f:
            json.dump(value, f, separators=(",", ":"))
            f.flush()
            os.fsync(f.fileno())
        os.replace(tmp, path)

    def record(self, d):
        """`d` as recorded: the record kept for its id where its intents are `d`'s, else `d` written now."""
        path = self.decision(d.id)
        kept = self.read(path)
        if kept is not None:
            if kept["intents"] == d.intents:
                return Decision._of(kept)
            raise Refused(409, "decision", f"decision {d.id} is recorded with other intents: send it from lane.pending(), or lane.forget it")
        try:
            self.write(path, d._json())
        except OSError as e:
            raise Refused(500, "disk", f"its decision's record: {e}") from None
        return Decision._of(d._json())

    def placed(self, id, intent):
        """`intent` of decision `id` placed; the record goes once all are."""
        path = self.decision(id)
        kept = self.read(path)
        if kept is None:
            return
        if intent not in kept["placed"]:
            kept["placed"].append(intent)
        if all(i["intent"] in kept["placed"] for i in kept["intents"]):
            os.remove(path)
        else:
            self.write(path, kept)

    def pending(self):
        try:
            names = os.listdir(os.path.join(self.dir, "decisions"))
        except OSError:
            return []
        kept = [self.read(os.path.join(self.dir, "decisions", n)) for n in names if n.endswith(".json")]
        return sorted((Decision._of(k) for k in kept if k is not None), key=lambda d: d.id)

    def cursor(self):
        return self.read(os.path.join(self.dir, "cursor.json"))

    def keep(self, mark):
        self.write(os.path.join(self.dir, "cursor.json"), mark)


class Lane:
    """One `process` automation's asks, feeds and decisions."""

    def __init__(self, plugin, automation):
        self._plugin = plugin
        self.automation = automation
        home = os.environ.get("HOME") or os.getcwd()
        self._store = _Store(os.path.join(home, "taji-sdk", _hex(automation or "")))
        # The last `seated` the kernel told it.
        self.seated = None
        self._turn = asyncio.Lock()
        # Parks and seats waiting for the turn: no new turn starts meanwhile.
        self._waiting = 0
        self._left = asyncio.Event()
        self._left.set()

    @contextlib.asynccontextmanager
    async def turn(self):
        """One turn, `async with lane.turn() as t:`: a `park` waits for it to end. One runs at a time."""
        while self._waiting:
            await self._left.wait()
        async with self._turn:
            yield Turn(self)

    @contextlib.asynccontextmanager
    async def _between(self):
        """Once the turn in progress has ended, ahead of any turn not begun."""
        self._waiting += 1
        self._left.clear()
        try:
            async with self._turn:
                yield
        finally:
            self._waiting -= 1
            if not self._waiting:
                self._left.set()

    def pending(self):
        """Each decision recorded and not all placed, as it was first decided: decide it again, then place its
        `unplaced()`."""
        return self._store.pending()

    def forget(self, id):
        """Decision `id`'s record dropped: a decision the plugin abandons."""
        with contextlib.suppress(FileNotFoundError):
            os.remove(self._store.decision(id))

    def feed(self):
        """The row's own facts after the last one this lane yielded, each `{at, fact}`, the cursor kept before it is
        yielded: `async with lane.feed() as facts: async for fed in facts`. A cursor the journal moved under ends it
        `409 cursor`: read `t.facts()` and `feed_after` its `through`."""
        return self.feed_after(self._store.cursor())

    def feed_after(self, after):
        """The row's own facts after `after`, a mark `{n, at}` (None: the stream's start)."""
        return FactFeed(self, lambda: self._ask("feed", {"after": after}, opens="feed"))

    def bars(self, symbol, timeframe, from_=None):
        """`symbol`'s (`equity:SPY`) bars at `timeframe`, warmed from the store from `from_`, where the row reads bars:
        each line `{bar, forming, lag_ms}` or `{state, why}`."""
        body = {"symbol": symbol, "timeframe": timeframe}
        if from_ is not None:
            body["from"] = from_
        return Feed(self._plugin, lambda: self._ask("bars", body, opens="bars"))

    async def _ask(self, kind, body, opens=None):
        return await self._plugin.ask(kind, {**body, "automation": self.automation}, opens=opens)


class FactFeed(Feed):
    """The row's facts from `Lane.feed`, each `{at, fact}` kept as the cursor before it is yielded."""

    def __init__(self, lane, opening):
        super().__init__(lane._plugin, opening)
        self._lane = lane

    async def __anext__(self):
        fed = await super().__anext__()
        try:
            self._lane._store.keep(fed["at"])
        except OSError as e:
            print(f"taji: the feed's cursor was not kept: a restart yields this fact again ({e})", file=sys.stderr)
        return {"at": fed["at"], "fact": fed["fact"]}


class Turn:
    """A lane's asks inside one turn."""

    def __init__(self, lane):
        self.lane = lane

    async def decide(self, d):
        """Journals `d` at the kernel's clock before any of its orders is placed, its record kept first: sent again,
        it answers the first stamp. `409 decision` for an id recorded with other intents."""
        d = self.lane._store.record(d)
        ok = await self.lane._ask("decide", {"id": d.id, "intents": d.intent_ids, "decision": d.decision, "detail": d.detail})
        return Decided(d, ok["at"])

    async def place(self, intent):
        """Places `intent`, one of a `Decided`; one placed already is answered as it was. Once answered it is marked
        placed in its record."""
        placed = await self.lane._ask("place", {"decision": intent["decision"], "intent": intent["intent"], "order": intent["order"]})
        try:
            self.lane._store.placed(intent["decision"], intent["intent"])
        except OSError as e:
            print(f"taji: {intent['intent']} is placed but not marked so: a restart sends it again ({e})", file=sys.stderr)
        return placed

    async def cancel(self, intent):
        """Cancels the row's own `intent`."""
        return await self.lane._ask("cancel", {"intent": intent})

    async def reprice(self, intent, price, at=None):
        """Reprices the row's own `intent`, its entry, or with `at`, `(tranche, "take" | "stop")`, a tranche's leg."""
        body = {"intent": intent, "price": str(price)}
        if at is not None:
            body["at"] = list(at)
        return await self.lane._ask("reprice", body)

    async def policy(self, policy):
        """Journals the row's discrepancy policy, the kernel's `DiscrepancyPolicy` JSON."""
        await self.lane._ask("policy", {"policy": policy})

    async def facts(self):
        """What the row stands on in its account now: `{positions, working, claims, unowned, through}`."""
        return await self.lane._ask("facts", {})

    async def sight(self):
        """The venue's positions on the row's listed underlyings: `{listed_at, positions}`."""
        return await self.lane._ask("sight", {})
