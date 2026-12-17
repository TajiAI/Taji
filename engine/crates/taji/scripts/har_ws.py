#!/usr/bin/env python3
"""A vendor web app's HAR, summarised for a provider audit: each REST path with its query keys (never values), and
per WebSocket the setup frames sent, three subscription entries per frame, and one sample row per event type.

`python3 -I har_ws.py <file.har>`; `python3 -I har_ws.py --self-test`. Needs only Python 3.
A HAR holds the session's token: no header, cookie or query value is printed, nor any frame or row carrying a key
`SECRET` names, so the output is safe to share. dxLink (dxFeed) and JSON frames are read; others are counted.
"""
import collections
import json
import re
import sys
import unittest
from urllib.parse import parse_qsl, urlsplit

SECRET = re.compile(r"token|auth|password|secret|cookie|session_key", re.I)
UUID = re.compile(r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}")


def carries_secret(value):
    if isinstance(value, dict):
        return any(SECRET.search(k) or carries_secret(v) for k, v in value.items())
    if isinstance(value, list):
        return any(carries_secret(v) for v in value)
    return False


def summary(har):
    out = []
    paths = collections.Counter()
    for e in har["log"]["entries"]:
        u = urlsplit(e["request"]["url"])
        keys = ",".join(sorted({k for k, _ in parse_qsl(u.query)}))
        paths[(e["request"]["method"], u.netloc, UUID.sub("<id>", u.path), keys)] += 1
    out += [f"{n} {m} {host}{path} ?{keys}" for (m, host, path, keys), n in sorted(paths.items())]
    for e in har["log"]["entries"]:
        msgs = e.get("_webSocketMessages")
        if not msgs:
            continue
        out.append(f"\nWS {urlsplit(e['request']['url']).path} {len(msgs)} frames")
        kinds, rows, sample, other = collections.Counter(), collections.Counter(), {}, 0
        for m in msgs:
            try:
                f = json.loads(m["data"])
            except (ValueError, TypeError):
                other += 1
                continue
            if not isinstance(f, dict):
                other += 1
                continue
            t = f.get("type")
            kinds[(m["type"], t)] += 1
            if carries_secret(f):
                continue
            if t == "FEED_SUBSCRIPTION":
                for op in ("add", "remove"):
                    entries = f.get(op) or []
                    out += [f"{m['type']} {op} ch{f.get('channel')} {json.dumps(a)}" for a in entries[:3]]
                    if len(entries) > 3:
                        out.append(f"   … {len(entries)} {op} entries")
            elif t == "FEED_DATA":
                for row in f.get("data") or []:
                    if isinstance(row, dict) and not carries_secret(row):
                        rows[row.get("eventType")] += 1
                        sample.setdefault(row.get("eventType"), row)
            elif m["type"] == "send" or t in ("SETUP", "CHANNEL_OPENED", "FEED_CONFIG"):
                out.append(f"{m['type']} {json.dumps(f)[:400]}")
        out.append(f"frames {dict(kinds)}; not JSON {other}")
        out.append(f"rows {dict(rows)}")
        out += [f"sample {k} {json.dumps(v)[:600]}" for k, v in sample.items()]
    return "\n".join(out)


class SelfTest(unittest.TestCase):
    def test_no_secret_or_query_value_is_printed(self):
        frames = [
            ("send", {"type": "AUTH", "channel": 0, "token": "SEKRIT"}),
            ("send", {"type": "FEED_SUBSCRIPTION", "channel": 1, "add": [{"type": "Quote", "symbol": "AAPL"}]}),
            ("receive", {"type": "FEED_DATA", "channel": 1, "data": [{"eventType": "Quote", "bidPrice": 1.0}]}),
        ]
        har = {"log": {"entries": [
            {"request": {"method": "GET", "url": "https://api.x.com/q/?ids=SEKRIT&access_token=SEKRIT",
                         "headers": [{"name": "authorization", "value": "SEKRIT"}]}},
            {"request": {"method": "GET", "url": "wss://api.x.com/md/"},
             "_webSocketMessages": [{"type": t, "data": json.dumps(f)} for t, f in frames]},
        ]}}
        text = summary(har)
        self.assertNotIn("SEKRIT", text)
        self.assertIn("?access_token,ids", text)
        self.assertIn('"symbol": "AAPL"', text)
        self.assertIn("sample Quote", text)


if __name__ == "__main__":
    if sys.argv[1:] == ["--self-test"]:
        unittest.main(argv=sys.argv[:1])
    elif len(sys.argv) == 2:
        with open(sys.argv[1], encoding="utf-8") as fh:
            print(summary(json.load(fh)))
    else:
        sys.exit(__doc__)
