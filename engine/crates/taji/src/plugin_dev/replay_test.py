"""`python -I replay_test.py`: replay.py's schedule and book on a three-line recording (no kernel, no SDK)."""

import importlib.util
import os
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location("replay", os.path.join(HERE, "replay.py"))
replay = importlib.util.module_from_spec(spec)
spec.loader.exec_module(replay)

# Loop 0 plays a at 1205, b at 1220, c at 1250; loop 1 at 1265, 1280, 1310.
LINES = [
    {"at": 1205, "rows": [{"side": "bid", "level": 0, "price": "1", "ts_event": "1000000000000"}]},
    {"at": 1220, "rows": [{"side": "bid", "level": 0, "price": "2"}]},
    {"at": 1250, "rows": [{"side": "bid", "level": 0, "price": "3"}]},
]
REC = {
    "item": "index:$T",
    "anchor": 1200,
    "period": 60,
    "bars": {
        "1m": {1200: {"ts_utc": 1200, "open": "1", "high": "2", "low": "1", "close": "2"}},
        "1s": {1205: {"ts_utc": 1205, "open": "1", "high": "1", "low": "1", "close": "1"}},
    },
    "live": {"depth": LINES, "chains": []},
}


def ev(action, oid=None, ts="0", **kw):
    return {"action": action, "ts_event": ts, **({"order_id": oid} if oid else {}), **kw}


def add(oid, side, price, size, ts):
    return ev("add", oid, ts, side=side, price=price, size=size)


# Loop 0: the book opens at 1205, changes at 1220 and 1250.
BOOK = [
    {"at": 1205, "rows": [], "orders": [ev("clear"), add("1", "bid", "10", "5", "300"), add("2", "ask", "11", "4", "100")]},
    {"at": 1220, "rows": [], "orders": [
        ev("reduce", "1", size="2"), ev("modify", "2", "400", side="ask", price="11", size="6"),
        ev("modify", "1", "500", side="bid", price="9", size="3"), ev("fill", "2", size="1"), ev("gap"), ev("nothing"),
    ]},
    {"at": 1250, "rows": [], "orders": [ev("reduce", "1", size="3"), ev("remove", "9"), add("3", "bid", "8", "1", "700")]},
]
ORDERS = {**REC, "live": {"depth": BOOK, "chains": []}}


def prices(plays):
    return [(shift, line["rows"][0]["price"]) for shift, line in plays]


class Replay(unittest.TestCase):
    def test_loop_instant_repeats_the_recording(self):
        self.assertEqual([replay.loop_instant(REC, w) for w in (1200, 1259, 1260, 1335)], [1200, 1259, 1200, 1215])

    def test_due_in_loop_0_and_loop_1(self):
        self.assertEqual(prices(replay.due(REC, "depth", 1200, 1230)), [(0, "1"), (0, "2")])
        self.assertEqual(prices(replay.due(REC, "depth", 1230, 1260)), [(0, "3")])
        self.assertEqual(prices(replay.due(REC, "depth", 1260, 1290)), [(60, "1"), (60, "2")])
        self.assertEqual(prices(replay.due(REC, "depth", 1290, 1320)), [(60, "3")])

    def test_due_is_whole_across_loops_and_across_a_split(self):
        whole = prices(replay.due(REC, "depth", 1200, 1330))
        self.assertEqual(whole, [(0, "1"), (0, "2"), (0, "3"), (60, "1"), (60, "2"), (60, "3"), (120, "1")])
        split = prices(replay.due(REC, "depth", 1200, 1255)) + prices(replay.due(REC, "depth", 1255, 1330))
        self.assertEqual(split, whole)

    def test_a_line_passed_before_the_sub_opened_waits_for_the_next_loop(self):
        self.assertEqual(prices(replay.due(REC, "depth", 1235, 1250)), [])
        self.assertEqual(prices(replay.due(REC, "depth", 1235, 1290)), [(0, "3"), (60, "1"), (60, "2")])
        self.assertEqual(replay.next_wall(REC, "depth", 1235), 1250)
        self.assertEqual(replay.next_wall(REC, "depth", 1251), 1265)

    def test_depth_read_before_the_first_line_is_the_last_and_between_lines_the_newest(self):
        def price(now):
            return replay.book(REC, "depth", now)["rows"][0]["price"]

        self.assertEqual(price(1202), "3")
        self.assertEqual(price(1205), "1")
        self.assertEqual(price(1219), "1")
        self.assertEqual(price(1225), "2")
        self.assertEqual(price(1255), "3")
        # Loop 1's 1262 is the recorded 1202 again.
        self.assertEqual(price(1262), "3")
        self.assertEqual(price(1285), "2")

    def test_no_line_with_rows_is_no_book(self):
        self.assertIsNone(replay.book(REC, "chains", 1200))

    def test_bars_are_closed_and_stamped_with_their_wall_minute(self):
        # Wall minutes 1200 and 1260 replay the recorded bar of 1200; the minute of 1320 is open at now = 1350.
        got = replay.bars_between(REC, 1200, 1400, 1350)
        self.assertEqual([bar["ts_utc"] for bar in got], [1200, 1260])
        self.assertEqual(got[1]["close"], "2")
        self.assertEqual(replay.bars_between(REC, 1200, 1400, 1259), [])
        self.assertEqual([bar["ts_utc"] for bar in replay.bars_between(REC, 1200, 1400, 1260)], [1200])

    def test_seconds_are_stamped_with_their_wall_second_and_no_other_timeframe_is_read(self):
        # Wall seconds 1205 and 1265 replay the recorded second of 1205; 1325's is open at now = 1325.
        got = replay.bars_between(REC, 1200, 1400, 1325, "1s")
        self.assertEqual([bar["ts_utc"] for bar in got], [1205, 1265])
        self.assertEqual(replay.catch_up(1200, 1261, 60, 1), 1261)
        # A 5 s chart is the kernel's fold of 1 s: the replay reads no 5s.
        self.assertEqual(sorted(replay.TABLES), ["1m", "1s"])

    def test_a_clock_jump_plays_no_missed_loop_and_a_step_back_replays_nothing(self):
        self.assertEqual(replay.window(1200, 1230, 60), (1200, 1230))
        self.assertEqual(replay.window(1200, 1260, 60), (1200, 1260))
        # An 8 h sleep resumes at the wall clock, its missed loops dropped.
        self.assertEqual(replay.window(1200, 1200 + 8 * 3600, 60), (1200 + 8 * 3600,) * 2)
        # A step back plays nothing until the clock passes what was played.
        self.assertEqual(replay.window(1230, 1210, 60), (1230, 1230))

    def test_bars_behind_by_over_a_period_resume_at_the_current_minute(self):
        self.assertEqual(replay.catch_up(1200, 1250, 60), 1200)
        self.assertEqual(replay.catch_up(1200, 1260, 60), 1200)
        self.assertEqual(replay.catch_up(1200, 1200 + 8 * 3600 + 30, 60), 1200 + 8 * 3600)

    def test_ts_event_moves_by_the_shift(self):
        rows = replay.shifted(LINES[0]["rows"] + LINES[1]["rows"], 60)
        self.assertEqual(rows[0]["ts_event"], "1060000000000")
        self.assertNotIn("ts_event", rows[1])

    def test_a_chain_expiry_moves_by_whole_days(self):
        self.assertEqual(replay.redate("TOY261218P00095000", 7), "TOY261225P00095000")
        self.assertEqual(replay.redate("SPX1261231C00500000", 1), "SPX1270101C00500000")

    def test_a_line_is_as_of_its_latest_play(self):
        self.assertEqual([replay.played(REC, 1220, w) for w in (1220, 1279, 1280, 1219)], [1220, 1220, 1280, 1160])

    def test_a_chain_is_as_of_its_lines_play_and_a_depth_read_moves_ts_event_to_it(self):
        chains = [{"at": 1205, "spot": "100.00", "rows": [{"contract": "TOY261218P00095000", "bid": "1.00"}]}]
        rec = {**REC, "live": {"depth": LINES, "chains": chains}}
        # Wall 1262 replays the recorded 1202, before the line: its play in loop 0, at 1205.
        answer = replay.chain_answer(rec, 1262)
        self.assertEqual((answer["knowable_utc"], answer["spot"]), (1205, "100.00"))
        self.assertEqual(replay.chain_answer(rec, 1270)["knowable_utc"], 1265)
        self.assertEqual(replay.chain_answer({**REC, "live": {"chains": []}}, 1270), {"rows": []})
        self.assertEqual(replay.depth_rows(REC, 1270)[0]["ts_event"], "1060000000000")

    def test_resting_applies_every_action_of_the_lines_before_the_instant(self):
        def held(instant):
            return {k: (e["side"], e["price"], e["size"], e["ts_event"]) for k, e in replay.resting(ORDERS, instant).items()}

        self.assertEqual(held(1205), {})
        self.assertEqual(held(1206), {"1": ("bid", "10", "5", "300"), "2": ("ask", "11", "4", "100")})
        # A modify at the same side and price keeps the stamp; a new price takes the event's. Fill, gap, nothing change nothing.
        self.assertEqual(held(1221), {"1": ("bid", "9", "3", "500"), "2": ("ask", "11", "6", "100")})
        # A reduce to zero drops the order; a remove of an unknown id changes nothing.
        self.assertEqual(held(1250), {"1": ("bid", "9", "3", "500"), "2": ("ask", "11", "6", "100")})
        self.assertEqual(held(1251), {"2": ("ask", "11", "6", "100"), "3": ("bid", "8", "1", "700")})
        clear = [{"at": 1300, "rows": [], "orders": [ev("clear")]}]
        rec = {**ORDERS, "live": {"depth": BOOK + clear}}
        self.assertEqual(replay.resting(rec, 1301), {})

    def test_a_join_opens_with_clear_the_orders_ascending_and_last_on_the_final_one(self):
        # Wall 1281 replays 1221; the loop's start is 60 s behind.
        got = replay.snapshot(ORDERS, 1281)
        self.assertEqual([e["action"] for e in got], ["clear", "add", "add"])
        self.assertEqual(got[0]["ts_event"], str(1281 * 10**9))
        self.assertEqual([e["order_id"] for e in got[1:]], ["2", "1"])
        self.assertEqual([e["ts_event"] for e in got[1:]], [str(100 + 60 * 10**9), str(500 + 60 * 10**9)])
        self.assertEqual([e.get("last") for e in got], [None, None, True])
        # Ties on the stamp go by order id.
        tie = {**ORDERS, "live": {"depth": [{"at": 1205, "rows": [], "orders": [add("8", "bid", "1", "1", "5"), add("7", "bid", "1", "1", "5")]}]}}
        self.assertEqual([e["order_id"] for e in replay.snapshot(tie, 1210)[1:]], ["7", "8"])

    def test_a_recorded_last_stays_out_of_a_joins_snapshot(self):
        whole = {**ORDERS, "live": {"depth": [{"at": 1205, "rows": [], "orders": [
            ev("clear"), add("1", "bid", "10", "5", "300"), {**add("2", "ask", "11", "4", "100"), "last": True},
        ]}, {"at": 1220, "rows": [], "orders": [{**add("3", "bid", "9", "1", "400"), "last": True}]}]}}
        self.assertEqual([e.get("last") for e in replay.snapshot(whole, 1281)], [None, None, None, True])

    def test_an_empty_join_is_a_clear_that_is_last(self):
        self.assertEqual(replay.snapshot(ORDERS, 1202), [{"action": "clear", "ts_event": str(1202 * 10**9), "last": True}])

    def test_plugin_orders_sends_the_orders_line(self):
        sys.path.insert(0, os.path.join(HERE, "..", "..", "..", "..", "..", "packages", "taji-py", "src"))
        import taji

        with tempfile.TemporaryDirectory() as d:
            path = os.path.join(d, "taji-plugin.toml")
            with open(path, "w") as f:
                f.write('id = "t"\nversion = "0.0.0"\n')
            plugin = taji.Plugin(path)
        sent = []
        token = taji._sink.set(sent)
        try:
            plugin.orders(3, [ev("clear", last=True)])
        finally:
            taji._sink.reset(token)
        self.assertEqual(sent, [{"orders": {"sub": 3, "events": [ev("clear", last=True)]}}])

    def test_new_york_date_trails_utc(self):
        # 2026-12-02 03:00 UTC is still 2026-12-01 in New York.
        self.assertEqual(str(replay.new_york_date(1796180400)), "2026-12-01")


if __name__ == "__main__":
    unittest.main()
