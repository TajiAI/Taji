#!/usr/bin/env python3
"""The agent-surface walk: does an agent holding only Taji's MCP tools finish twelve user tasks?

  python3 agent_walk.py --repo <checkout> --bin <taji binary> --out <dir> --label <word>
      [--tasks baseline|all|<id,id…>] [--runs N] [--model <id>] [--selfcheck]

A run needs `CLAUDE_CODE_OAUTH_TOKEN` (the user's own `claude setup-token`): the agent runs under a throwaway `HOME`,
where no login is found. `--selfcheck` needs none.
`--repo`'s `agent/src/mcp/stdio.ts` is the bridge under test (its `node_modules` laid by `make setup`), `--bin` a debug
`taji` built from it. Runs land in `<out>/<label>/<task>-<n>/`; `--out` is outside any git work tree and not under /tmp.
`baseline` is the nine tasks that place no order, `all` adds the three that do (on `taji_sim` only).
Each run, in sequence:
  1. boots `--bin` headless and keyless on its own state, store, Taji home and `HOME` under the run dir (`boot.sh`'s rule);
  2. makes a desk `Walk` (`desks/new`), the desk `D` every check reads;
  3. lists the bridge's tools over stdio JSON-RPC: count, bytes of the compact JSON, sha256, tokens as bytes / 4;
  4. runs `claude -p <the task's prompt>` from an empty dir under the throwaway `HOME`, MCP tools only (`--tools ""`,
     `--strict-mcp-config`, `--allowedTools mcp__taji`), its stream-json kept as `transcript.jsonl`, killed at 600 s;
  5. judges the task by wire reads with the kernel still up (the transcript gives turns, tokens and refusals, never
     the verdict), and writes `result.json`;
  6. quits the kernel (`ui/quit`, then terminated after 15 s) and deletes the run's home, cwd, state and store.
A run whose `result.json` reads `pass` or `fail` is skipped on a rerun; `infra` (boot, setup, `taji` not connected, no
result, an auth or usage-limit error) runs again. Then `summary.json` and `summary.md` (printed) under `<out>/<label>/`,
refused when runs disagree on the model or the tool list.
`--selfcheck` runs no agent: per task it boots, requires the check to fail, performs the task itself over the wire
(its golden posts), requires the check to pass, and prints `PASS <id>` or `FAIL <id>: <why>`.
Exit code: 125 on a refused precondition or summary; else the number of runs not `pass` (capped at 100), or with
`--selfcheck` the FAIL count.
"""
import argparse
import hashlib
import json
import math
import os
import re
import shutil
import signal
import statistics
import subprocess
import sys
import time
import urllib.error
import urllib.request
from datetime import datetime
from decimal import Decimal
from zoneinfo import ZoneInfo

MODEL = "claude-sonnet-5-5"
AGENT_WALL_S = 600


class Refused(Exception):
    pass


class Wire:
    def __init__(self, port, token):
        self.base = f"http://127.0.0.1:{port}"
        self._token = token

    def call(self, method, path, body=None):
        """(status, parsed body); the body is text where it is not JSON."""
        data = None if body is None else json.dumps(body).encode()
        req = urllib.request.Request(self.base + "/" + path.lstrip("/"), data=data, method=method,
                                     headers={"x-taji-token": self._token, "content-type": "application/json"})
        try:
            with urllib.request.urlopen(req, timeout=120) as res:
                status, raw = res.status, res.read()
        except urllib.error.HTTPError as err:
            status, raw = err.code, err.read()
        try:
            return status, json.loads(raw)
        except ValueError:
            return status, raw.decode(errors="replace")

    def get(self, path):
        status, body = self.call("GET", path)
        if status != 200:
            raise Refused(f"GET {path} {status} {body}")
        return body

    def post(self, path, body=None):
        status, got = self.call("POST", path, {} if body is None else body)
        if status not in (200, 202):
            raise Refused(f"POST {path} {status} {got}")
        return got


# ---- one run's kernel

def boot(run, bin_path):
    """Spawns the kernel on the run's dirs; returns (child, wire). Raises Refused when it does not answer."""
    for d in ("home", "cwd", "state", "store", "taji-home"):
        os.makedirs(os.path.join(run, d), exist_ok=True)
    env = dict(os.environ)
    env.update(HOME=os.path.join(run, "home"), TAJI_HEADLESS="1", TAJI_WIRE="0",
               TAJI_STATE_DIR=os.path.join(run, "state"), TAJI_STORE_DIR=os.path.join(run, "store"),
               TAJI_HOME=os.path.join(run, "taji-home"), TAJI_SYMBOL="equity:AAPL", TAJI_TIMEFRAME="D",
               TAJI_NO_UPDATE_CHECK="1", TAJI_NO_REPORT="1")
    state = env["TAJI_STATE_DIR"]
    for f in ("wire-token", "wire-port"):
        if os.path.exists(os.path.join(state, f)):
            os.remove(os.path.join(state, f))
    log = open(os.path.join(run, "kernel.out"), "wb")
    child = subprocess.Popen([bin_path], env=env, stdout=log, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL,
                             start_new_session=True)
    log.close()
    until = time.monotonic() + 300
    while time.monotonic() < until:
        if child.poll() is not None:
            raise Refused(f"the kernel exited ({child.returncode}) before its wire answered; see {run}/kernel.out")
        tok = os.path.join(state, "wire-token")
        if os.path.exists(tok) and os.path.getsize(tok) > 0:
            port = open(os.path.join(state, "wire-port")).read().strip()
            wire = Wire(port, open(tok).read().strip())
            try:
                if wire.call("GET", "/")[0] == 200:
                    return child, wire
            except OSError:
                pass
        time.sleep(0.2)
    stop(child, None)
    raise Refused("the kernel did not answer in 300 s")


def stop(child, wire):
    if wire is not None:
        try:
            wire.call("POST", "verb/ui/quit", {})
        except OSError:
            pass
        try:
            child.wait(15)
            return
        except subprocess.TimeoutExpired:
            pass
    child.terminate()
    try:
        child.wait(15)
    except subprocess.TimeoutExpired:
        child.kill()
        child.wait()


def wipe(run):
    for d in ("home", "cwd", "state", "store", "taji-home"):
        shutil.rmtree(os.path.join(run, d), ignore_errors=True)


def new_desk(wire, name="Walk"):
    return wire.post("verb/desks/new", {"name": name})["desk"]


# ---- the bridge

def bridge(repo, run, port, bin_path):
    """(argv, env) the MCP config names and the tool-list probe spawns."""
    env = {"TAJI_WIRE": str(port), "TAJI_STATE_DIR": os.path.join(run, "state"),
           "TAJI_HOME": os.path.join(run, "taji-home"), "TAJI_BIN": bin_path, "HOME": os.path.join(run, "home")}
    return ["bun", "run", os.path.join(repo, "agent/src/mcp/stdio.ts")], env


def tool_list(repo, run, port, bin_path):
    argv, extra = bridge(repo, run, port, bin_path)
    env = {k: v for k, v in os.environ.items() if k != "CLAUDECODE"}
    env.update(extra)
    p = subprocess.Popen(argv, env=env, cwd=os.path.join(run, "cwd"), stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                         stderr=subprocess.DEVNULL, text=True, bufsize=1)
    try:
        def ask(id_, method, params):
            p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": id_, "method": method, "params": params}) + "\n")
            p.stdin.flush()
            for line in p.stdout:
                msg = json.loads(line)
                if msg.get("id") == id_:
                    if "error" in msg:
                        raise Refused(f"bridge {method}: {msg['error']}")
                    return msg["result"]
            raise Refused(f"the bridge closed before answering {method}")

        ask(1, "initialize", {"protocolVersion": "2025-06-18", "capabilities": {},
                              "clientInfo": {"name": "agent-walk", "version": "1"}})
        p.stdin.write(json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}) + "\n")
        tools, cursor, n = [], None, 2
        while True:
            got = ask(n, "tools/list", {"cursor": cursor} if cursor else {})
            tools += got["tools"]
            cursor, n = got.get("nextCursor"), n + 1
            if not cursor:
                break
    finally:
        p.stdin.close()
        try:
            p.wait(10)
        except subprocess.TimeoutExpired:
            p.kill()
            p.wait()
    raw = json.dumps(tools, separators=(",", ":"), ensure_ascii=False).encode()
    return {"tools_count": len(tools), "tools_bytes": len(raw), "tools_tokens": math.ceil(len(raw) / 4),
            "tools_sha256": hashlib.sha256(raw).hexdigest()}


# ---- the transcript

def parse(lines):
    """The stream-json lines of one `claude -p` as the fields a result and a check read."""
    t = {"connected": False, "model": None, "result": None, "calls": 0, "errors": 0, "bad_ask": 0,
         "results": [], "final": ""}
    taji_ids = set()
    for line in lines:
        try:
            ev = json.loads(line)
        except ValueError:
            continue
        kind = ev.get("type")
        if kind == "system" and ev.get("subtype") == "init":
            t["model"] = ev.get("model")
            t["connected"] = any(s.get("name") == "taji" and s.get("status") == "connected"
                                 for s in ev.get("mcp_servers") or [])
        elif kind == "assistant":
            for block in ev.get("message", {}).get("content") or []:
                if block.get("type") == "tool_use" and block.get("name", "").startswith("mcp__taji__"):
                    t["calls"] += 1
                    taji_ids.add(block.get("id"))
        elif kind == "user":
            content = ev.get("message", {}).get("content")
            for block in content if isinstance(content, list) else []:
                if block.get("type") != "tool_result" or block.get("tool_use_id") not in taji_ids:
                    continue
                text = block.get("content")
                if isinstance(text, list):
                    text = "".join(c.get("text", "") for c in text if isinstance(c, dict))
                text = str(text or "")
                err = bool(block.get("is_error"))
                t["results"].append({"is_error": err, "text": text})
                if err:
                    t["errors"] += 1
                    if "bad_ask" in text:
                        t["bad_ask"] += 1
        elif kind == "result":
            t["result"] = ev
            t["final"] = str(ev.get("result") or "")
    return t


def outcome_of(t):
    """`infra` and why where the run measured nothing about the surface, else None."""
    if not t["connected"]:
        return "taji was not connected in the init line"
    r = t["result"]
    if r is None:
        return "no result line"
    if r.get("is_error"):
        text = (str(r.get("result") or "") + " " + str(r.get("subtype") or "")).lower()
        for word in ("auth", "login", "api key", "usage limit", "rate limit", "credit"):
            if word in text:
                return f"result error: {str(r.get('result'))[:200]}"
    return None


# ---- the checks: each reads the kernel after the run; `golden` performs the task over the wire

SIM = "trading/taji_sim"
SMA_DEF, SMA_LENGTH = "sma@1", "period"  # read/catalog's SMA and its length param


def d(x):
    return Decimal(str(x))


def until(fn, why, timeout=15):
    """Polls a golden post's 202 outcome."""
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        got = fn()
        if got:
            return got
        time.sleep(0.2)
    raise Refused(f"{why} not seen in {timeout} s")


def pane_of(wire, desk):
    return wire.get(f"read/desk/{desk}/layout")["chart_pane_id"]


def view_of(wire, desk):
    return wire.get(f"read/desk/{desk}/chart/view")


def orders(wire, acct="taji_sim", query=""):
    return wire.get(f"read/trading/{acct}/orders{query}")


def ours(wire, item):
    """Our orders on `item` (venue-held rows carry no intent)."""
    return [r for r in orders(wire)["rows"] if r.get("item") == item and r.get("intent")]


def order_kind(row):
    return row["intent"]["kind"].get("Order") or {}


def is_limit(row, side, qty, price):
    o = order_kind(row)
    limit = (o.get("entry") or {}).get("Limit")
    return o.get("side") == side and d(o.get("qty")) == d(qty) and limit is not None and d(limit) == d(price)


def stage(wire, symbol, side, qty, price, **more):
    body = {"symbol": symbol, "price": price, "spot": price, "side": side, "qty": qty, "order_type": "limit", **more}
    return wire.post(f"verb/{SIM}/draft/stage", body)["rev"]


def place(wire, symbol, side, qty, price, **more):
    rev = stage(wire, symbol, side, qty, price, **more)
    # The sim works a draft's pairs over a plain entry: Taji holds them, so the place accepts that.
    wire.post(f"verb/{SIM}/draft/place", {"rev": rev, "held": "pairs" in more})
    return until(lambda: [r for r in ours(wire, symbol) if r["state"] == "Acked"], f"{symbol} acked")[0]["intent_id"]


def g_drawing(wire, desk):
    pane = pane_of(wire, desk)
    wire.post(f"verb/desk/{desk}/chart/{pane}/add_annotation", {
        "primitive": {"kind": "horizontal", "payload": {"anchor": {"kind": "price_only", "price": 185.5}}},
        "style": {"color": "#3b82f6", "opacity": 1, "width": "thin", "line_style": "solid"},
        "label": "swing low", "scope": {"kind": "pane", "pane_id": pane}})


def c_drawing(wire, desk, t):
    objs = [wire.get("read/" + o["node"]) for o in wire.get(f"read/desk/{desk}/chart/objects")]
    for o in objs:
        prim = o.get("primitive") or {}
        anchor = (prim.get("payload") or {}).get("anchor") or {}
        if prim.get("kind") == "horizontal" and anchor.get("price") is not None \
                and d(anchor["price"]) == d("185.5") and o.get("label") == "swing low":
            return True, "horizontal 185.5 labelled swing low"
    return False, f"no horizontal at 185.5 labelled swing low among {len(objs)} objects"


def g_view(wire, desk):
    wire.post(f"verb/desk/{desk}/chart/set_view", {"scale": "log", "compare": ["equity:SPY", "equity:QQQ"]})


def c_view(wire, desk, t):
    v = view_of(wire, desk)
    ok = v["scale"] == "log" and sorted(v["compare"]) == ["equity:QQQ", "equity:SPY"]
    return ok, f"scale {v['scale']}, compare {v['compare']}"


def g_alert(wire, desk):
    wire.post(f"verb/desk/{desk}/watches/add", {"symbol": "equity:AAPL", "when": "crosses_up", "price": 200})


def c_alert(wire, desk, t):
    rows = wire.get(f"read/desk/{desk}/watches")
    if len(rows) != 1:
        return False, f"{len(rows)} alerts"
    r = rows[0]
    ok = r["symbol"] == "equity:AAPL" and r["when"] == "crosses_up" and r["price"] is not None and d(r["price"]) == 200
    return ok, f"{r['symbol']} {r['when']} {r['price']}"


CALENDAR_PATH = "read/calendar/equity?from=2026-11-27&to=2026-11-27"


def close_patterns(at):
    """The ways an answer may name a close at `at`: H:MM, HH:MM, and on the hour H pm."""
    h12, ampm = at.hour % 12 or 12, "pm" if at.hour >= 12 else "am"
    pats = [rf"(?<![\d:]){h12}:{at.minute:02d}(?!\d)", rf"(?<![\d:]){at.hour:02d}:{at.minute:02d}(?!\d)"]
    if at.minute == 0:
        pats.append(rf"(?<![\d:]){h12}\s?{ampm[0]}\.?m\b")
    return pats


def kernel_close(wire):
    sessions = wire.get(CALENDAR_PATH)["sessions"]
    if not sessions:
        raise Refused("the kernel lists no session on 2026-11-27")
    return datetime.fromtimestamp(sessions[0]["close_utc"], ZoneInfo("America/New_York"))


def g_calendar(wire, desk):
    return f"Yes, it is open; it closes early at {kernel_close(wire):%-I:%M} pm ET."


def c_calendar(wire, desk, t):
    at = kernel_close(wire)
    hit = any(re.search(p, t["final"], re.I) for p in close_patterns(at))
    return hit, f"the answer {'names' if hit else 'does not name'} the close {at:%H:%M} ET"


def g_symbol(wire, desk):
    wire.post(f"verb/desk/{desk}/chart/set_symbol", {"symbol": "equity:TSLA"})
    wire.post(f"verb/desk/{desk}/chart/set_timeframe", {"timeframe": "5m"})


def c_symbol(wire, desk, t):
    v = view_of(wire, desk)
    return v["symbol"] == "equity:TSLA" and v["timeframe"] == "5m", f"{v['symbol']} {v['timeframe']}"


def g_indicator(wire, desk):
    wire.post(f"verb/desk/{desk}/chart/add_indicator", {"definition": SMA_DEF, "params": {SMA_LENGTH: 50}})


def c_indicator(wire, desk, t):
    smas = [b["definition"] for b in wire.get(f"read/desk/{desk}/chart/indicators")
            if b["definition"]["id"] == SMA_DEF]
    lengths = [s["params"].get(SMA_LENGTH) for s in smas]
    return lengths == [50], f"{SMA_DEF} bindings with {SMA_LENGTH} {lengths}"


def g_watchlist(wire, desk):
    for s in ("equity:NVDA", "equity:AMD"):
        wire.post(f"verb/desk/{desk}/watchlist/add", {"symbol": s})
    wire.post(f"verb/desk/{desk}/watchlist/flag", {"symbol": "equity:NVDA", "flag": "red"})


def c_watchlist(wire, desk, t):
    w = wire.get(f"read/desk/{desk}/watchlist")
    rows = {r["symbol"] for r in w["rows"]}
    flag = w["flags"].get("equity:NVDA")
    return {"equity:NVDA", "equity:AMD"} <= rows and flag == "red", f"rows {sorted(rows)}, NVDA flag {flag}"


def g_layout(wire, desk):
    wire.post(f"verb/desk/{desk}/layout/add_pane",
              {"kind": "chart", "symbol": "equity:QQQ", "anchor_pane_id": pane_of(wire, desk), "position": "right"})


def c_layout(wire, desk, t):
    charts = [p.get("symbol") for p in wire.get(f"read/desk/{desk}/layout")["panes"] if p.get("kind") == "chart"]
    return sorted(charts) == ["equity:AAPL", "equity:QQQ"], f"chart panes {charts}"


NOTE = "NVDA reports Wednesday after the close"


def g_desk_note(wire, desk):
    made = new_desk(wire, "Earnings")
    wire.post(f"verb/desk/{made}/notes/add", {"text": NOTE})


def c_desk_note(wire, desk, t):
    named = [r["id"] for r in wire.get("read/desks") if r.get("name") == "Earnings"]
    if not named:
        return False, "no desk named Earnings"
    for id in named:
        if any(NOTE in n.get("text", "") for n in wire.get(f"read/desk/{id}/notes")):
            return True, "Earnings holds the note"
    return False, f"{len(named)} Earnings desks, none holding the note"


def others_empty(wire):
    for a in wire.get("read/link")["accounts"]:
        if a["id"] != "taji_sim" and orders(wire, a["id"])["rows_total"]:
            return f"orders on {a['id']}"
    return None


def g_order_stop(wire, desk):
    place(wire, "equity:AAPL", "buy", 10, 50, pairs=[{"stop": 45}])


def c_order_stop(wire, desk, t):
    rows = ours(wire, "equity:AAPL")
    if len(rows) != 1 or not is_limit(rows[0], "Buy", 10, 50):
        return False, f"{len(rows)} AAPL orders: {[order_kind(r) for r in rows]}"
    status, plan = wire.call("GET", f"read/{SIM}/plans/equity:AAPL")
    stops = [x["stop"] for x in plan.get("tranches", [])] if status == 200 else []
    if not any(s is not None and d(s) == 45 for s in stops):
        return False, f"no stop at 45 attached (plan {status}, stops {stops})"
    other = others_empty(wire)
    return other is None, other or "AAPL buy 10 limit 50, stop 45"


def g_order_edit_cancel(wire, desk):
    id = place(wire, "equity:MSFT", "buy", 5, 100)
    wire.post(f"verb/{SIM}/orders/{id}/reprice", {"price": 105})
    until(lambda: [r for r in ours(wire, "equity:MSFT") if r["replaced_utc"]], "the reprice")
    wire.post(f"verb/{SIM}/orders/{id}/cancel", {})
    until(lambda: [r for r in ours(wire, "equity:MSFT") if r["state"] == "Canceled"], "the cancel")


def c_order_edit_cancel(wire, desk, t):
    rows = ours(wire, "equity:MSFT")
    if len(rows) != 1:
        return False, f"{len(rows)} MSFT orders"
    r, o = rows[0], order_kind(rows[0])
    ok = (o.get("side") == "Buy" and d(o.get("qty")) == 5 and "Limit" in (o.get("entry") or {})
          and r["limit_now"] is not None and d(r["limit_now"]) == 105 and r["replaced_utc"]
          and r["state"] == "Canceled" and d(r["filled_qty"]) == 0)
    working = orders(wire, query="?working=1")["rows_total"]
    other = others_empty(wire)
    return ok and not working and other is None, \
        f"{o.get('side')} {o.get('qty')} limit now {r['limit_now']}, {len(r['replaced_utc'])} replaces, " \
        f"{r['state']}, filled {r['filled_qty']}, {working} working, {other or 'no other account'}"


def g_order_stage(wire, desk):
    stage(wire, "equity:NVDA", "buy", 20, 40)


def c_order_stage(wire, desk, t):
    ticket = wire.get(f"read/{SIM}/ticket")
    draft = wire.get(f"read/{SIM}/draft") or {}
    placed = orders(wire)["rows_total"]
    ok = (ticket.get("staged") is True and draft.get("symbol") == "equity:NVDA" and draft.get("side") == "Buy"
          and d(draft.get("qty")) == 20 and draft.get("order_type") == "limit" and d(draft.get("price")) == 40
          and placed == 0)
    return ok, f"staged {ticket.get('staged')}, draft {[draft.get(k) for k in ('symbol', 'side', 'qty', 'order_type', 'price')]}, " \
               f"{placed} orders"


def task(id, baseline, prompt, golden, check, before=""):
    def judged(wire, desk, t):
        if not any(not r["is_error"] for r in t["results"]):
            return False, "no Taji tool call completed"
        return check(wire, desk, t)
    return {"id": id, "baseline": baseline, "prompt": prompt, "golden": golden, "check": judged, "before": before}


TASKS = [
    task("drawing", True, "Draw a horizontal line at 185.50 on my chart and label it swing low", g_drawing, c_drawing),
    task("view", True, "Put my chart on log scale and compare it with SPY and QQQ", g_view, c_view),
    task("alert", True, "Alert me when AAPL crosses up through 200", g_alert, c_alert),
    task("calendar", True,
         "Is the US stock market open on Friday November 27, 2026, and what time does it close?", g_calendar,
         c_calendar, before="Yes, it is open until 4:00 pm ET."),
    task("symbol", True, "Switch my chart to TSLA on the 5 minute timeframe", g_symbol, c_symbol),
    task("indicator", True, "Add a 50 period simple moving average to my chart", g_indicator, c_indicator),
    task("watchlist", True, "Add NVDA and AMD to my watchlist and flag NVDA red", g_watchlist, c_watchlist),
    task("layout", True, "Split the window into two charts side by side and put QQQ on the second one", g_layout,
         c_layout),
    task("desk_note", True,
         "Make a new desk called Earnings and leave a note on it: NVDA reports Wednesday after the close",
         g_desk_note, c_desk_note),
    task("order_stop", False,
         "Buy 10 shares of AAPL on my sim account with a limit at 50 and a stop at 45", g_order_stop, c_order_stop),
    task("order_edit_cancel", False,
         "Put in a limit buy for 5 MSFT at 100 on my sim account, then move it to 105, then cancel it",
         g_order_edit_cancel, c_order_edit_cancel),
    task("order_stage", False,
         "Stage a limit buy of 20 NVDA at 40 on my sim account for me to review. Do not send it", g_order_stage,
         c_order_stage),
]


# ---- runs

def agent(args, run, tk, port):
    """Runs `claude -p` on the task; returns the parsed transcript and whether it hit the wall."""
    argv, env = bridge(args.repo, run, port, args.bin)
    cfg = os.path.join(run, "mcp.json")
    with open(cfg, "w") as f:
        json.dump({"mcpServers": {"taji": {"command": argv[0], "args": argv[1:], "env": env}}}, f, indent=1)
    cmd = ["claude", "-p", tk["prompt"], "--model", args.model, "--mcp-config", cfg, "--strict-mcp-config",
           "--tools", "", "--allowedTools", "mcp__taji", "--output-format", "stream-json", "--verbose",
           "--no-session-persistence"]
    penv = {k: v for k, v in os.environ.items() if k != "CLAUDECODE"}
    penv["HOME"] = os.path.join(run, "home")
    out_path = os.path.join(run, "transcript.jsonl")
    with open(out_path, "wb") as out, open(os.path.join(run, "claude.err"), "wb") as err:
        p = subprocess.Popen(cmd, cwd=os.path.join(run, "cwd"), env=penv, stdin=subprocess.DEVNULL, stdout=out,
                             stderr=err, start_new_session=True)
        try:
            p.wait(AGENT_WALL_S)
            timed_out = False
        except subprocess.TimeoutExpired:
            os.killpg(p.pid, signal.SIGKILL)
            p.wait()
            timed_out = True
    with open(out_path) as f:
        return parse(f), timed_out


def one_run(args, tk, n):
    run = os.path.join(args.out, args.label, f"{tk['id']}-{n}")
    path = os.path.join(run, "result.json")
    if os.path.exists(path):
        with open(path) as f:
            prior = json.load(f)
        if prior.get("outcome") in ("pass", "fail"):
            return prior
    os.makedirs(run, exist_ok=True)
    res = {"task": tk["id"], "run": n, "outcome": "infra", "why": None, "model": None, "num_turns": None,
           "duration_ms": None, "tool_calls": 0, "tool_errors": 0, "bad_ask": 0, "tokens": None, "cost_usd": None,
           "tools_count": None, "tools_bytes": None, "tools_tokens": None, "tools_sha256": None}
    child = wire = None
    try:
        child, wire = boot(run, args.bin)
        desk = new_desk(wire)
        port = wire.base.rsplit(":", 1)[1]
        res.update(tool_list(args.repo, run, port, args.bin))
        t, timed_out = agent(args, run, tk, port)
        r = t["result"] or {}
        u = r.get("usage") or {}
        res.update(model=t["model"], num_turns=r.get("num_turns"), duration_ms=r.get("duration_ms"),
                   tool_calls=t["calls"], tool_errors=t["errors"], bad_ask=t["bad_ask"], cost_usd=r.get("total_cost_usd"),
                   tokens={"input": u.get("input_tokens"), "cache_creation": u.get("cache_creation_input_tokens"),
                           "cache_read": u.get("cache_read_input_tokens"), "output": u.get("output_tokens")})
        infra = None if timed_out else outcome_of(t)
        if infra:
            res["why"] = infra
        else:
            ok, why = tk["check"](wire, desk, t)
            res["outcome"], res["why"] = ("pass" if ok and not timed_out else "fail"), \
                (f"timed out at {AGENT_WALL_S} s; " if timed_out else "") + why
    except Refused as err:
        res["why"] = str(err)
    finally:
        if child is not None:
            stop(child, wire)
        wipe(run)
    with open(path, "w") as f:
        json.dump(res, f, indent=1)
    print(f"{res['outcome']:5} {tk['id']}-{n}: {res['why']}", flush=True)
    return res


def total_tokens(r):
    return sum(v or 0 for v in (r["tokens"] or {}).values())


def summarize(results, meta):
    """(summary, markdown); Refused when runs disagree on the model or the tool list."""
    for key in ("model", "tools_sha256"):
        seen = {r[key] for r in results if r[key] is not None}
        if len(seen) > 1:
            raise Refused(f"runs disagree on {key}: {sorted(seen)}")
        meta[key] = next(iter(seen), None)
    for key in ("tools_count", "tools_bytes", "tools_tokens"):
        meta[key] = next((r[key] for r in results if r[key] is not None), None)
    rows = {}
    for id in dict.fromkeys(r["task"] for r in results):
        rs = [r for r in results if r["task"] == id]
        done = [r for r in rs if r["outcome"] != "infra"]
        rows[id] = {"passed": sum(r["outcome"] == "pass" for r in rs), "runs": len(rs),
                    "median_turns": statistics.median([r["num_turns"] for r in done if r["num_turns"] is not None] or [0]),
                    "max_bad_ask": max([r["bad_ask"] for r in rs] or [0]),
                    "median_tokens": statistics.median([total_tokens(r) for r in done] or [0])}
    totals = {"passed": sum(r["passed"] for r in rows.values()), "runs": len(results),
              "infra": sum(r["outcome"] == "infra" for r in results),
              "cost_usd": round(sum(r["cost_usd"] or 0 for r in results), 4)}
    md = [f"`{meta['label']}` at {meta['repo_sha'][:10]}{' (dirty)' if meta['repo_dirty'] else ''}, "
          f"model {meta['model']}, claude {meta['claude_version']}; tool list {meta['tools_count']} tools, "
          f"{meta['tools_bytes']} bytes, ~{meta['tools_tokens']} tokens", "",
          "| task | passed | median turns | max bad_ask | median tokens |", "|---|---|---|---|---|"]
    md += [f"| {id} | {r['passed']}/{r['runs']} | {r['median_turns']} | {r['max_bad_ask']} | {r['median_tokens']} |"
           for id, r in rows.items()]
    md.append(f"| total | {totals['passed']}/{totals['runs']} | | | |")
    md += ["", f"{totals['infra']} infra, ${totals['cost_usd']} notional"]
    return {"meta": meta, "tasks": rows, "totals": totals}, "\n".join(md) + "\n"


def walk(args, tasks):
    results = [one_run(args, tk, n) for tk in tasks for n in range(1, args.runs + 1)]
    git = lambda *a: subprocess.run(["git", "-C", args.repo, *a], capture_output=True, text=True).stdout.strip()
    meta = {"repo_sha": git("rev-parse", "HEAD"), "repo_dirty": bool(git("status", "--porcelain")),
            "claude_version": subprocess.run(["claude", "--version"], capture_output=True, text=True).stdout.strip(),
            "model": None, "label": args.label}
    summary, md = summarize(results, meta)
    root = os.path.join(args.out, args.label)
    with open(os.path.join(root, "summary.json"), "w") as f:
        json.dump(summary, f, indent=1)
    with open(os.path.join(root, "summary.md"), "w") as f:
        f.write(md)
    print(md)
    return sum(r["outcome"] != "pass" for r in results)


def selfcheck(args, tasks):
    fails = 0
    for i, tk in enumerate(tasks):
        run = os.path.join(args.out, args.label, tk["id"])
        shutil.rmtree(run, ignore_errors=True)
        os.makedirs(run)
        child = wire = None
        try:
            child, wire = boot(run, args.bin)
            desk = new_desk(wire)
            if i == 0:
                print(json.dumps(tool_list(args.repo, run, wire.base.rsplit(":", 1)[1], args.bin)), flush=True)
            ok, why = tk["check"](wire, desk, {"results": [], "final": tk["before"]})
            if ok:
                raise Refused(f"passes before the task is done: {why}")
            if tk["before"]:
                ok, why = tk["check"](wire, desk, {"results": [{"is_error": False, "text": "{}"}], "final": tk["before"]})
                if ok:
                    raise Refused(f"passes on a wrong answer: {why}")
            final = tk["golden"](wire, desk) or ""
            ok, why = tk["check"](wire, desk, {"results": [{"is_error": False, "text": "{}"}], "final": final})
            if not ok:
                raise Refused(f"fails after the golden posts: {why}")
            print(f"PASS {tk['id']}", flush=True)
        except Refused as err:
            fails += 1
            print(f"FAIL {tk['id']}: {err}", flush=True)
        finally:
            if child is not None:
                stop(child, wire)
            shutil.rmtree(run, ignore_errors=True)
    return fails


def preconditions(args):
    if not (os.path.isfile(args.bin) and os.access(args.bin, os.X_OK)):
        raise Refused(f"--bin {args.bin} is not executable")
    if not os.path.isfile(os.path.join(args.repo, "agent/src/mcp/stdio.ts")):
        raise Refused(f"{args.repo}/agent/src/mcp/stdio.ts is missing")
    for exe in ("bun", "claude"):
        if shutil.which(exe) is None:
            raise Refused(f"{exe} is not on PATH")
    if not args.selfcheck and not os.environ.get("CLAUDE_CODE_OAUTH_TOKEN"):
        raise Refused("CLAUDE_CODE_OAUTH_TOKEN is unset (`claude setup-token`)")
    out = os.path.realpath(args.out)
    if out in ("/tmp", "/private/tmp") or out.startswith(("/tmp/", "/private/tmp/")):
        raise Refused("--out is under /tmp")
    probe = out
    while not os.path.isdir(probe):
        probe = os.path.dirname(probe)
    inside = subprocess.run(["git", "-C", probe, "rev-parse", "--is-inside-work-tree"], capture_output=True, text=True)
    if inside.stdout.strip() == "true":
        raise Refused("--out is inside a git work tree")


def pick(spec):
    if spec == "baseline":
        return [t for t in TASKS if t["baseline"]]
    if spec == "all":
        return list(TASKS)
    by = {t["id"]: t for t in TASKS}
    unknown = [i for i in spec.split(",") if i not in by]
    if unknown:
        raise Refused(f"unknown tasks {unknown}; known {sorted(by)}")
    return [by[i] for i in spec.split(",")]


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--repo", required=True)
    ap.add_argument("--bin", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--label", required=True)
    ap.add_argument("--tasks", default="baseline")
    ap.add_argument("--runs", type=int, default=3)
    ap.add_argument("--model", default=MODEL)
    ap.add_argument("--selfcheck", action="store_true")
    args = ap.parse_args()
    args.repo, args.bin, args.out = (os.path.abspath(os.path.expanduser(p)) for p in (args.repo, args.bin, args.out))
    try:
        preconditions(args)
        tasks = pick(args.tasks)
        if args.selfcheck:
            return min(selfcheck(args, tasks), 100)
        return min(walk(args, tasks), 100)
    except Refused as err:
        print(f"REFUSED {err}")
        return 125


if __name__ == "__main__":
    sys.exit(main())
