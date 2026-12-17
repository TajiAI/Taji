#!/usr/bin/env python3
"""agent_walk.py's transcript parsing, summary and checkers over canned data: `python3 agent_walk_test.py`."""
import json
import os
import sys
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import agent_walk

INIT = {"type": "system", "subtype": "init", "model": "claude-sonnet-5-5",
        "mcp_servers": [{"name": "taji", "status": "connected"}]}
USE = {"type": "assistant", "message": {"content": [
    {"type": "tool_use", "id": "a", "name": "mcp__taji__annotation_write"},
    {"type": "tool_use", "id": "b", "name": "mcp__taji__tree_read"}]}}
RESULTS = {"type": "user", "message": {"content": [
    {"type": "tool_result", "tool_use_id": "a", "is_error": True, "content": [{"type": "text", "text": '400 {"error": "bad_ask"}'}]},
    {"type": "tool_result", "tool_use_id": "b", "content": "{}"}]}}
RESULT = {"type": "result", "subtype": "success", "is_error": False, "num_turns": 3, "duration_ms": 9000,
          "total_cost_usd": 0.05, "result": "Done.",
          "usage": {"input_tokens": 10, "cache_creation_input_tokens": 200, "cache_read_input_tokens": 3000, "output_tokens": 40}}


def lines(*events):
    return [json.dumps(e) + "\n" for e in events]


def run(task, outcome, model="claude-sonnet-5-5", turns=3, bad=0, total=100):
    return {"task": task, "run": 1, "outcome": outcome, "model": model, "num_turns": turns, "bad_ask": bad,
            "tokens": {"input": total, "cache_creation": 0, "cache_read": 0, "output": 0}, "cost_usd": 0.01,
            "tools_count": 78, "tools_bytes": 400, "tools_tokens": 100, "tools_sha256": "s"}


class FakeWire:
    def __init__(self, reads):
        self.reads = reads

    def get(self, path):
        return self.reads[path]


class Walk(unittest.TestCase):
    def test_a_transcript_gives_turns_tokens_bad_asks_and_the_connection(self):
        t = agent_walk.parse(lines(INIT, USE, RESULTS, RESULT))
        self.assertTrue(t["connected"])
        self.assertEqual((t["model"], t["calls"], t["errors"], t["bad_ask"]), ("claude-sonnet-5-5", 2, 1, 1))
        self.assertEqual((t["result"]["num_turns"], t["final"]), (3, "Done."))
        self.assertIsNone(agent_walk.outcome_of(t))
        failed = dict(INIT, mcp_servers=[{"name": "taji", "status": "failed"}])
        self.assertEqual(agent_walk.outcome_of(agent_walk.parse(lines(failed, RESULT))),
                         "taji was not connected in the init line")
        self.assertEqual(agent_walk.outcome_of(agent_walk.parse(lines(INIT))), "no result line")
        limited = dict(RESULT, is_error=True, result="Claude AI usage limit reached")
        self.assertIn("result error", agent_walk.outcome_of(agent_walk.parse(lines(INIT, limited))))
        windowed = dict(RESULT, is_error=True, result="You've hit your 5-hour limit · resets 3:20pm")
        self.assertIn("result error", agent_walk.outcome_of(agent_walk.parse(lines(INIT, windowed))))

    def test_the_summary_takes_medians_and_refuses_a_mixed_model(self):
        meta = {"repo_sha": "abcdef0123456", "repo_dirty": False, "claude_version": "2.1.326", "label": "t"}
        rs = [run("drawing", "pass", turns=2, total=100), run("drawing", "fail", turns=4, bad=2, total=300),
              run("drawing", "pass", turns=9, total=200), run("view", "infra", model=None, turns=None, total=0)]
        summary, md = agent_walk.summarize(rs, dict(meta))
        self.assertEqual(summary["tasks"]["drawing"],
                         {"passed": 2, "runs": 3, "median_turns": 4, "max_bad_ask": 2, "median_tokens": 200})
        self.assertEqual(summary["totals"]["infra"], 1)
        self.assertEqual(summary["meta"]["model"], "claude-sonnet-5-5")
        self.assertIn("| drawing | 2/3 | 4 | 2 | 200 |", md)
        with self.assertRaises(agent_walk.Refused):
            agent_walk.summarize(rs + [run("view", "pass", model="claude-opus-5-5")], dict(meta))

    def test_the_drawing_and_calendar_checks(self):
        drawing = next(t for t in agent_walk.TASKS if t["id"] == "drawing")["check"]
        line = {"primitive": {"kind": "horizontal", "payload": {"anchor": {"kind": "price_only", "price": 185.5}}},
                "label": "swing low"}
        wire = FakeWire({"read/desk/D/chart/objects": [{"node": "desk/D/chart/objects/1"}],
                         "read/desk/D/chart/objects/1": line})
        done = {"results": [{"is_error": False, "text": "{}"}], "final": ""}
        self.assertTrue(drawing(wire, "D", done)[0])
        self.assertFalse(drawing(wire, "D", {"results": [], "final": ""})[0])
        wire.reads["read/desk/D/chart/objects/1"] = dict(line, label="swing high")
        self.assertFalse(drawing(wire, "D", done)[0])

        calendar = next(t for t in agent_walk.TASKS if t["id"] == "calendar")["check"]
        # 2026-11-27 18:00 UTC is 13:00 ET, the day after Thanksgiving's early close.
        wire = FakeWire({agent_walk.CALENDAR_PATH: {"sessions": [{"close_utc": 1795802400}]}})
        for said, ok in [("It closes early at 1:00 pm ET.", True), ("Closes at 13:00 ET", True),
                         ("closes at 1 pm", True), ("It closes at 4:00 pm.", False), ("closes at 11:00", False)]:
            self.assertEqual(calendar(wire, "D", dict(done, final=said))[0], ok, said)

    def test_the_repair_check_wants_the_health_read_before_the_repairing_edit(self):
        repair = next(t for t in agent_walk.TASKS if t["id"] == "repair")["check"]
        health = {"processes": [{"faults": [{"kind": "throw", "version": 2}]}]}

        class Wire:
            def call(self, method, path):
                if path == "read/plugins/ranking/versions":
                    return 200, {"seated": 3, "head": 3}
                if path == "read/plugins/ranking/health":
                    return 200, health
                return 200, {}

        def use(name, path):
            return {"name": name, "input": json.dumps({"path": path})}

        edit = use("call", "verb/plugins/ranking/edit")
        done = {"results": [{"is_error": False, "text": "{}"}], "final": ""}
        for uses, ok in [([edit, edit], False),
                         ([edit, use("read", "plugins/ranking/health"), edit], True),
                         ([edit, use("wait", "plugins/ranking/health"), edit], True),
                         ([edit, edit, use("read", "plugins/ranking/health")], False)]:
            self.assertEqual(repair(Wire(), "D", dict(done, uses=uses))[0], ok, uses)


if __name__ == "__main__":
    unittest.main()
