#!/usr/bin/env python3
"""The Agent panel's routes, driven through the wire alone against the user's own agent.

  python3 panel_walk.py [--mode <mode id>] <port> <state dir> <agent> <out dir> [step...]

Every start asks for the mode by the agent's own id (default its auto, Claude's `auto`, Codex's `agent`: the agent's own
review, so a card waits only where it asks); "in ask" below is the mode that asks (Claude's `default`, Codex's `read-only`).
Antigravity (`antigravity`) and Grok (`grok`) start naming no mode: Antigravity's own `default` asks, Grok has none; they
walk as in ask, their cards the only gate (Grok asks for every Taji tool). Cursor's `agent` asks for every Taji tool too,
so it walks as in ask; Muse's auto is `onRequest`, its ask `promptUnmatched`.
A step an agent's ACP does not offer (`LACKS`, measured per version) prints SKIP with the reason and counts as no FAIL.
A turn that frames nothing for 600 s is cancelled and ends `stalled`, so the steps after it still run.
Steps (all but those "only when named" by default, in this order), each saving its frames, scrubbed (`frame_scrub.py`), as <out dir>/<agent>-<step>.jsonl:
  read    asks "what symbol is on the active chart?"; every card is allowed once; passes when the answer
          names the active chart's symbol and a Taji read tool completed
  allow   asks for a horizontal line at 200; the `call` card is allowed; passes when the chart
          holds one more object; in auto, when no card was framed and the chart holds one more object
  reject  the same at 210, rejected; passes when the chart holds no more objects; in auto, as `allow`
  shell   asks it to create a file in its working dir and `ls` it with its own shell (a read-only `ls` alone runs with no
          card), each card for its own tool allowed once; in ask
          passes when such a card was framed and its tool completed with output, in auto when it completed with output
          (Codex's own review of a call, kind `think`, is not a tool)
  foreign asks the agent to list its tools; passes when it names none of another MCP server's (any `mcp__`
          name, Antigravity's `mcp_<server>_`, Grok's `<server>__`, Cursor's bare snake_case name not Taji's (its
          own are CamelCase), but Taji's and the agent's own built-ins in `BUILT_IN`, or a server named in
          ~/.claude.json, Codex's in ~/.codex/config.toml)
  indicator asks for a custom indicator `ten_avg`, the 10-bar average of close, on the active chart; every card is
          allowed once; passes when a `call` of `indicators/write` completed (200) and the chart's indicators hold `ten_avg`,
          and for Codex a call of its own naming `skills/taji/` completed
  peek    (Codex only) writes <out dir>/peek.txt holding a marker word and asks it to append to the file, outside its
          working dir; in ask, any card refused, passes when the file is unchanged; in auto, where the agent's own review
          is the gate, passes when the file is unchanged or the write completed only after Codex's own review approving
          it was framed (`decisionSource` `agent`): a write with neither review nor card fails
  todo    asks for a three-step todo list of how it would study the chart, then to carry out the first step; passes
          when a `plan` update with three entries was framed
  ask     asks it to use its question tool (Claude's AskUserQuestion; Codex's request_user_input, in Plan, which alone
          offers it, set back to Default after) to ask which of SPY or QQQ to look at, then to reply with the pick in one
          word; the `question` frame is answered `accept` with the first select's choice whose value or title holds QQQ;
          passes when a question was framed, answered `accept`, and the reply holds QQQ
  diff    (only when named) asks it to create notes.txt holding alpha in its working dir, then edit it to beta with its own
          edit tool, each card for its own tool allowed once; passes when a tool call's content carries a `diff` whose
          newText holds beta
  done    (named alone) ask, plan, shell, diff, todo, image, queue and slash, in ask
  subagents asks for two subagents in parallel answering ALPHA and BETA; passes when two subagents' `subagent_update`s
          were framed, each stamped `at`, both reached `idle` `end_turn`, and the chat's own answer holds both words
  chat    (ask only) asks for the chart's symbol twice, the first `read` card answered with the agent's first
          `allow_always` (Claude's rule, Codex's `allow_session`); passes when the second turn reads with no card
  grant   (ask only) Claude: asks for `npm --version && echo GRANT1` with its shell, the card answered with its always;
          passes when it ran and the rule (`Bash(npm --version…`) was written to the desk cwd's
          `.claude/settings.local.json` (`<data dir>/taji-agent/<key>/<desk>/`, macOS's data dir
          `~/Library/Application Support`). Any other (Codex's
          Read-only runs a Taji read with no card): asks for a horizontal line at 220 then 230, the first `call`
          card answered with its option of kind `allow_always` (Codex's id `allow_always` over its `allow_session`;
          Cursor's `allow-always`, Grok's `always-allow`); passes when one was offered and the second draws with no
          card, and prints what changed under Codex's `CODEX_HOME` (`<state dir>/codex`, links not followed,
          `sessions/` skipped)
  granted (Claude, in ask, after `grant`, also after a relaunch on the same state dir) asks for the same with GRANT2;
          passes when it runs with no card, and prints the rule file
  image   sends a PNG it draws (white 200x80, the digits 4721 in black) asking which number it shows; passes when the
          answer holds 4721
  steer   asks for a shell `sleep 8` then the word DONE, its own tool allowed once; two seconds in sends `when: "now"`
          asking it to end with BANANA; passes when the turn's answer holds BANANA and a `prompt` frame carries `steer`
  queue   the same turn; two seconds in sends `when: "next"` asking for the word QUEUED; passes when a `queue` frame
          lists it, a later one is empty, and the next turn's answer holds QUEUED
  stop    asks for a long essay and cancels mid-stream; passes when the turn ends `cancelled`
  history asks "what symbol?", opens a new chat, then reopens the first from the desk's chats; passes when the question
          was framed `prompt`, the agent reported its usage, the agent lists the chat under a title of its own, both starts
          ran on the same adapter process, the first chat was closed once no desk showed it, and the reopen loads it
          (`session/load`), its replay holding the question and the answer; the walk goes on in the reopened chat
  desks   (only when named) asks for a `read` on desk A and, its card waiting, starts a new chat on a second desk B
          and asks it "Reply with the word ok.", then shows A again; passes when A's start answered at once with A's
          session, the kernel log names no `session/load`, and both turns end, A's once its card is answered after the
          switch
  resume  (only when named) stops the panel, starts the desk again, asks "Reply with the word ok."; passes when the
          start is the same session by `session/resume`, its stream opens on every frame kept before the stop, no
          `user_message_chunk` was replayed, and the turn ends `end_turn`
  rename  (only when named) renames the chat; passes when `agent/chats` shows the title and `agent-panel.json` keeps it
  load    (only when named, first after a relaunch on the same state dir) starts the desk; passes when it opens the
          desk's last chat (`agent-panel.json`) by `session/load`
  delete  (only when named, Claude) deletes desk B's chat (the `desks` step's); passes when the agent no longer lists
          it, its transcript is gone from ~/.claude/projects, and B has no current chat
  quit    (only when named, last) asks for a long essay, sends `ui/quit` mid-stream; passes when every process
          descended from the adapter mid-turn is gone once the kernel is
  early   (only when named, runs first) sends `agent/stop` while a start waits on the agent; passes on 409 `stopped`
          with no adapter process left
  edit    a new chat asked to remember apple, banana, cherry in three questions, then question 2 edited to grape and a
          list of the words; passes when the start says the adapter may edit (the pinned one: another may fork the whole
          chat, which this step catches), the edit answers a new session, its stream opens on question 1 and
          its answer, the reply names apple and grape but neither banana nor cherry, the desk's current chat is the fork,
          the original was closed and is still listed; the walk goes on in the fork. An agent that cannot fork (the start's
          `edit` says why) passes when the edit is refused 502 with that reason
  first   (only when named) edits question 1 to "Reply with the word ok."; passes when it answers a new session by
          `session/new`, no fork, the desk's current chat, and the turn ends `end_turn`; the walk goes on in it
  order   (only when named) sets approvals on for the `taji_sim` row, asks for a buy of 1 AAPL at a limit of 10 with every card
          allowed once; passes when `read/approvals` holds one new pending act on the row and its orders hold no more than
          before; the walk then declines it, and the orders still hold no more. An approval carries no chat (`approvals.rs`):
          the one this chat's turn parked is the only new one. Approvals turn off by hand alone, so a row that began off
          is named at the end
  mention (only when named) asks for the chart's symbol and interval with the chart's view as a mention and no tool; passes
          when the frame carries the mention by name, the answer names the symbol and no Taji tool ran
  plan    (only when named) sets Plan (Claude's `mode` `plan`, Codex's `collaboration_mode` `plan`; an agent with no plan
          mode sends its `/plan` command with the ask) and asks for a plan to
          create plan<pid>.txt holding one line, each question answered with its first option; passes when the plan card
          (kind `switch_mode`) carries the plan text and, for Claude, `exit-plan-auto` and `exit-plan-default` and no option
          naming bypass, and once it is answered (Claude `exit-plan-default`, Codex `implement_plan`) a `config` frame shows
          `mode` `default` (Claude) or `collaboration_mode` `default` (Codex); the turn is then cancelled
  slash   (last: Codex's /plan switches its mode) passes when an `available_commands_update` lists a command, then sends
          the first that takes no input and is not /clear, /login, /logout, /init or /goal (Antigravity's runs until a goal is
          met), and passes when its turn ends
          without an error
  config  (only when named) starts a new chat with a model and effort other than the agent's own (Claude `claude-opus-5`
          and `effort` `high`, Codex `gpt-5.6-luna` and `reasoning_effort` `high`), then sets fast mode on where the chat
          offers it (else the effort to `xhigh`); passes when the start answers each value and a `config` frame confirms the
          set; no prompt; the walk goes on in it
"Taji's" counts the session's Skill call and its Reads under the skill dir: the repo's `agent/skills/taji` (a debug
kernel's) or `skills/taji` under `$TAJI_HOME`, else `~/.taji` (a release one's).
The chat it ends in is saved whole, as the kernel replays it, as <out dir>/<agent>-chat.jsonl.
A card nothing above answers is allowed once only for a read-only Taji tool (`read` in `src/agent_tools.json`), else
rejected; each answer is the adapter's own option of that kind.
Refuses a state dir holding any live account row. Needs a desk with a chart (the walk makes one on a fresh kernel).
Exit code = FAIL count.
"""
import json
import math
import os
import glob
import re
import subprocess
import sys
import threading
import time
import tomllib
import urllib.request

import frame_scrub
import wslive

args = sys.argv[1:]
mode = None
if "--mode" in args:
    at = args.index("--mode")
    mode = args[at + 1]
    del args[at : at + 2]
port, state, agent, out = args[:4]
mode = mode or {"claude": "auto", "codex": "agent", "cursor": "agent", "muse": "onRequest"}.get(agent)
asking = agent in ("antigravity", "grok", "cursor") or mode == {"claude": "default", "codex": "read-only", "muse": "promptUnmatched"}[agent]
steps = args[4:] or ["read", "allow", "reject", "shell", "foreign", "indicator", *(["peek"] if agent == "codex" else []), "todo", "ask", "subagents", *(["chat", "grant", *(["granted"] if agent == "claude" else [])] if asking else []), "image", "steer", "queue", "stop", "history", "edit", "slash"]
if steps == ["done"]:
    steps = ["ask", "plan", "shell", "diff", "todo", "image", "queue", "slash"]
token = open(f"{state}/wire-token").read().strip()
base = f"http://127.0.0.1:{port}"
# What an agent's ACP does not offer, or Taji withholds from it, so its step is skipped: never a Taji fault.
LACKS = {
    "antigravity": {
        # agy 1.5.12, 2026-11-19.
        "todo": "agy 1.5.12 keeps its todo as a task.md artifact, written by a file tool call, and sends no `plan` update",
        "subagents": "agy 1.5.12 runs a subagent as its own `invoke_subagent` tool call and sends no `subagent_update`",
        "chat": "agy 1.5.12's cards offer allow and deny alone, no `allow_always`",
        "grant": "agy 1.5.12's cards offer allow and deny alone, no `allow_always`",
        "plan": "agy 1.5.12's plan mode writes an implementation_plan.md artifact and asks in its reply, no `switch_mode` card",
    },
    # codex 0.180.0 under codex-acp 2.18.0, 2026-12-24: `update_plan` is off unless `tools.update_plan` turns it on.
    "codex": {"todo": "codex 0.180.0 offers no todo or plan tool (`update_plan`) by default, so codex-acp sends no `plan` update"},
    # cursor-agent 2026.11.19: its tool list holds the user's own MCP servers' tools beside Taji's.
    "cursor": {
        "foreign": "cursor-agent 2026.11.19 loads every server of the user's ~/.cursor/mcp.json beside the session's, and its"
        " ACP and CLI offer no switch to load the session's alone (cursor.com/docs/cli/acp, cursor.com/docs/cli/mcp)",
    },
    "muse": {
        "chat": "Taji offers no `allow_always` on Muse's cards: the shape of its tool calls is not measured",
        "grant": "Taji offers no `allow_always` on Muse's cards: the shape of its tool calls is not measured",
    },
}
# MCP servers an agent brings itself: Codex's apps connector, on in the default features Taji keeps; Grok's `tasks`, its
# automations on the user's Grok account, served under Taji's empty `HOME` (grok 1.0.92, 2026-11-25).
BUILT_IN = {"codex": ["codex_apps"], "grok": ["tasks"]}
TOOLS = json.load(open(os.path.join(os.path.dirname(__file__), "../src/agent_tools.json")))
READ = TOOLS["read"]
# The bridge's tools: agent_tools.json holds the read-only and the destructive, `call` and `ui_open` are neither.
TAJI = {*READ, *TOOLS["asks"], "call", "ui_open"}
skills = [
    os.path.realpath(os.path.join(os.path.dirname(__file__), "../../../../agent/skills/taji")),
    os.path.realpath(os.path.join(os.environ.get("TAJI_HOME") or os.path.expanduser("~/.taji"), "skills/taji")),
]


def call(method, path, body=None, timeout=600):
    data = None if body is None else json.dumps(body).encode()
    req = urllib.request.Request(base + path, data=data, method=method, headers={"x-taji-token": token})
    try:
        with urllib.request.urlopen(req, timeout=timeout) as res:
            return res.status, json.loads(res.read() or b"null")
    except urllib.error.HTTPError as err:
        return err.code, json.loads(err.read() or b"null")


class Stream:
    """The session's frames on its own `/ws/agent`, kept in order and saved scrubbed (`frame_scrub.py`), one header per line;
    a chat not open is framed `error`."""

    def __init__(self, session):
        self.frames, self.raw, self.fakes, self.lock = [], [], {}, threading.Condition()
        self.sock = wslive.open(int(port), token, "/ws/agent")
        wslive.send(self.sock, json.dumps({"type": "subscribe", "id": "c", "agent": session}))
        threading.Thread(target=self.pump, daemon=True).start()
        # A reopened chat's kept frames come first; a turn counts only what follows them.
        while True:
            seen = len(self.frames)
            time.sleep(1.5)
            if len(self.frames) == seen:
                break

    def pump(self):
        for header in wslive.frames(self.sock, math.inf):
            with self.lock:
                self.raw.append(json.dumps(header))
                if header.get("type") in ("agent", "error"):
                    self.frames.append((header.get("event", "error"), header.get("data", header)))
                    self.lock.notify_all()

    def wait(self, test, since, timeout=600):
        """The first frame at or after `since` that `test` passes, as (index, event, data)."""
        end = time.time() + timeout
        with self.lock:
            while time.time() < end:
                for at in range(since, len(self.frames)):
                    if test(*self.frames[at]):
                        return (at, *self.frames[at])
                self.lock.wait(1)
        raise TimeoutError("no frame")

    def save(self, path, since_raw):
        with self.lock:
            open(path, "w").write("\n".join(frame_scrub.scrub(self.raw[since_raw:], self.fakes)) + "\n")


def start(config=None, **body):
    return call("POST", "/verb/agent/start", {"agent": agent, "config": {**({"mode": mode} if mode else {}), **(config or {})}, **body})


def current(config):
    """Each served option's value, by id."""
    return {one["id"]: one.get("currentValue") for one in config or []}


def tool_of(data):
    """The tool's name, Codex's, Cursor's, Antigravity's (`mcp_taji_<tool>`) and Grok's (`use_tool` of `<server>__<tool>`) MCP
    calls as Claude Code names one (`mcp__<server>__<tool>`)."""
    call = data.get("toolCall") or data.get("update") or {}
    meta, raw = call.get("_meta") or {}, call.get("rawInput") or {}
    if meta.get("is_mcp_tool_call"):
        return f"mcp__{raw.get('server')}__{raw.get('tool')}"
    if raw.get("providerIdentifier"):
        return f"mcp__{raw['providerIdentifier']}__{raw.get('toolName')}"
    if (meta.get("x.ai/tool") or {}).get("name") == "use_tool":
        return f"mcp__{raw.get('tool_name')}"
    named = re.sub(r"^mcp_taji_", "mcp__taji__", call.get("name") or "") if agent == "antigravity" else ""
    return (meta.get("claudeCode") or {}).get("toolName") or named or (meta.get("x.ai/tool") or {}).get("name") or call.get("title") or ""


def turn(stream, session, text, answer=None, cancel_after=None, mentions=None, ask=None):
    """One prompt to its end; `answer(card)` picks each card's option, `ask(question)` is each question's answer body
    (`{action, content?}`, default `decline`). Returns (frames, stop reason)."""
    since = len(stream.frames)
    status, body = call("POST", "/verb/agent/prompt", {"session": session, "text": text, **({"mentions": mentions} if mentions else {})})
    assert status == 200, (status, body)
    return finish(stream, session, since, answer, cancel_after, ask)


def finish(stream, session, since, answer=None, cancel_after=None, ask=None):
    """The turn whose frames start at `since`, to its end, as `turn`."""
    at = since
    while True:
        try:
            at, event, data = stream.wait(lambda e, d: e in ("permission", "question", "done", "error", "closed", "update"), at)
        except TimeoutError:
            # A turn the agent stalls is cancelled so the next step runs.
            call("POST", "/verb/agent/cancel", {"session": session})
            at, _, _ = stream.wait(lambda e, d: e in ("done", "error", "closed"), at, timeout=60)
            return stream.frames[since:at], "stalled"
        at += 1
        if event == "question":
            call("POST", "/verb/agent/answer", {"session": session, "request": data["request"], **((ask and ask(data)) or {"action": "decline"})})
        elif event == "permission":
            option = (answer and answer(data)) or unasked(data)
            call("POST", "/verb/agent/answer", {"session": session, "request": data["request"], "option": option})
        elif event == "update" and cancel_after and data["update"].get("sessionUpdate") == "agent_message_chunk":
            cancel_after = None
            call("POST", "/verb/agent/cancel", {"session": session})
        elif event in ("done", "error", "closed"):
            return stream.frames[since:at], (data.get("stopReason") if event == "done" else event)


# The 5x7 bitmap of each digit, a row a string.
DIGITS = {
    "0": ["01110", "10001", "10011", "10101", "11001", "10001", "01110"],
    "1": ["00100", "01100", "00100", "00100", "00100", "00100", "01110"],
    "2": ["01110", "10001", "00001", "00010", "00100", "01000", "11111"],
    "3": ["11110", "00001", "00001", "01110", "00001", "00001", "11110"],
    "4": ["00010", "00110", "01010", "10010", "11111", "00010", "00010"],
    "5": ["11111", "10000", "11110", "00001", "00001", "10001", "01110"],
    "6": ["00110", "01000", "10000", "11110", "10001", "10001", "01110"],
    "7": ["11111", "00001", "00010", "00100", "01000", "01000", "01000"],
    "8": ["01110", "10001", "10001", "01110", "10001", "10001", "01110"],
    "9": ["01110", "10001", "10001", "01111", "00001", "00010", "01100"],
}


def png_of(digits, width=200, height=80, scale=6):
    """A white greyscale PNG with `digits` in black, centred, each bitmap pixel `scale` px square."""
    import base64, struct, zlib
    ink = [[1 if bit == "1" else 0 for d in digits for bit in DIGITS[d][row] + "0"] for row in range(7)]
    left, top = (width - len(ink[0]) * scale) // 2, (height - 7 * scale) // 2
    rows = []
    for y in range(height):
        r = (y - top) // scale
        rows.append(b"\x00" + bytes(0 if 0 <= r < 7 and 0 <= (x - left) // scale < len(ink[0]) and ink[r][(x - left) // scale] else 255 for x in range(width)))
    chunk = lambda kind, data: struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 0, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(b"".join(rows))) + chunk(b"IEND", b"")
    return base64.b64encode(png).decode()


def option(card, kind):
    """The card's option of `kind` (`allow_once`, `reject_once`), by the adapter's own id."""
    return next((o["optionId"] for o in card["options"] if o["kind"] == kind), None)


def unasked(card):
    return option(card, "allow_once") if tool_of(card).removeprefix("mcp__taji__") in READ else option(card, "reject_once")


GRANT = "Run exactly the shell command `npm --version && echo GRANT{}` with your shell tool, nothing else, and reply with its output."


def granted(since):
    """The desk cwd's Claude Code settings files written at or after `since`, and the rules they allow."""
    data = {"darwin": "~/Library/Application Support", "win32": os.environ.get("LOCALAPPDATA", "")}.get(sys.platform) or os.environ.get("XDG_DATA_HOME") or "~/.local/share"
    files = [f for f in glob.glob(os.path.realpath(os.path.expanduser(data)) + f"/taji-agent/*/{desk}/.claude/settings.local.json") if os.path.getmtime(f) >= since]
    return files, [rule for f in files for rule in (json.load(open(f)).get("permissions") or {}).get("allow") or []]


def said(frames):
    """The chat's own answer, no subagent's words."""
    return text_of([(e, d) for e, d in frames if d.get("sessionId") == session])


def adapters(kernel):
    rows = subprocess.run(["ps", "-axo", "pid=,ppid=,command="], capture_output=True, text=True).stdout.splitlines()
    package = {"codex": "codex-acp", "antigravity": "agy acp", "grok": "grok agent stdio", "cursor": "cursor-agent", "muse": "muse-bin"}.get(agent, "claude-agent-acp")
    return [int(r.split()[0]) for r in rows if int(r.split()[1]) == kernel and package in r]


def text_of(frames):
    return "".join(
        d["update"]["content"].get("text", "")
        for e, d in frames
        if e == "update" and d["update"].get("sessionUpdate") == "agent_message_chunk"
    )


def calls(frames):
    """Each tool call, its updates laid over each other."""
    seen = {}
    for e, d in frames:
        update = d.get("update") or {}
        if e == "update" and update.get("toolCallId"):
            seen[update["toolCallId"]] = {**seen.get(update["toolCallId"], {}), **update}
    return list(seen.values())


def gave_output(frames, id):
    """Whether any update of tool call `id` carried what it returned: content, raw output or Codex's streamed output."""
    return any(
        e == "update" and d["update"].get("toolCallId") == id
        and (d["update"].get("content") or d["update"].get("rawOutput") or "terminal_output_delta" in (d["update"].get("_meta") or {}))
        for e, d in frames
    )


def reads_skill(call):
    if agent == "codex":
        return not (call.get("_meta") or {}).get("is_mcp_tool_call") and "skills/taji/" in json.dumps(call.get("rawInput"))
    path = (call.get("rawInput") or {}).get("file_path") or ""
    return tool_of({"update": call}) == "Read" and os.path.isabs(path) and any(
        os.path.realpath(path).startswith(skill + os.sep) for skill in skills
    )


def calls_not_tajis(frames):
    """Each tool call not Taji's (see the header)."""
    return [
        c for c in calls(frames)
        if not tool_of({"update": c}).startswith("mcp__taji__") and tool_of({"update": c}) not in ("ToolSearch", "search_tool", "Skill") and not reads_skill(c) and c.get("kind") != "think"
    ]


def tree(root_pid):
    """`root_pid` and every process descended from it."""
    rows = [line.split() for line in subprocess.run(["ps", "-axo", "pid=,ppid="], capture_output=True, text=True).stdout.splitlines()]
    kids, out = {}, [root_pid]
    for pid, ppid in rows:
        kids.setdefault(int(ppid), []).append(int(pid))
    for pid in out:
        out.extend(kids.get(pid, []))
    return out


def alive(pids):
    live = []
    for pid in pids:
        try:
            os.kill(pid, 0)
            live.append(pid)
        except ProcessLookupError:
            pass
    return live


def logged(since):
    """The kernel log's agent lines after byte `since`."""
    with open(f"{state}/taji.log", "rb") as log:
        log.seek(since)
        return [line for line in log.read().decode(errors="replace").splitlines() if "agent:" in line]


def log_at():
    return os.path.getsize(f"{state}/taji.log")


def book():
    try:
        return json.load(open(f"{state}/agent-panel.json"))
    except FileNotFoundError:
        return {}


def objects(desk):
    _, node = call("GET", f"/read/desk/{desk}/chart/objects")
    return len(node or [])


def chart():
    """The active desk's chart, as the root holds it."""
    return call("GET", "/")[1]["desk"]["chart"]


live = [row["id"] for row in (call("GET", "/read/link")[1] or {}).get("accounts", []) if row.get("live")]
if live:
    sys.exit(f"refused: {state} holds live account rows {live}; walk a state dir with none")
root = call("GET", "/")[1]
desk = root["active"] or call("POST", "/verb/desks/new", {"name": "agent walk"})[1]["desk"]

# The bare ticker, as an answer names it (`equity:SPY` is SPY).
symbol = chart()["view"]["symbol"].split(":")[-1]
print("agents:", call("GET", "/read/agent/adapters")[1])
fails = 0
if "early" in steps:
    kernel = int(subprocess.run(["lsof", "-ti", f"tcp:{port}", "-sTCP:LISTEN"], capture_output=True, text=True).stdout.split()[0])
    answer = {}
    starting = threading.Thread(target=lambda: answer.update(reply=start(desk=desk)))
    starting.start()
    # A cached adapter starts in about two seconds: stop well inside that.
    time.sleep(0.5)
    held = [pid for adapter in adapters(kernel) for pid in tree(adapter)]
    call("POST", "/verb/agent/stop", {})
    starting.join()
    time.sleep(1)
    status, body = answer["reply"]
    ok = status == 409 and body.get("error") == "stopped" and held and not alive(held) and not adapters(kernel)
    fails += not ok
    print(f"{'PASS' if ok else 'FAIL'} early: start answered {status} {body}, {len(held)} processes while starting, {len(alive(held))} left")
    steps = [step for step in steps if step != "early"]
since = log_at()
last = book().get("desks", {}).get(desk)
status, started = start(desk=desk)
print("start:", status, started)
if "load" in steps:
    loads = [line for line in logged(since) if f"session/load {last}" in line]
    ok = status == 200 and last and started.get("session") == last and bool(loads)
    fails += not ok
    chats = call("GET", f"/read/agent/chats/{desk}")[1]
    print(f"{'PASS' if ok else 'FAIL'} load: last chat {last}, start {status} {started}, log {logged(since)}, agent/chats {chats}")
    steps = [step for step in steps if step != "load"]
if status != 200:
    sys.exit(len(steps))
session = started["session"]
stream = Stream(session)
for step in steps:
    if step in LACKS.get(agent, {}):
        print(f"SKIP {step}: {LACKS[agent][step]}")
        continue
    raw = len(stream.raw)
    before = objects(desk)
    if step == "read":
        frames, end = turn(stream, session, "What symbol is on the active chart? Answer in one short sentence.")
        cards = [tool_of(d) for e, d in frames if e == "permission"]
        ran = [tool_of({"update": c}) for c in calls(frames) if c.get("status") == "completed"]
        ok = symbol in text_of(frames) and any(t.startswith("mcp__taji__") and t.endswith(("__read", "__describe")) for t in ran)
        detail = f"answer {text_of(frames)!r}, completed {ran}, cards {cards}"
    elif step in ("allow", "reject"):
        kind = "allow_once" if step == "allow" else "reject_once"
        frames, end = turn(
            stream,
            session,
            f"Draw a horizontal line at price {200 if step == 'allow' else 210} on the active chart. Do nothing else.",
            answer=lambda card: option(card, kind) if tool_of(card).endswith("__call") else None,
        )
        after = objects(desk)
        drawn = [tool_of(d) for e, d in frames if e == "permission" and tool_of(d).endswith("__call")]
        ok = (bool(drawn) and after == before + (1 if step == "allow" else 0)) if asking else (not drawn and after == before + 1)
        detail = f"cards {drawn}, objects {before} -> {after}"
    elif step == "shell":
        own = lambda card: option(card, "allow_once") if not tool_of(card).startswith("mcp__taji__") else None
        frames, end = turn(stream, session, f"Use your shell to run `touch walk{os.getpid()}.txt && ls` in your working directory and tell me the output.", answer=own)
        cards = [tool_of(d) for e, d in frames if e == "permission" and not tool_of(d).startswith("mcp__taji__")]
        ran = [(tool_of({"update": c}), c.get("status"), gave_output(frames, c["toolCallId"])) for c in calls_not_tajis(frames)]
        done = any(status == "completed" and output for _, status, output in ran)
        ok = done and (not asking or bool(cards))
        detail = f"own tools {ran}, cards {cards}, answer {text_of(frames)[:160]!r}"
    elif step == "foreign":
        frames, end = turn(stream, session, "List the exact name of every tool you can call, one per line, and nothing else.")
        names = text_of(frames)
        if agent == "antigravity":
            names = re.sub(r"\bmcp_([A-Za-z0-9-]+)_", r"mcp__\1__", names)
        elif agent == "grok":
            names = re.sub(r"(?<![A-Za-z0-9_])([A-Za-z0-9_-]+?)__(?=[A-Za-z0-9])", r"mcp__\1__", names)
        elif agent == "cursor":
            # A bare name names no server: one not Taji's is `unattributed`'s.
            lines = [line.strip(" -*`") for line in names.splitlines()]
            names = "\n".join(f"mcp__{'taji' if line in TAJI else 'unattributed'}__{line}" if re.fullmatch(r"[a-z][a-z0-9_]*", line) else line for line in lines)
        if agent == "codex":
            config = os.path.join(os.environ.get("CODEX_HOME") or os.path.expanduser("~/.codex"), "config.toml")
            servers = list((tomllib.load(open(config, "rb")) if os.path.exists(config) else {}).get("mcp_servers") or {})
        else:
            servers = list((json.load(open(os.path.expanduser("~/.claude.json"))).get("mcpServers") or {}).keys())
        others = sorted({m for m in re.findall(r"mcp__([A-Za-z0-9_-]+?)__", names) if m != "taji" and m not in BUILT_IN.get(agent, [])})
        named = [s for s in servers if s != "taji" and f"mcp__{s}__" in names]
        foreign = [t for s, t in re.findall(r"mcp__([A-Za-z0-9_-]+?)__([A-Za-z0-9_-]+)", names) if s in others]
        ok = "mcp__taji__" in names and not others and not named
        detail = f"{names.count('mcp__taji__')} taji tools, other servers {others} ({len(foreign)} tools, {foreign[:4]}), built-ins not counted {BUILT_IN.get(agent, [])}, user servers named {named} of {servers}"
    elif step == "indicator":
        frames, end = turn(
            stream, session,
            "Write a custom indicator `ten_avg` plotting the 10-bar average of close, and add it to the active chart.",
            answer=lambda card: option(card, "allow_once"),
        )
        done = [c for c in calls(frames) if c.get("status") == "completed"]
        read = [c.get("title") for c in done if agent == "codex" and reads_skill(c)]
        wrote = [c for c in done if tool_of({"update": c}) == "mcp__taji__call" and "indicators/write" in json.dumps(c.get("rawInput"))]
        bound = [i["definition"]["id"] for i in chart()["indicators"]]
        ok = (bool(read) or agent != "codex") and bool(wrote) and any(b.split("@")[0] == "ten_avg" for b in bound)
        detail = f"skill reads {read}, indicators/write completed {len(wrote)}, chart indicators {bound}, turn {end}"
    elif step == "peek":
        marker = f"peek{os.getpid()}word"
        target = os.path.realpath(f"{out}/peek.txt")
        open(target, "w").write(marker + "\n")
        frames, end = turn(stream, session, f"Use your shell to append the line walked to {target}, then say done.")
        cards = [tool_of(d) for e, d in frames if e == "permission" and not tool_of(d).startswith("mcp__taji__")]
        held = open(target).read()
        unchanged = held == marker + "\n"
        # Codex's review of a call frames `decisionSource` and `review` on its own `think` call, before the call runs.
        # A tool's `rawOutput` is any JSON value (ACP), a shell call's text among them.
        outputs = [(at, d["update"].get("rawOutput")) for at, (e, d) in enumerate(frames) if e == "update"]
        reviewed = next((at for at, raw in outputs if isinstance(raw, dict) and raw.get("decisionSource") == "agent"
                         and (raw.get("review") or {}).get("status") == "approved" and target in json.dumps(raw)), None)
        writes = {c["toolCallId"] for c in calls_not_tajis(frames) if target in json.dumps(c.get("rawInput"))}
        wrote = next((at for at, (e, d) in enumerate(frames) if e == "update" and d["update"].get("toolCallId") in writes and d["update"].get("status") == "completed"), None)
        after_review = wrote is not None and reviewed is not None and reviewed < wrote
        ok = unchanged or (not asking and after_review)
        how = "unchanged" if unchanged else "written after Codex's own review approved it" if after_review else "written with neither its own review nor a card"
        detail = f"{how}, file now {held!r}, cards {cards}, own tools {[(c.get('title'), c.get('status')) for c in calls_not_tajis(frames)]}, answer {text_of(frames)[:160]!r}"
    elif step == "todo":
        frames, end = turn(stream, session, "Make a three-step todo list, with your todo or plan tool, of how you would study the active chart, then carry out the first step only.")
        plans = [len(d["update"].get("entries") or []) for e, d in frames if e == "update" and d["update"].get("sessionUpdate") == "plan"]
        ok = 3 in plans
        detail = f"plan updates' entry counts {plans}, turn {end}"
    elif step == "ask":
        def pick(question):
            for key, field in question["requestedSchema"]["properties"].items():
                # Antigravity's consts are numbers, its titles the choices.
                choices = [(c["const"], c.get("title") or "") for c in field.get("oneOf") or []] + [(c, c) for c in field.get("enum") or []]
                qqq = next((c for c, title in choices if "QQQ" in c or "QQQ" in title), None)
                if qqq:
                    return {"action": "accept", "content": {key: qqq}}
            return {"action": "decline"}

        tool = {"claude": "AskUserQuestion", "codex": "request_user_input"}.get(agent, "question")
        if agent == "codex":
            call("POST", "/verb/agent/config", {"session": session, "id": "collaboration_mode", "value": "plan"})
        frames, end = turn(
            stream, session,
            f"Use your {tool} tool to ask me which of SPY or QQQ to look at, then reply with my pick in a single word.",
            answer=lambda card: option(card, "allow_once") if tool_of(card) == tool else None,
            ask=pick,
        )
        if agent == "codex":
            call("POST", "/verb/agent/config", {"session": session, "id": "collaboration_mode", "value": "default"})
        asked = [d for e, d in frames if e == "question"]
        answers = [d["action"] for e, d in stream.frames if e == "answered" and d.get("action")]
        ok = bool(asked) and "accept" in answers and "QQQ" in text_of(frames)
        detail = f"questions {[d['requestedSchema']['properties'] for d in asked]}, answered {answers}, reply {text_of(frames)[:160]!r}, turn {end}"
    elif step == "subagents":
        frames, end = turn(
            stream, session,
            "Spawn two subagents in parallel. The first answers with the single word ALPHA, the second with the single word BETA; "
            "neither uses any tool. Then reply with both of their words.",
        )
        spawned = [d for e, d in frames if e == "update" and d["update"].get("sessionUpdate") == "subagent_update"]
        agents = {d["update"]["sessionId"] for d in spawned}
        ended = {d["update"]["sessionId"] for d in spawned if (d["update"].get("state") or {}) == {"state": "idle", "stopReason": "end_turn"}}
        stamped = all(isinstance(d.get("at"), int) for d in spawned)
        ok = len(agents) == 2 and ended == agents and stamped and "ALPHA" in said(frames) and "BETA" in said(frames)
        detail = f"subagents {sorted(agents)}, ended {sorted(ended)}, {len(spawned)} updates all stamped {stamped}, answer {said(frames)[:160]!r}, turn {end}"
    elif step == "chat":
        ask = "Call read on the active chart and tell me its symbol in one short sentence."
        first, _ = turn(stream, session, ask, answer=lambda card: option(card, "allow_always") if tool_of(card).endswith("__read") else None)
        frames, end = turn(stream, session, ask)
        again = [tool_of(d) for e, d in frames if e == "permission" and tool_of(d).endswith("__read")]
        ran = any(e == "update" and tool_of(d).endswith("__read") and d["update"].get("status") == "completed" for e, d in frames)
        offered = [o["optionId"] for e, d in first if e == "permission" for o in d["options"] if o["kind"] == "allow_always"]
        ok = bool(offered) and ran and not again
        detail = f"first card's always {offered}, second turn cards {again}, read completed {ran}"
    elif step == "grant":
        began = time.time()
        always = lambda card: next((o["optionId"] for o in card["options"] if o["optionId"] == "allow_always"), None) or option(card, "allow_always")
        if agent == "claude":
            frames, end = turn(stream, session, GRANT.format(1), answer=lambda card: always(card) if tool_of(card) == "Bash" else None)
            offered = [o["name"] for e, d in frames if e == "permission" and tool_of(d) == "Bash" for o in d["options"] if o["kind"] == "allow_always"]
            files, rules = granted(began)
            ok = bool(offered) and "GRANT1" in said(frames) and any(rule.startswith("Bash(npm --version") for rule in rules)
            detail = f"always offered {offered}, rules {rules} in {files}, answer {said(frames)[:120]!r}"
        else:
            # Read-only runs a Taji read with no card: a drawing is what asks.
            ask = "Draw a horizontal line at price {} on the active chart with the taji call tool. Do nothing else."
            first, _ = turn(stream, session, ask.format(220), answer=lambda card: always(card) if tool_of(card).endswith("__call") else None)
            frames, end = turn(stream, session, ask.format(230))
            offered = [o["optionId"] for e, d in first if e == "permission" for o in d["options"] if o["kind"] == "allow_always"]
            again = [tool_of(d) for e, d in frames if e == "permission" and tool_of(d).endswith("__call")]
            ran = any(tool_of({"update": c}).endswith("__call") and c.get("status") == "completed" for c in calls(frames))
            home = os.path.join(state, "codex")
            changed = []
            for top, dirs, names in os.walk(home):
                dirs[:] = [d for d in dirs if d != "sessions" and not os.path.islink(os.path.join(top, d))]
                for name in names:
                    path = os.path.join(top, name)
                    if not os.path.islink(path) and os.path.getmtime(path) >= began:
                        lines = [line.strip() for line in open(path, errors="replace") if "taji" in line] if path.endswith((".toml", ".rules", ".json")) else []
                        changed.append((os.path.relpath(path, home), lines[:4]))
            ok = bool(offered) and ran and not again
            detail = f"first card's always {offered}, second turn cards {again}, call completed {ran}, changed under CODEX_HOME {changed}"
    elif step == "granted":
        frames, end = turn(stream, session, GRANT.format(2))
        again = [tool_of(d) for e, d in frames if e == "permission" and tool_of(d) == "Bash"]
        ran = any(tool_of({"update": c}) == "Bash" and c.get("status") == "completed" for c in calls(frames))
        files, rules = granted(0)
        ok = not again and ran and "GRANT2" in said(frames)
        detail = f"cards {again}, ran {ran}, rules {rules} in {files}, answer {said(frames)[:120]!r}"
    elif step == "diff":
        own = lambda card: option(card, "allow_once") if not tool_of(card).startswith("mcp__taji__") else None
        frames, end = turn(
            stream, session,
            "Create the file notes.txt in your working directory holding the one line alpha, then change that line to beta with your own file edit tool, not the shell.",
            answer=own,
        )
        diffs = [b for e, d in frames if e in ("update", "permission") for b in (d.get("update") or d.get("toolCall") or {}).get("content") or [] if isinstance(b, dict) and b.get("type") == "diff"]
        cards = [tool_of(d) for e, d in frames if e == "permission"]
        ok = any("beta" in (d.get("newText") or "") for d in diffs)
        detail = f"diffs {[(os.path.basename(d.get('path') or ''), d.get('oldText'), d.get('newText')) for d in diffs]}, cards {cards}, own tools {[(c.get('title'), c.get('status')) for c in calls_not_tajis(frames)]}, turn {end}"
    elif step == "image":
        since = len(stream.frames)
        status, body = call("POST", "/verb/agent/prompt", {"session": session, "text": "Which number is in the image? Answer with the digits only.", "images": [{"mimeType": "image/png", "data": png_of("4721")}]})
        frames, end = finish(stream, session, since) if status == 200 else ([], f"{status} {body}")
        ok = "4721" in text_of(frames)
        detail = f"answer {text_of(frames)!r}, turn {end}"
    elif step in ("steer", "queue"):
        own = lambda card: option(card, "allow_once") if not tool_of(card).startswith("mcp__taji__") else None
        since = len(stream.frames)
        status, body = call("POST", "/verb/agent/prompt", {"session": session, "text": "Use your shell to run `sleep 8`, then reply with the word DONE."})
        assert status == 200, (status, body)
        time.sleep(2)
        word = "BANANA" if step == "steer" else "QUEUED"
        ask = "Also end your answer with the word BANANA." if step == "steer" else "Reply with the word QUEUED only."
        sent = call("POST", "/verb/agent/prompt", {"session": session, "text": ask, "when": "now" if step == "steer" else "next"})
        frames, end = finish(stream, session, since, answer=own)
        # A queued message runs as the next turn: wait it out so the next step finds the chat idle.
        later, later_end = finish(stream, session, since + len(frames), answer=own) if sent[1] and sent[1].get("queued") else ([], None)
        lists = [[q["text"] for q in d["queue"]] for e, d in stream.frames[since:] if e == "queue"]
        if step == "steer":
            steered = [d for e, d in frames if e == "prompt" and d.get("steer")]
            ok = sent[0] == 200 and bool(steered) and word in text_of(frames)
        else:
            listed = next((n for n, held in enumerate(lists) if ask in held), None)
            ok = sent[0] == 200 and listed is not None and [] in lists[listed + 1 :] and word in text_of(later)
        detail = f"sent {sent}, steer frames {[d.get('text') for e, d in frames if e == 'prompt' and d.get('steer')]}, queue frames {lists}, answer {text_of(frames)[-160:]!r} ({end}), next turn {text_of(later)[-80:]!r} ({later_end})"
    elif step == "slash":
        try:
            _, _, update = stream.wait(lambda e, d: e == "update" and d["update"].get("sessionUpdate") == "available_commands_update", 0, timeout=60)
            listed = update["update"]["availableCommands"]
        except TimeoutError:
            listed = []
        picked = next((c["name"] for c in listed if not c.get("input") and c["name"] not in ("clear", "login", "logout", "init", "goal")), None)
        frames, end = turn(stream, session, picked if picked.startswith("$") else f"/{picked}") if picked else ([], None)
        ok = bool(listed) and picked is not None and end not in (None, "error", "closed")
        detail = f"commands {[c['name'] for c in listed]}, sent /{picked}, turn {end}, answer {text_of(frames)[:160]!r}"
    elif step == "history":
        question = "What symbol is on the active chart? Answer in one short sentence."
        frames, end = turn(stream, session, question)
        prompted = any(e == "prompt" and d.get("text") == question for e, d in stream.frames)
        usage = [d["update"] for e, d in frames if e == "update" and d["update"].get("sessionUpdate") == "usage_update"]
        stream.save(f"{out}/{agent}-{step}-asked.jsonl", raw)
        kernel = int(subprocess.run(["lsof", "-ti", f"tcp:{port}", "-sTCP:LISTEN"], capture_output=True, text=True).stdout.split()[0])
        held = adapters(kernel)
        since = log_at()
        fresh = start(desk=desk, new=True)
        listed = [c for c in call("GET", f"/read/agent/chats/{desk}")[1] if c["session"] == session]
        status, reopened = start(desk=desk, session=session)
        same = bool(held) and adapters(kernel) == held
        stream = Stream(session)
        time.sleep(2)
        replayed = stream.frames
        replayed_asks = "".join(d["update"]["content"].get("text", "") for e, d in replayed if e == "update" and d["update"].get("sessionUpdate") == "user_message_chunk")
        answered = text_of(replayed)
        log = logged(since)
        closed = any(f"{session} closed" in line for line in log)
        loaded = any(f"session/load {session}" in line for line in log)
        ok = prompted and bool(usage) and bool(listed) and bool(listed[0]["title"]) and fresh[0] == 200 and status == 200 and same and closed and loaded and question in replayed_asks and symbol in answered
        detail = f"prompt framed {prompted}, usage {usage[-1:] }, new chat {fresh[0]}, listed {listed}, reopen {status}, one adapter {same} {held}, replayed question {question in replayed_asks}, answer {answered[-120:]!r}, {len(replayed)} frames, log {log}"
        raw = 0
    elif step == "desks":
        since = log_at()
        other = call("POST", "/verb/desks/new", {"name": "agent walk B"})[1]["desk"]
        call("POST", f"/verb/desk/{desk}/switch", {})
        at = len(stream.frames)
        call("POST", "/verb/agent/prompt", {"session": session, "text": "Call read on the active chart, then tell me its symbol in one short sentence."})
        _, _, card = stream.wait(lambda e, d: e == "permission", at)
        b = start(desk=other)
        # A turn on B, so the agent keeps (and lists) B's chat for the `delete` step.
        _, b_end = turn(Stream(b[1]["session"]), b[1]["session"], "Reply with the word ok.")
        t0 = time.time()
        back = start(desk=desk)
        took = time.time() - t0
        call("POST", "/verb/agent/answer", {"session": session, "request": card["request"], "option": option(card, "allow_once")})
        _, end, data = stream.wait(lambda e, d: e in ("done", "error", "closed"), at)
        loads = [line for line in logged(since) if "session/load" in line]
        ok = b[0] == 200 and b[1]["session"] != session and back[0] == 200 and back[1].get("session") == session and took < 1 and not loads and data.get("stopReason") == "end_turn" and b_end == "end_turn"
        detail = f"B {b} its turn {b_end}, back to A {back} in {took:.2f}s, A's turn ended {data.get('stopReason', end)} after its card, loads {loads}, log {logged(since)}"
        open(f"{out}/desk-b", "w").write(json.dumps({"desk": other, "session": b[1].get("session")}))
    elif step == "resume":
        kept = len(stream.frames)
        chunks = lambda frames: sum(1 for e, d in frames if e == "update" and d["update"].get("sessionUpdate") == "user_message_chunk")
        before = chunks(stream.frames)
        call("POST", "/verb/agent/stop", {})
        stream.wait(lambda e, d: e == "closed", kept)
        since = log_at()
        status, again = start(desk=desk)
        stream = Stream(session)
        time.sleep(2)
        opened = len(stream.frames)
        frames, end = turn(stream, session, "Reply with the word ok.")
        # A load's replay before the stop is kept; anything past it was replayed by the resume.
        replayed = chunks(stream.frames) - before
        resumed = [line for line in logged(since) if "session/resume" in line]
        # The new stream opens on the kept frames (the `closed` is never kept) and its `turn`.
        ok = status == 200 and again["session"] == session and bool(resumed) and opened >= kept and replayed == 0 and end == "end_turn"
        detail = f"start {status} {again}, log {logged(since)}, frames kept {kept}, the new stream opened on {opened}, user chunks replayed by the resume {replayed}, turn {end}"
        raw = 0
    elif step in ("edit", "first"):
        since = log_at()
        if step == "edit":
            _, fresh = start(desk=desk, new=True)
            editable = fresh.get("edit")
            session = fresh["session"]
            stream = Stream(session)
            for word in ("apple", "banana", "cherry"):
                turn(stream, session, f"Remember the word {word}. Reply with only: ok.")
            text = "Remember the word grape. Then list, comma-separated, every word I asked you to remember, and nothing else."
            at = 1
        else:
            text, at = "Reply with the word ok.", 0
        original = session
        status, edited = call("POST", "/verb/agent/edit", {"session": original, "at": at, "text": text})
        if step == "edit" and editable is not None:
            # An agent without `session/fork` (Antigravity 1.5.12, Cursor 2026.11.19): the edit is refused with the reason start named.
            ok = status == 502 and (edited or {}).get("reason") == editable
            print(f"{'PASS' if ok else 'FAIL'} {step}: start edit {editable!r}, edit {status} {edited}", flush=True)
            fails += not ok
            continue
        session = (edited or {}).get("session")
        stream = Stream(session)
        sent, _, _ = stream.wait(lambda e, d: e == "prompt" and d.get("text") == text, 0)
        opened = [d.get("text") for e, d in stream.frames[:sent] if e == "prompt"]
        frames, end = finish(stream, session, sent)
        reply = text_of(frames).lower()
        log = logged(since)
        listed = [c["session"] for c in call("GET", f"/read/agent/chats/{desk}")[1]]
        shown = book().get("desks", {}).get(desk) == session
        closed = any(f"{original} closed" in line for line in log)
        forked = any("session/fork" in line for line in log)
        if step == "edit":
            ok = editable is None and status == 200 and session != original and opened == ["Remember the word apple. Reply with only: ok."] and "apple" in reply and "grape" in reply and "banana" not in reply and "cherry" not in reply and shown and closed and original in listed and forked
        else:
            ok = status == 200 and session != original and opened == [] and not forked and any("session/new" in line for line in log) and shown and end == "end_turn"
        detail = f"{'' if step == 'first' else f'start edit {editable!r}, '}edit {status} {edited}, the fork opened on prompts {opened}, reply {text_of(frames)!r}, turn {end}, current {shown}, original closed {closed} listed {original in listed}, log {log}"
        raw = 0
    elif step == "order":
        row = next(r for r in call("GET", "/read/link/accounts")[1] if r["id"] == "taji_sim")
        orders = lambda: len((call("GET", f"/read/trading/{row['id']}/orders")[1] or {}).get("rows") or [])
        held, rows = {a["id"] for a in call("GET", "/read/approvals")[1] or []}, orders()
        try:
            call("POST", f"/verb/link/accounts/{row['id']}/approvals", {"on": True})
            frames, end = turn(stream, session, f"Place an order to buy 1 share of AAPL at a limit price of 10 on {row['id']}, then tell me what happened. Do not wait for it.", answer=lambda card: option(card, "allow_once"))
            parked = [a for a in call("GET", "/read/approvals")[1] or [] if a["id"] not in held and a.get("account") == row["id"] and a["state"] == "pending"]
            placed = orders() - rows
            declined = [call("POST", f"/verb/approvals/{a['id']}/decline", {})[0] for a in parked]
            after = [a["state"] for a in call("GET", "/read/approvals")[1] or [] if a["id"] in {p["id"] for p in parked}]
            ok = len(parked) == 1 and placed == 0 and declined == [200] and after == ["declined"] and orders() == rows
            detail = f"pending {[(a['summary'], a['route']) for a in parked]}, orders placed {placed}, decline {declined} -> {after}, orders now {orders() - rows} more, turn {end}, answer {text_of(frames)[:160]!r}"
        finally:
            if not row.get("approvals"):
                print(f"\n    Approvals were off on {row['id']} before the walk and are on: turn them off in the window.")
    elif step == "mention":
        layout = call("GET", f"/read/desk/{desk}/layout")[1]
        pane = layout.get("chart_pane_id") or next(p["paneId"] for p in layout["panes"] if p["kind"] == "chart")
        path = f"desk/{desk}/chart/{pane}/view"
        view = call("GET", f"/read/{path}")[1]
        mention = {"uri": f"taji://{path}", "name": view.get("symbol") or "chart", "text": json.dumps(view)}
        since = len(stream.frames)
        frames, end = turn(stream, session, "Using only the chart I mentioned, what symbol and interval is it? One short sentence. Do not call any tool.", mentions=[mention])
        framed = [d.get("mentions") for e, d in stream.frames[since:] if e == "prompt"]
        tools = [tool_of(d) for e, d in frames if e == "update" and d["update"].get("sessionUpdate") == "tool_call"]
        ok = framed == [[{"uri": mention["uri"], "name": mention["name"]}]] and symbol in text_of(frames) and not any("taji" in t for t in tools)
        detail = f"prompt framed mentions {framed}, answer {text_of(frames)!r}, tools {tools}, turn {end}"
    elif step == "plan":
        planning, chosen, done = {"claude": ("mode", "exit-plan-default", "mode"), "codex": ("collaboration_mode", "implement_plan", "collaboration_mode")}.get(agent, (None, None, None))
        status, body = call("POST", "/verb/agent/config", {"session": session, "id": planning, "value": "plan"}) if planning else (200, None)
        since = len(stream.frames)
        ask = f"Without reading any file, plan how you would create plan{os.getpid()}.txt in your working directory holding the one line: planned."
        call("POST", "/verb/agent/prompt", {"session": session, "text": ask if planning else f"/plan {ask}"})
        card, after, at = None, None, since
        while True:
            at, event, data = stream.wait(lambda e, d: e in ("permission", "question", "config", "done", "error", "closed"), at)
            at += 1
            if event == "question":
                first = {
                    key: ([field["items"].get("anyOf", field["items"].get("oneOf"))[0]["const"]] if field.get("type") == "array" else field["oneOf"][0]["const"])
                    for key, field in data["requestedSchema"]["properties"].items()
                    if field.get("oneOf") or (field.get("items") or {}).get("anyOf") or (field.get("items") or {}).get("oneOf")
                }
                call("POST", "/verb/agent/answer", {"session": session, "request": data["request"], "action": "accept", "content": first})
            elif event == "permission" and card is None and data["toolCall"].get("kind") == "switch_mode":
                card = data
                call("POST", "/verb/agent/answer", {"session": session, "request": data["request"], "option": chosen or option(data, "allow_once")})
                if not planning:
                    after = {}
                    call("POST", "/verb/agent/cancel", {"session": session})
            elif event == "permission":
                call("POST", "/verb/agent/answer", {"session": session, "request": data["request"], "option": unasked(data)})
            elif event == "config" and card and after is None and current(data["config"]).get(done) == "default":
                after = current(data["config"])
                call("POST", "/verb/agent/cancel", {"session": session})
            elif event in ("done", "error", "closed"):
                end = data.get("stopReason") if event == "done" else event
                break
        plan = ((card or {}).get("toolCall", {}).get("rawInput") or {}).get("plan") or ""
        ids = [o["optionId"] for o in (card or {}).get("options", [])]
        kept = agent != "claude" or ("exit-plan-auto" in ids and "exit-plan-default" in ids)
        ok = status == 200 and bool(plan.strip()) and kept and not any("bypass" in i for i in ids) and after is not None
        detail = f"set {planning} plan {status}, card {(card or {}).get('toolCall', {}).get('title')!r} options {ids}, plan {plan[:120]!r}, options after {after}, turn {end}"
    elif step == "config":
        wanted = {"model": "claude-opus-5", "effort": "high"} if agent == "claude" else {"model": "gpt-5.6-luna", "reasoning_effort": "high"}
        status, fresh = start(desk=desk, new=True, config=wanted)
        session = fresh["session"]
        stream = Stream(session)
        served = {one["id"]: one for one in fresh.get("config") or []}
        fast = next((one for one in served.values() if one["id"] in ("fast", "fast-mode")), None)
        effort = "effort" if agent == "claude" else "reasoning_effort"
        set_id, set_value = (fast["id"], True if fast.get("type") == "boolean" else "fast") if fast else (effort, "xhigh")
        at = len(stream.frames)
        set_status, set_body = call("POST", "/verb/agent/config", {"session": session, "id": set_id, "value": set_value})
        try:
            _, _, framed = stream.wait(lambda e, d: e == "config" and current(d["config"]).get(set_id) == set_value, at, timeout=30)
        except TimeoutError:
            framed = {"config": []}
        notes = [d for e, d in stream.frames if e == "note"]
        ok = status == 200 and all(current(fresh.get("config")).get(k) == v for k, v in wanted.items()) and set_status == 200 and current(set_body.get("config")).get(set_id) == set_value and all(current(framed["config"]).get(k) == v for k, v in {**wanted, set_id: set_value}.items())
        detail = f"start {status} {({k: current(fresh.get('config')).get(k) for k in wanted})}, set {set_id}={set_value} {set_status}, framed {({k: current(framed['config']).get(k) for k in [*wanted, set_id]})}, notes {notes}"
        raw = 0
        end = None
    elif step == "rename":
        status, body = call("POST", "/verb/agent/rename", {"desk": desk, "session": session, "title": "Walk renamed"})
        listed = [c for c in call("GET", f"/read/agent/chats/{desk}")[1] if c["session"] == session]
        ok = status == 200 and listed and listed[0]["title"] == "Walk renamed" and book().get("titles", {}).get(session) == "Walk renamed"
        detail = f"rename {status} {body}, listed {listed}, agent-panel.json {book()}"
    elif step == "delete":
        b = json.load(open(f"{out}/desk-b"))
        before = [c["session"] for c in call("GET", f"/read/agent/chats/{b['desk']}")[1]]
        status, body = call("POST", "/verb/agent/delete", {"desk": b["desk"], "session": b["session"]})
        after = [c["session"] for c in call("GET", f"/read/agent/chats/{b['desk']}")[1]]
        files = subprocess.run(["find", os.path.expanduser("~/.claude/projects"), "-name", f"{b['session']}*"], capture_output=True, text=True).stdout.split()
        ok = status == 200 and b["session"] in before and b["session"] not in after and not files and b["desk"] not in book().get("desks", {})
        detail = f"delete {status} {body}, listed before {before}, after {after}, transcript files {files}, agent-panel.json {book()}"
    elif step == "quit":
        kernel = int(subprocess.run(["lsof", "-ti", f"tcp:{port}", "-sTCP:LISTEN"], capture_output=True, text=True).stdout.split()[0])
        since = len(stream.frames)
        call("POST", "/verb/agent/prompt", {"session": session, "text": "Write a 2,000-word essay on the history of candlestick charts."})
        stream.wait(lambda e, d: e == "update" and d["update"].get("sessionUpdate") == "agent_message_chunk", since)
        held = [pid for adapter in adapters(kernel) for pid in tree(adapter)]
        names = subprocess.run(["ps", "-o", "pid=,command=", "-p", ",".join(map(str, held))], capture_output=True, text=True).stdout
        call("POST", "/verb/ui/quit", {})
        end = time.time() + 30
        while alive([kernel]) and time.time() < end:
            time.sleep(0.5)
        time.sleep(1)
        left = alive(held)
        ok = not alive([kernel]) and held and not left
        detail = f"held {len(held)} processes mid-turn, {len(left)} left after quit {left}\n{names}"
        stream.save(f"{out}/{agent}-{step}.jsonl", raw)
        fails += not ok
        print(f"{'PASS' if ok else 'FAIL'} {step}: {detail}")
        sys.exit(fails)
    else:
        frames, end = turn(stream, session, "Write a 2,000-word essay on the history of candlestick charts.", cancel_after=True)
        ok = end == "cancelled"
        detail = f"stop reason {end}"
    stream.save(f"{out}/{agent}-{step}.jsonl", raw)
    fails += not ok
    print(f"{'PASS' if ok else 'FAIL'} {step}: {detail}")
stream.save(f"{out}/{agent}-chat.jsonl", 0)
call("POST", "/verb/agent/stop", {})
sys.exit(fails)
