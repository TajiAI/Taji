# SPDX-License-Identifier: Apache-2.0
"""pyecho's verb, with no kernel: `python3 -I -m pytest plugins/pyecho`."""

import json
import os
import sys

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "packages", "taji-py", "src"))

import pyecho
import taji

MANIFEST = os.path.join(os.path.dirname(os.path.abspath(__file__)), "taji-plugin.toml")


def verb(id, route, args):
    return json.dumps({"id": id, "verb": {"route": route, "args": args, "bindings": {}}})


def test_say_answers_and_sets_the_node():
    sent = pyecho.p.handle(verb(1, "pyecho/say", {"text": "hi"}))
    assert sent[0] == {"set": {"node": "pyecho", "value": {"text": "hi"}}}
    assert sent[1]["id"] == 1 and sent[1]["ok"]["said"] == "hi"


def test_say_refuses_a_non_string():
    sent = pyecho.p.handle(verb(2, "pyecho/say", {"text": 3}))
    assert sent == [{"id": 2, "refusal": {"status": 400, "error": "bad_args", "reason": "`text` is a string"}}]


def test_a_handler_error_answers_500_python():
    p = taji.plugin(MANIFEST)

    @p.verb("pyecho/say")
    def say(args, bindings):
        raise ValueError("boom")

    sent = p.handle(verb(3, "pyecho/say", {}))
    # The raise is in this file, inside the plugin's directory: the refusal carries its place.
    at = {"file": "test_pyecho.py", "line": say.__code__.co_firstlineno + 2, "column": 9}
    assert sent == [{"id": 3, "refusal": {"status": 500, "error": "python", "reason": "ValueError: boom", "at": at}}]


def test_a_rate_limited_error_answers_429():
    class RateLimited(Exception):
        pass

    p = taji.plugin(MANIFEST)

    @p.verb("pyecho/say")
    def say(args, bindings):
        raise RateLimited("slow down")

    sent = p.handle(verb(4, "pyecho/say", {}))
    assert sent == [{"id": 4, "refusal": {"status": 429, "error": "rate_limited", "reason": "slow down"}}]


def test_an_undeclared_route_is_refused():
    sent = pyecho.p.handle(verb(5, "pyecho/nope", {}))
    assert sent[0]["refusal"]["status"] == 404 and sent[0]["refusal"]["error"] == "no_verb"
