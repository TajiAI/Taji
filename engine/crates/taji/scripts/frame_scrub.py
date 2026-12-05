#!/usr/bin/env python3
"""Scrubs a recorded `/ws/agent` (one header per line) of what names its recorder, for `panel_walk.py`'s `Stream.save`:
a vendor id (`msg_`, `toolu_`, `rs_`, `call_`) and a UUID become a counted fake of the same length, one fake to one id,
so an id split across `*_chunk` texts is mapped in place and a UUID's first group cut short is zeroed; a recording time (ISO-8601, or a Unix epoch in seconds or milliseconds) and `costUsdTicks` become a placeholder;
`cost`, `quota` and `_claude/rateLimit` are dropped. A market time (a whole minute) and an all-zero-prefixed UUID stay,
so a scrubbed recording scrubs to itself.
"""
import itertools
import json
import re

IDS = re.compile(r"\b(?:msg|toolu|rs|call)_(?!000)[A-Za-z0-9]{4,}\b|(?!00000000-0000-)[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}")
EPOCH = re.compile(r"(?<![\d.])1[5-9]\d{8}(\d{3})?(?!\d)")  # 2017 to 2033
TIME = re.compile(r"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(?:\.\d+)?Z|" + EPOCH.pattern)
DROPPED = {"cost", "quota", "_claude/rateLimit"}
PLACEHOLDER = "2000-01-01T00:00:00Z"
EPOCH_PLACEHOLDER = {10: "946684800", 13: "946684800000"}


def _time(found):
    """A recording time becomes the placeholder; a market time (a whole minute) stays."""
    time = found.group(0)
    if not time.isdigit():
        return time if time.endswith(":00Z") else PLACEHOLDER
    return time if int(time) % (60 if len(time) == 10 else 60000) == 0 else EPOCH_PLACEHOLDER[len(time)]


def _mapper(fakes):
    """Text with its ids mapped to `fakes`' (a new id takes the next), and a UUID's lone first group, cut short by an agent, zeroed."""
    def one(found):
        id = found.group(0)
        if id not in fakes:
            n = len(fakes) + 1
            if "_" in id:
                head = ("tool" if id.startswith("toolu_") else id.split("_")[0]) + "_"
                fakes[id] = head + str(n).zfill(len(id) - len(head))
            else:
                fakes[id] = "00000000-0000-7000-8000-" + str(100 + n).zfill(12)
        return fakes[id]

    stems = {id[:9] for id in fakes if "-" in id}
    cut = re.compile("|".join(map(re.escape, stems))) if stems else None
    return lambda text: cut.sub("00000000-", IDS.sub(one, text)) if cut else IDS.sub(one, text)


def _clean(node):
    if isinstance(node, dict):
        for key in DROPPED & node.keys():
            del node[key]
        if "costUsdTicks" in node:
            node["costUsdTicks"] = 0
        for value in node.values():
            _clean(value)
    elif isinstance(node, list):
        for value in node:
            _clean(value)


def _chunks(headers, text):
    """A text chunk's id may end where the next chunk's begins: map each run of one session's one update kind whole."""
    def key(header):
        data = header.get("data") or {}
        update = data.get("update") or {}
        content = update.get("content")
        if isinstance(content, dict) and isinstance(content.get("text"), str):
            return (data.get("sessionId"), update.get("sessionUpdate"))

    for found, run in itertools.groupby(headers, key=key):
        if found is None:
            continue
        run = list(run)
        texts = [h["data"]["update"]["content"]["text"] for h in run]
        joined = text("".join(texts))
        at = 0
        for h, one in zip(run, texts):
            h["data"]["update"]["content"]["text"] = joined[at : at + len(one)]
            at += len(one)


def _once(lines, fakes):
    text = _mapper(fakes)
    headers = [json.loads(line) for line in lines]
    _chunks(headers, text)
    out = []
    for header in headers:
        _clean(header)
        out.append(text(TIME.sub(_time, json.dumps(header, sort_keys=True))))
    return out


def scrub(lines, fakes=None):
    """The scrubbed lines of `lines`; `fakes` is the id map, kept across calls so a recording's steps agree."""
    fakes = {} if fakes is None else fakes
    _once(lines, fakes)  # learns every id whole, so the second pass also finds the first groups cut short
    return _once(lines, fakes)
