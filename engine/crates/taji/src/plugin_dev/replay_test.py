"""`python -I replay_test.py`: replay.py's schedule and book on a three-line recording (no kernel, no SDK)."""

import importlib.util
import os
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
    "bars": {1200: {"ts_utc": 1200, "open": "1", "high": "2", "low": "1", "close": "2"}},
    "live": {"depth": LINES, "chains": []},
}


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

    def test_new_york_date_trails_utc(self):
        # 2026-12-02 03:00 UTC is still 2026-12-01 in New York.
        self.assertEqual(str(replay.new_york_date(1796180400)), "2026-12-01")


if __name__ == "__main__":
    unittest.main()
