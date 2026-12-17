#!/usr/bin/env python3
"""frame_scrub.py over canned frames, and the checked-in recordings as its fixed points: `python3 frame_scrub_test.py`."""
import glob
import json
import os
import sys
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import frame_scrub

FRAMES = os.path.join(HERE, "../../../../ui/mock/app/frames")


def header(update, **data):
    return json.dumps({"type": "agent", "id": "c", "seq": 1, "event": "update", "data": {"sessionId": "s", "update": update, **data}})


def chunk(text):
    return header({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}})


def text_of(line):
    return json.loads(line)["data"]["update"]["content"]["text"]


class Scrub(unittest.TestCase):
    def test_vendor_ids_are_mapped_consistently(self):
        out = frame_scrub.scrub([
            header({"sessionUpdate": "tool_call", "toolCallId": "toolu_01ExampleToolCallId00000", "messageId": "msg_01ExampleMessageId000000"}),
            header({"sessionUpdate": "tool_call_update", "toolCallId": "toolu_01ExampleToolCallId00000", "messageId": "rs_0a15ababababababababababababababababababababababab"}),
        ])
        first, second = (json.loads(one)["data"]["update"] for one in out)
        self.assertEqual(first["toolCallId"], second["toolCallId"])
        self.assertEqual(len(first["toolCallId"]), len("toolu_01ExampleToolCallId00000"))
        self.assertNotRegex("".join(out), r"toolu_|msg_01|rs_0a15")
        self.assertIn("tool_call_update", "".join(out))

    def test_a_uuid_is_mapped_whole_and_a_placeholder_kept(self):
        real, kept = "01a00001-aaaa-7bbb-8ccc-ddddeeee0001", "00000000-0000-4000-8000-000000000042"
        out = frame_scrub.scrub([chunk(f"desk {real} and {real} but {kept}")])[0]
        fake = text_of(out).split()[1]
        self.assertNotEqual(fake, real)
        self.assertEqual(text_of(out), f"desk {fake} and {fake} but {kept}")

    def test_an_id_split_across_chunks_is_mapped_in_place(self):
        parts = ["brain/0a0b0c0d-", "e5f6-4a01-8b02-c0d0e0f01", "a2b/task.md ", "`01a00002-25", "e3-7000-8000-000000000002`"]
        out = frame_scrub.scrub([chunk(part) for part in parts])
        self.assertEqual([len(text_of(one)) for one in out], [len(part) for part in parts])
        joined = "".join(text_of(one) for one in out)
        self.assertNotRegex(joined, r"0a0b0c0d|01a00002")
        self.assertRegex(joined, r"brain/[0-9a-f-]{36}/task\.md `[0-9a-f-]{36}`")

    def test_a_first_group_cut_short_by_the_agent_is_zeroed(self):
        out = frame_scrub.scrub([chunk("`01a00001-\u2026`"), chunk("is 01a00001-aaaa-7bbb-8ccc-ddddeeee0001")])
        self.assertNotIn("01a00001", "".join(out))

    def test_recording_times_cost_quota_and_rate_limit_go_and_market_times_stay(self):
        out = frame_scrub.scrub([
            header({"sessionUpdate": "usage_update", "used": 7, "size": 9, "cost": {"amount": 0.05, "currency": "USD"}, "updatedAt": "2026-11-05T00:51:00.123Z",
                    "_meta": {"quota": {"model_usage": []}, "_claude/rateLimit": {"resetsAt": 1790000000}, "usage": {"costUsdTicks": 12340000, "inputTokens": 3}}}),
            header({"sessionUpdate": "tool_call_update", "content": [{"type": "text", "text": '{\\"as_of\\":\\"2026-11-05T00:53:04.123456Z\\",\\"bar\\":\\"2026-09-10T20:00:00Z\\"}'}]}),
        ])
        text = "".join(out)
        self.assertNotRegex(text, r"cost\"|quota|rateLimit|1790000000|12340000|00:51:00|00:53:04")
        update = json.loads(out[0])["data"]["update"]
        self.assertEqual((update["used"], update["size"], update["_meta"]["usage"]["inputTokens"]), (7, 9, 3))
        self.assertIn("2026-09-10T20:00:00Z", text)

    def test_epoch_recording_times_go_and_whole_minute_ones_stay(self):
        body = '[{\\"created_at\\":1790000123,\\"last_active\\":1790000123.5}] /tool-results/mcp-taji-tree_read-1790000123456.txt bars [[1790006400,1],[1790006460000,2]]'
        out = frame_scrub.scrub([header({"sessionUpdate": "tool_call_update", "content": [{"type": "text", "text": body}]})])
        text = "".join(out)
        self.assertNotRegex(text, r"1790000123|1790000123456")
        self.assertIn("946684800", text)
        self.assertIn("tree_read-946684800000.txt", text)
        self.assertIn("[[1790006400,1],[1790006460000,2]]", text)

    def test_scrubbing_twice_changes_nothing(self):
        once = frame_scrub.scrub([chunk("a 01a00001-aaaa-7bbb-8ccc-ddddeeee0001"), header({"toolCallId": "call_0123456789abcdef0123456789abcdef", "costUsdTicks": 5})])
        self.assertEqual(frame_scrub.scrub(once), once)


class Recordings(unittest.TestCase):
    def test_each_checked_in_recording_is_already_scrubbed(self):
        for path in sorted(glob.glob(os.path.join(FRAMES, "*-done.jsonl"))):
            lines = open(path).read().splitlines()
            self.assertEqual(frame_scrub.scrub(lines), lines, os.path.basename(path))


if __name__ == "__main__":
    unittest.main()
