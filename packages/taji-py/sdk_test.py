"""`python -I packages/taji-py/sdk_test.py`: each call the SDK makes and hears past a read and a stream, the Rust SDK's
verbs under their Python names, against a kernel played line by line in one event loop; and one plugin booted as Taji
runs it. No order is placed: the asks are answered here."""

import asyncio
import json
import os
import subprocess
import sys
import tempfile
import threading
import unittest

SRC = os.path.join(os.path.dirname(os.path.abspath(__file__)), "src")
sys.path.insert(0, SRC)

import taji  # noqa: E402

MANIFEST = 'id = "acme"\nversion = "0.1.0"\n\n[process]\nrun = ["main.py"]\npython = {}\n'
VERB = '\n[[kernel.verbs]]\nroute = "acme/go"\n'
PULL = '\n[[kernel.nodes]]\npath = "desk/{desk}/acme/levels"\n'


def manifest(extra=""):
    d = tempfile.mkdtemp(prefix="taji-py-")
    path = os.path.join(d, "taji-plugin.toml")
    with open(path, "w") as f:
        f.write(MANIFEST + extra)
    return path


def verb(id, args=None):
    return {"id": id, "verb": {"route": "acme/go", "args": args or {}, "bindings": {"desk": "D1"}, "by": "agent"}}


class Kernel:
    """The kernel's side of one plugin: `line` hands it a line as its loop does, `sent` is every line it sent."""

    def __init__(self, p):
        self.p = p
        self.sent = []
        self.tasks = []
        self.answered = set()

    def line(self, msg):
        work = self.p._dispatch(msg)
        if work:
            self.tasks.append(asyncio.ensure_future(work))

    async def said(self, test, n=1):
        """The first `n` lines sent that pass `test`, once they are."""
        for _ in range(1000):
            found = [m for m in self.sent if test(m)]
            if len(found) >= n:
                return found[:n]
            await asyncio.sleep(0)
        raise AssertionError(f"never sent; sent {self.sent}")

    async def asked(self, kind):
        """The first ask of `kind` sent and not yet answered, once it is."""
        return (await self.said(lambda m: kind in m and "ask" in m and m["ask"] not in self.answered))[0]

    async def answer(self, kind, ok):
        asked = await self.asked(kind)
        self.answered.add(asked["ask"])
        self.line({"ask": asked["ask"], "ok": ok})
        return asked

    async def done(self):
        await asyncio.gather(*self.tasks)


def play(p, scene):
    """`scene(kernel)` run in one event loop with what the plugin sends collected."""

    async def main():
        k = Kernel(p)
        taji._sink.set(k.sent)
        await scene(k)
        return k.sent

    return asyncio.run(main())


class Hooks(unittest.TestCase):
    def test_a_pull_answers_its_node_and_a_path_it_does_not_pull_is_404(self):
        p = taji.plugin(manifest(PULL))

        @p.pull("desk/{desk}/acme/levels")
        def levels(read):
            return {"desk": read["bindings"]["desk"], "q": read["query"].get("n")}

        node = {"path": "desk/{desk}/acme/levels", "bindings": {"desk": "D1"}, "query": {"n": "2"}}
        self.assertEqual(p.handle(json.dumps({"id": 3, "node": node})), [{"id": 3, "ok": {"desk": "D1", "q": "2"}}])
        other = p.handle(json.dumps({"id": 4, "node": {**node, "path": "desk/{desk}/acme/other"}}))
        self.assertEqual(other[0]["refusal"]["error"], "no_node")

    def test_it_refuses_to_start_when_its_pulls_are_not_its_declared_nodes(self):
        p = taji.plugin(manifest(PULL))
        with self.assertRaisesRegex(SystemExit, r"it pulls \[\]; its taji-plugin.toml declares \['desk/\{desk\}/acme/levels'\]"):
            p.run()

    def test_desk_moves_are_told_in_order_and_move_the_list(self):
        p = taji.plugin(manifest())
        told = []

        @p.on_desk
        async def moved(kind, desk):
            told.append((kind, desk, p.desks))

        async def scene(k):
            p._greeted({"hello": taji.PROTOCOL, "desks": ["D1"], "records": True})
            k.line({"id": 1, "desk": {"made": "D2"}})
            k.line({"id": 2, "desk": {"deleted": "D1"}})
            k.line({"id": 3, "desk": {"moved": "D3"}})
            await k.done()

        sent = play(p, scene)
        self.assertEqual((p.records, p.replay), (True, False))
        self.assertEqual(told, [("made", "D2", ["D1", "D2"]), ("deleted", "D1", ["D2"])])
        self.assertEqual(sent[:2], [{"id": 1, "ok": None}, {"id": 2, "ok": None}])
        self.assertEqual(sent[2]["refusal"]["error"], "bad_ask")

    def test_a_childs_end_reaches_on_ended_and_is_answered_null(self):
        p = taji.plugin(manifest())
        ended = []
        p.on_ended(ended.append)
        body = {"child": "1", "status": 0, "why": None}
        self.assertEqual(p.handle(json.dumps({"id": 9, "ended": body})), [{"id": 9, "ok": None}])
        self.assertEqual(ended, [body])

    def test_what_it_says_unasked_is_one_line_each(self):
        p = taji.plugin(manifest(VERB))

        @p.verb("acme/go")
        def go(args, bindings):
            p.changed("desk/D1/acme/levels")
            p.field("desk/D1", "levels", {"watching": True})
            p.event("Levels moved", words="SPY crossed 600", node="desk/D1")
            p.notice("Levels moved")
            p.search("D1", ["gamma levels"], found="2 levels")
            p.busy(["backfill"])
            return {}

        self.assertEqual(
            p.handle(json.dumps(verb(1)))[:-1],
            [
                {"changed": {"path": "desk/D1/acme/levels"}},
                {"field": {"node": "desk/D1", "key": "levels", "value": {"watching": True}}},
                {"event": {"title": "Levels moved", "words": "SPY crossed 600", "node": "desk/D1", "notice": False}},
                {"event": {"title": "Levels moved", "words": None, "node": None, "notice": True}},
                {"search": {"desk": "D1", "texts": ["gamma levels"], "found": "2 levels"}},
                {"busy": {"items": ["backfill"]}},
            ],
        )


class Asks(unittest.TestCase):
    def test_get_with_rows_asks_for_them_decoded(self):
        p = taji.plugin(manifest(VERB))
        got = {}

        @p.verb("acme/go")
        async def go(args, bindings):
            got["ok"] = await p.get("bars", "symbols=equity:SPY", rows=True)
            return {}

        async def scene(k):
            k.line(verb(1))
            asked = await k.answer("get", {"rows": [{"close": "1"}], "knowable_utc": 5})
            await k.done()
            self.assertEqual(asked["get"], {"product": "bars", "query": "symbols=equity:SPY", "rows": True})

        play(p, scene)
        self.assertEqual(got["ok"], {"rows": [{"close": "1"}], "knowable_utc": 5})

    def test_a_delayed_chains_page_says_how_late_it_runs(self):
        p = taji.plugin(manifest(VERB))
        got = {}

        @p.verb("acme/go")
        async def go(args, bindings):
            got["delay_s"] = (await p.get("chains", "symbols=index:$SPX", rows=True)).get("delay_s")
            return {}

        async def scene(k):
            k.line(verb(1))
            await k.answer("get", {"rows": [], "knowable_utc": 5, "spot": "6000", "delay_s": 900})
            await k.done()

        play(p, scene)
        self.assertEqual(got["delay_s"], 900)

    def test_a_feed_yields_its_frames_a_gap_folded_until_its_end(self):
        p = taji.plugin(manifest(VERB))
        frames = []
        ended = {}

        @p.verb("acme/go")
        async def go(args, bindings):
            async with p.feed("trades", "symbols=equity:SPY") as feed:
                async for frame in feed:
                    frames.append(frame)
            ended["end"] = feed.ended
            return {}

        async def scene(k):
            k.line(verb(1))
            asked = await k.answer("stream", {"feed": 4})
            self.assertEqual(asked["stream"], {"product": "trades", "query": "symbols=equity:SPY"})
            k.line({"feed": 4, "seq": 1, "knowable_utc": 1, "knowable_ms": 1000, "rows": [{"p": 1}]})
            k.line({"feed": 4, "gap": {"from_seq": 2, "to_seq": 3}})
            k.line({"feed": 4, "gap": {"from_seq": 4, "to_seq": 6}})
            k.line({"feed": 4, "seq": 7, "knowable_utc": 2, "knowable_ms": 2000, "rows": [{"p": 2}]})
            k.line({"feed": 4, "end": {"status": 403, "error": "plan", "reason": "no plan"}})
            await k.done()
            self.assertFalse([m for m in k.sent if "unsubscribe" in m])

        play(p, scene)
        self.assertEqual(frames[0], {"seq": 1, "knowable_utc": 1, "knowable_ms": 1000, "rows": [{"p": 1}]})
        self.assertEqual(frames[1]["gap"], {"from_seq": 2, "to_seq": 6})
        self.assertEqual((ended["end"].status, ended["end"].error), (403, "plan"))

    def test_a_feed_left_early_unsubscribes(self):
        p = taji.plugin(manifest(VERB))

        @p.verb("acme/go")
        async def go(args, bindings):
            async with p.feed("depth", "symbols=equity:SPY&every=1") as feed:
                async for frame in feed:
                    return frame

        async def scene(k):
            k.line(verb(1))
            await k.answer("stream", {"feed": 2})
            k.line({"feed": 2, "seq": 1, "knowable_utc": 1, "knowable_ms": 1000, "rows": []})
            await k.done()
            [gone] = await k.said(lambda m: "unsubscribe" in m)
            self.assertEqual(gone["unsubscribe"], {"feed": 2})

        play(p, scene)

    def test_a_scan_takes_its_frames_asks_more_and_ends_with_what_is_missing(self):
        p = taji.plugin(manifest(VERB))
        frames = []
        missing = {}

        @p.verb("acme/go")
        async def go(args, bindings):
            async with p.scan("chains", ["equity:SPY", "equity:QQQ"], 1791470000, from_=1791000000, credit=2) as scan:
                async for frame in scan:
                    frames.append(frame["seq"])
            missing["m"] = scan.missing
            return {}

        miss = [{"product": "chains", "symbol": "equity:QQQ", "timeframe": None, "error": {}, "status": 409}]

        async def scene(k):
            k.line(verb(1))
            asked = await k.answer("scan", {"scan": 6})
            self.assertEqual(asked["scan"], {"product": "chains", "symbols": ["equity:SPY", "equity:QQQ"], "at": 1791470000, "from": 1791000000, "credit": 2})
            k.line({"scan": 6, "seq": 1, "symbol": "equity:SPY", "knowable_utc": 1791470000, "rows": []})
            [more] = await k.said(lambda m: "more" in m)
            self.assertEqual(more, {"more": {"scan": 6, "credit": 1}})
            k.line({"scan": 6, "end": None, "missing": miss})
            await k.done()
            self.assertFalse([m for m in k.sent if "stop" in m])

        play(p, scene)
        self.assertEqual(frames, [1])
        self.assertEqual(missing["m"], miss)

    def test_a_scan_left_early_stops_and_its_credit_is_held_to_16(self):
        p = taji.plugin(manifest(VERB))
        with self.assertRaisesRegex(taji.Refused, "a scan's credit is 1 to 16, not 17"):
            p.scan("bars", ["equity:SPY"], 1, credit=17)

        @p.verb("acme/go")
        async def go(args, bindings):
            async with p.scan("bars", ["equity:SPY"], 1, timeframe="1m") as scan:
                async for _ in scan:
                    return {}

        async def scene(k):
            k.line(verb(1))
            await k.answer("scan", {"scan": 1})
            k.line({"scan": 1, "seq": 1, "symbol": "equity:SPY", "knowable_utc": 1, "rows": []})
            await k.done()
            self.assertEqual((await k.said(lambda m: "stop" in m))[0], {"stop": {"scan": 1}})

        play(p, scene)

    def test_held_lists_the_stores_rows(self):
        p = taji.plugin(manifest(VERB))
        row = {"dataset": "chains:alpaca:equity:SPY", "product": "chains", "symbol": "equity:SPY", "spans": [], "rows": 2}

        @p.verb("acme/go")
        async def go(args, bindings):
            return await p.held("chains", ["equity:SPY"])

        async def scene(k):
            k.line(verb(1))
            asked = await k.answer("held", {"rows": [row]})
            await k.done()
            self.assertEqual(asked["held"], {"product": "chains", "symbols": ["equity:SPY"]})

        self.assertEqual(play(p, scene)[-1], {"id": 1, "ok": [row]})

    def test_buy_names_the_call_it_runs_in_and_is_refused_outside_one(self):
        p = taji.plugin(manifest(VERB))

        @p.verb("acme/go")
        async def go(args, bindings):
            return await p.buy("bars", {"symbols": "future:ESZ26", "timeframe": "1m"}, quote=True)

        async def scene(k):
            k.line(verb(12))
            asked = await k.answer("buy", {"fetched": {"cost_usd": "0.25"}})
            await k.done()
            self.assertEqual(asked["buy"], {"call": 12, "product": "bars", "query": {"symbols": "future:ESZ26", "timeframe": "1m"}, "dry_run": True})
            with self.assertRaisesRegex(taji.Refused, "a buy runs only inside a verb call"):
                await p.buy("bars")

        self.assertEqual(play(p, scene)[-1], {"id": 12, "ok": {"cost_usd": "0.25"}})

    def test_child_asks_for_a_program_reaching_no_host_by_default(self):
        p = taji.plugin(manifest(VERB))

        @p.verb("acme/go")
        async def go(args, bindings):
            return await p.child(["code/tool", "scan"], read=["data/in"])

        async def scene(k):
            k.line(verb(1))
            asked = await k.answer("child", {"child": "1", "dir": "../children/1"})
            await k.done()
            self.assertEqual(asked["child"], {"argv": ["code/tool", "scan"], "read": ["data/in"], "write": [], "env": {}, "net": "none"})

        self.assertEqual(play(p, scene)[-1], {"id": 1, "ok": {"child": "1", "dir": "../children/1"}})

    def test_a_refused_ask_raises_the_kernels_refusal(self):
        p = taji.plugin(manifest(VERB))

        @p.verb("acme/go")
        async def go(args, bindings):
            return await p.held("bars")

        async def scene(k):
            k.line(verb(1))
            asked = await k.asked("held")
            k.line({"ask": asked["ask"], "refusal": {"status": 403, "error": "not_granted", "reason": "acme reads no bars"}})
            await k.done()

        self.assertEqual(play(p, scene)[-1], {"id": 1, "refusal": {"status": 403, "error": "not_granted", "reason": "acme reads no bars"}})


class Automations(unittest.TestCase):
    def setUp(self):
        self.home = os.environ.get("HOME")
        os.environ["HOME"] = tempfile.mkdtemp(prefix="taji-py-home-")

    def tearDown(self):
        os.environ["HOME"] = self.home

    def test_propose_check_hold_and_release(self):
        p = taji.plugin(manifest(VERB))
        proposal = {"desk": "D1", "name": "dip", "account": "taji_sim", "runner": "process", "params": {}}

        @p.verb("acme/go")
        async def go(args, bindings):
            return [
                await p.propose(proposal),
                await p.check_proposal(proposal),
                await p.hold("D1/dip", "news"),
                await p.release("D1/dip"),
            ]

        async def scene(k):
            k.line(verb(1))
            self.assertEqual((await k.answer("propose", {"key": "seat:D1/acme/dip", "state": "proposed", "digest": "d"}))["propose"], proposal)
            self.assertEqual((await k.answer("check", {"refusals": [{"error": "side", "reason": "live"}]}))["check"], proposal)
            self.assertEqual((await k.answer("hold", {"cancels": []}))["hold"], {"automation": "D1/dip", "reason": "news"})
            self.assertEqual((await k.answer("release", {"released": True}))["release"], {"automation": "D1/dip"})
            await k.done()

        self.assertEqual(
            play(p, scene)[-1]["ok"],
            [{"key": "seat:D1/acme/dip", "state": "proposed", "digest": "d"}, [{"error": "side", "reason": "live"}], {"cancels": []}, True],
        )

    def test_a_decision_is_journaled_before_it_is_asked_and_its_places_marked(self):
        p = taji.plugin(manifest(VERB))
        lane = p.automation("D1/dip")
        order = {"limit": {"symbol": "equity:SPY", "qty": "1", "price": "500"}}
        d = taji.Decision("0001", "buy").order(order).order(order)
        [first, second] = d.intent_ids

        @p.verb("acme/go")
        async def go(args, bindings):
            async with lane.turn() as t:
                decided = await t.decide(d)
                self.assertEqual([i["intent"] for i in lane.pending()[0].intents], [first, second])
                await t.place(decided.unplaced()[0])
            return decided.at

        async def scene(k):
            k.line(verb(1))
            asked = await k.answer("decide", {"at": "2026-12-15T15:00:00Z"})
            self.assertEqual(asked["decide"], {"id": "0001", "intents": [first, second], "decision": "buy", "detail": None, "automation": "D1/dip"})
            asked = await k.answer("place", {"intent_id": first, "outcome": {"Accepted": {"intent_id": first}}, "held": False})
            self.assertEqual(asked["place"], {"decision": "0001", "intent": first, "order": order, "automation": "D1/dip"})
            await k.done()

        self.assertEqual(play(p, scene)[-1], {"id": 1, "ok": "2026-12-15T15:00:00Z"})
        # A restart reads it again: its second intent unplaced.
        again = taji.plugin(manifest(VERB)).automation("D1/dip")
        [pending] = again.pending()
        self.assertEqual((pending.id, pending.placed), ("0001", [first]))
        with self.assertRaisesRegex(taji.Refused, "recorded with other intents"):
            again._store.record(taji.Decision("0001", "buy").order(order))
        again.forget("0001")
        self.assertEqual(again.pending(), [])

    def test_a_turns_other_asks_name_the_automation(self):
        p = taji.plugin(manifest(VERB))
        lane = p.automation("D1/dip")

        @p.verb("acme/go")
        async def go(args, bindings):
            async with lane.turn() as t:
                await t.cancel("i1")
                await t.reprice("i1", "501.5", at=(0, "take"))
                await t.policy({"mode": "hold"})
                await t.facts()
                await t.sight()
            return {}

        async def scene(k):
            k.line(verb(1))
            for kind, body in [
                ("cancel", {"intent": "i1"}),
                ("reprice", {"intent": "i1", "price": "501.5", "at": [0, "take"]}),
                ("policy", {"policy": {"mode": "hold"}}),
                ("facts", {}),
                ("sight", {}),
            ]:
                self.assertEqual((await k.answer(kind, {}))[kind], {**body, "automation": "D1/dip"})
            await k.done()

        play(p, scene)

    def test_the_fact_feed_keeps_its_cursor_and_resumes_after_it(self):
        p = taji.plugin(manifest(VERB))
        lane = p.automation("D1/dip")
        mark = {"n": 1, "at": "2026-12-15T15:00:00Z"}

        @p.verb("acme/go")
        async def go(args, bindings):
            async with lane.feed() as facts:
                async for fed in facts:
                    return fed

        async def scene(k):
            k.line(verb(1))
            self.assertEqual((await k.answer("feed", {"feed": 3}))["feed"], {"after": None, "automation": "D1/dip"})
            k.line({"feed": 3, "at": mark, "fact": {"Fill": {}}})
            await k.done()
            k.line(verb(2))
            self.assertEqual((await k.answer("feed", {"feed": 5}))["feed"], {"after": mark, "automation": "D1/dip"})
            k.line({"feed": 5, "end": {"status": 409, "error": "replaced", "reason": "another feed"}})
            await k.done()

        sent = play(p, scene)
        self.assertIn({"id": 1, "ok": {"at": mark, "fact": {"Fill": {}}}}, sent)
        self.assertIn({"id": 2, "ok": None}, sent)

    def test_bars_yield_each_line(self):
        p = taji.plugin(manifest(VERB))
        lane = p.automation("D1/dip")

        @p.verb("acme/go")
        async def go(args, bindings):
            async with lane.bars("equity:SPY", "1m", from_=100) as bars:
                async for line in bars:
                    return line

        async def scene(k):
            k.line(verb(1))
            asked = await k.answer("bars", {"bars": 7})
            self.assertEqual(asked["bars"], {"symbol": "equity:SPY", "timeframe": "1m", "from": 100, "automation": "D1/dip"})
            k.line({"bars": 7, "bar": {"close": "1"}, "forming": False, "lag_ms": 5})
            await k.done()

        self.assertEqual(play(p, scene)[-2:], [{"ask": 1, "unsubscribe": {"feed": 7}}, {"id": 1, "ok": {"bar": {"close": "1"}, "forming": False, "lag_ms": 5}}])

    def test_a_park_waits_for_the_turn_and_a_seat_runs_in_one(self):
        p = taji.plugin(manifest(VERB))
        heard = []
        lane = p.automation("D1/dip")
        gate = asyncio.Event()

        @p.on_park
        def parked(park):
            heard.append(("park", park["automation"]))

        @p.on_seated
        async def seated(turn, seat):
            heard.append(("seated", turn.lane is lane, lane.seated["key"]))

        @p.verb("acme/go")
        async def go(args, bindings):
            async with lane.turn():
                heard.append("turn")
                await gate.wait()
                heard.append("turn over")
            return {}

        async def scene(k):
            k.line(verb(1))
            while "turn" not in heard:
                await asyncio.sleep(0)
            k.line({"id": 2, "park": {"deadline_ms": 30000, "automation": "D1/dip"}})
            for _ in range(20):
                await asyncio.sleep(0)
            self.assertNotIn({"id": 2, "ok": None}, k.sent)
            gate.set()
            await k.done()
            k.line({"id": 3, "seated": {"key": "seat:D1/acme/dip", "automation": "D1/dip"}})
            await k.done()

        sent = play(p, scene)
        self.assertEqual(heard, ["turn", "turn over", ("park", "D1/dip"), ("seated", True, "seat:D1/acme/dip")])
        self.assertEqual([m for m in sent if m.get("id") in (2, 3)], [{"id": 2, "ok": None}, {"id": 3, "ok": None}])


class Booted(unittest.TestCase):
    def test_the_hellos_desks_records_and_replay_are_the_plugins(self):
        d = os.path.dirname(manifest(VERB))
        main = os.path.join(d, "main.py")
        with open(main, "w") as f:
            f.write(
                "import taji\np = taji.plugin()\n\n"
                "@p.verb('acme/go')\ndef go(args, bindings):\n    return {'desks': p.desks, 'records': p.records, 'replay': p.replay}\n\n"
                "p.on_desk(lambda kind, desk: print('told', kind, desk))\n"
                "p.run()\n"
            )
        lines = [
            {"hello": taji.PROTOCOL, "taji": "0.4.0", "desks": ["D2", "D1"], "records": True, "replay": True},
            {"id": 1, "desk": {"made": "D3"}},
            verb(2),
        ]
        boot = os.path.join(SRC, "boot.py")
        child = subprocess.Popen(
            [sys.executable, "-I", "-u", "-B", boot, main],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )
        killer = threading.Timer(60, child.kill)
        killer.start()
        try:
            child.stdin.write("".join(json.dumps(m) + "\n" for m in lines))
            child.stdin.flush()
            # A closed stdin ends the plugin with its calls unanswered: it stays open until both are answered.
            sent = [json.loads(child.stdout.readline())]
            while {m.get("id") for m in sent} < {"acme", 1, 2}:
                line = child.stdout.readline()
                self.assertTrue(line, f"stdout ended at {sent}")
                sent.append(json.loads(line))
            child.stdin.close()
            stderr = child.stderr.read()
            self.assertEqual(child.wait(), 0, stderr)
        finally:
            killer.cancel()
            child.kill()
            child.wait()
        self.assertEqual(sent[0], {"hello": taji.PROTOCOL, "id": "acme", "version": "0.1.0"})
        self.assertIn({"id": 1, "ok": None}, sent)
        self.assertIn({"id": 2, "ok": {"desks": ["D1", "D2", "D3"], "records": True, "replay": True}}, sent)
        self.assertIn("told made D3", stderr)


if __name__ == "__main__":
    unittest.main()
