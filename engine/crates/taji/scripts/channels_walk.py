#!/usr/bin/env python3
"""The channels walk: the Discord channel against a running kernel and the user's own phone.

Usage: channels_walk.py <port> link|alert|ask|card|order|command|fill|burst.
Each step prints exactly what to send from the phone, then polls `/read/channels`, the conversation's chat
(`/ws/agent` on the chat `<state dir>/agent-panel.json` names for its `last` desk) and `/read/approvals`, and
prints numbered PASS/FAIL checkpoints; the exit code is the FAIL count. "A human checks" lines are the phone's
side, which no read shows. The operator owns the kernel (the headless launch in `AGENTS.md`); this script never
boots one. Env: TAJI_STATE_DIR, the kernel's, required (its `wire-token` and `agent-panel.json`).

  link   the bot token from the Discord developer portal (Applications > your app > Bot > Reset Token) in
         DISCORD_BOT_TOKEN, posted to the kernel alone and never printed; a DM's content needs no privileged
         intent, so Message Content stays off. The bot must share a server with you (your app > Installation:
         Guild Install with scope `bot`, then open its Install Link), else it takes no DM. GATE_VAULT_PASSWORD seals a vault it mints or unlocks a locked one.
         Links, prints the pairing code to DM the bot, and passes once the row reads `linked`.
  alert  a linked Discord. Adds a one-shot `et_wall` watch two minutes ahead on the active desk
         (`watches/add`, the first calendar with a session day today; SKIP with none), waits for its fire
         and its desk note, and passes once the channel sent after it; the watch is removed.
  ask    a linked Discord, and a conversation opened once in Taji's window on a desk (`taji ui`), so the
         kernel knows the desk's last agent. With the window closed: a question, answered in the desk's last
         chat. With it open again: "show me the chart", passing when a `call` of `channels/send` completed in that turn.
  card   as `ask`, the chat in a mode that asks (Claude Code's `default`). A shell card relayed to the
         phone and answered by a tap on its Yes button there; the turn passes when the tool completed with its output.
         Also prints the unknown-token and stranger checks, the human's.
  order  as `ask`, and a paper row alone: refused, nothing sent, while any live row is linked. With the
         row's approvals on, "Buy 1 AAPL" parks (declined after); with them off, it places (cancelled after
         while working); the row's approvals are left as they were.
  command as `ask`. `taji status` answered by the kernel; `taji new` makes a new chat the desk's current one,
         and the next question runs on it; `taji agent` answers the agent list and starts nothing.
         `/split watchlist` adds a watchlist pane to the desk's layout (closed again after) and is answered
         "Done on desk <name>."; `/alert` is answered that it runs in Taji's window, and runs nothing.
  fill   a linked Discord and a venue paper row (Alpaca paper), the window closed; refused, nothing called,
         while any live row is linked. Places one market share of AAPL on the paper row, waits for its `filled`
         row on `/read/events`, passes once the channel sent after it, prints the exact message the phone must
         show, then sells the share. Regular US equity hours only, else SKIP.
  burst  as `fill`. Twenty one-share market orders on the paper row within a minute (buy, sell, alternating,
         ending flat).
"""
import json, os, random, sys, time
from datetime import datetime, time as clock, timedelta
from zoneinfo import ZoneInfo
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))  # wslive
import urllib.error, urllib.request
import walklog, wslive

STEPS = ("link", "alert", "ask", "card", "order", "command", "fill", "burst")
if len(sys.argv) != 3 or sys.argv[2] not in STEPS:
    print(f"usage: channels_walk.py <port> {'|'.join(STEPS)}"); sys.exit(2)
port, phase = int(sys.argv[1]), sys.argv[2]
base = f"http://127.0.0.1:{port}"
state_dir = walklog.state_dir()
WORKING = ("PendingIntent", "Acked", "PartiallyFilled")
CALENDARS = ("us-equities", "cme-globex", "cme-crypto")


def token():
    with open(os.path.join(state_dir, "wire-token")) as f: return f.read().strip()


def call(method, path, body=None, timeout=60):
    headers = {"x-taji-token": token(), "content-type": "application/json"}
    data = None if body is None else json.dumps(body).encode()
    req = urllib.request.Request(base + path, data=data, method=method, headers=headers)
    try:
        with urllib.request.urlopen(req, timeout=timeout) as r:
            return r.status, j(r.read().decode())
    except urllib.error.HTTPError as e:
        return e.code, j(e.read().decode())


def j(s):
    try: return json.loads(s)
    except Exception: return s


def get(p): return call("GET", p)
def post(p, b=None): return call("POST", p, b if b is not None else {})


n, fails = 0, []
def step(what, *lines):
    global n; n += 1
    print(f"\nSTEP {n} · {what}", flush=True)
    for line in lines: print("   ", line, flush=True)


def check(ok, what):
    print(f"    {'PASS' if ok else 'FAIL'} · {what}", flush=True)
    if not ok: fails.append(what)


def human(what):
    print(f"    A human checks · {what}", flush=True)


def send(text):
    print(f"\n    >>> From your phone, DM the bot exactly:\n    >>> {text}\n", flush=True)


def wait_for(pred, secs, every=1):
    deadline = time.time() + secs
    while time.time() < deadline:
        got = pred()
        if got: return got
        time.sleep(every)
    return None


def discord():
    return next((r for r in get("/read/channels")[1] or [] if r.get("id") == "discord"), None)


def linked_or_exit():
    row = discord()
    if not row or row.get("state") != "linked":
        print(f"discord is {(row or {}).get('state')}: run `link` first. Nothing was sent."); sys.exit(1)
    return row


def sent_since(at):
    """The Discord row once it sent at or after `at` with no error."""
    row = discord()
    return row if (row.get("last_sent_utc") or 0) >= at and row.get("error") is None else None


def nonce():
    return "".join(random.choice("abcdefghijkmnopqrstuvwxyz") for _ in range(6))


def book():
    """The Agent's last desk and its current chat, as `agent-panel.json` holds them."""
    with open(os.path.join(state_dir, "agent-panel.json")) as f: held = json.load(f)
    desk = held.get("last")
    return desk, (held.get("desks") or {}).get(desk)


def book_or_exit():
    try: desk, chat = book()
    except FileNotFoundError: desk, chat = None, None
    if not desk:
        print("no conversation has a last desk: open one once in Taji's window (`taji ui`). Nothing was sent."); sys.exit(1)
    return desk, chat


def turn(word, secs=600):
    """The frames after the phone question naming `word` on the last desk's chat, to its end; None at the deadline.
    The chat opens only when the question starts it, so a refused subscribe is tried again."""
    deadline, mine = time.time() + secs, None
    while time.time() < deadline:
        _, session = book()
        if not session:
            time.sleep(2); continue
        sock = wslive.open(port, token(), "/ws/agent")
        wslive.send(sock, json.dumps({"type": "subscribe", "id": "walk", "agent": session}))
        try:
            for h in wslive.frames(sock, deadline - time.time()):
                if h.get("type") == "error": break
                if h.get("type") != "agent": continue
                event, data = h.get("event"), h.get("data") or {}
                if mine is None:
                    if event == "prompt" and word in (data.get("text") or "") and (data.get("origin") or {}).get("channel") == "discord":
                        mine = []
                    continue
                mine.append((event, data))
                if event in ("done", "error", "closed"): return session, mine
        finally:
            sock.close()
        time.sleep(2)
    return None, mine


def said(frames):
    return "".join((d.get("update") or {}).get("content", {}).get("text", "") for e, d in frames
                   if e == "update" and (d.get("update") or {}).get("sessionUpdate") == "agent_message_chunk")


def completed(frames, name=None):
    """Whether a tool call (one naming `name`, when given) reached `completed`."""
    calls = {}
    for e, d in frames:
        u = d.get("update") or {}
        if e == "update" and u.get("toolCallId"):
            calls[u["toolCallId"]] = calls.get(u["toolCallId"], "") + json.dumps(u)
    return any('"completed"' in text and (name is None or name in text) for text in calls.values())


def ended(frames):
    return bool(frames) and frames[-1][0] == "done"


def link():
    key = os.environ.get("DISCORD_BOT_TOKEN")
    if not key:
        print("DISCORD_BOT_TOKEN is not set. Nothing was called."); sys.exit(1)
    password = os.environ.get("GATE_VAULT_PASSWORD")
    vault = get("/read/link/vault")[1].get("state")
    if vault == "unsealed":
        post("/verb/link/vault/mint", {"password": password} if password else None)
    elif vault == "locked":
        post("/verb/link/vault/unlock", {"password": password or ""})
    state = get("/read/link/vault")[1].get("state")
    step("open the vault", f"was {vault}, now {state}")
    check(state == "unlocked", "the vault is unlocked")
    st, body = post("/verb/channels/link", {"channel": "discord", "token": key})
    step("link the bot", f"{st} {body.get('reason', '') if isinstance(body, dict) else body}")
    check(st == 200 and bool(body.get("pair")), "channels/link answers 200 with a pairing code")
    if st != 200: return
    check(discord().get("state") == "pairing", "the row reads `pairing`, its code not on it")
    send(body["pair"])
    row = wait_for(lambda: (r := discord()).get("state") == "linked" and r, 600)
    step("the code binds the phone", f"row {json.dumps(row or discord())}")
    check(bool(row) and row.get("error") is None, "the row reads `linked` with no error")
    human('the bot answered "Linked to Taji."')


def alert():
    linked_or_exit()
    desk = next((d["id"] for d in get("/read/desks")[1] or [] if d.get("active")), None)
    at = datetime.now(ZoneInfo("America/New_York")) + timedelta(minutes=2)
    fire = {"kind": "et_wall", "hour": at.hour, "minute": at.minute}
    watch = None
    for calendar in CALENDARS:
        st, body = post(f"/verb/desk/{desk}/watches/add", {"fire": fire, "calendar": calendar, "name": "channels walk"})
        if st != 200: continue
        row = get(f"/read/desk/{desk}/watches/{body['id']}")[1]
        if (row.get("next_utc") or 0) - time.time() <= 300:
            watch = body["id"]; break
        post(f"/verb/desk/{desk}/watches/remove", {"id": body["id"]})
    if not watch:
        print(f"\n    SKIP · no calendar of {CALENDARS} has a session day today. Nothing was sent."); return
    step("add an alert that fires", f"desk {desk}, watch {watch}, {json.dumps(fire)}, {calendar}")
    try:
        fired = wait_for(lambda: (get(f"/read/desk/{desk}/watches/{watch}")[1].get("fires") or [None])[-1], 240, 5)
        check(bool(fired), "the watch fired")
        if not fired: return
        note = wait_for(lambda: next((x for x in get(f"/read/desk/{desk}/notes?author=watch:{watch}")[1] or []), None), 30)
        check(bool(note), "the fire wrote its desk note")
        row = wait_for(lambda: sent_since(fired["at_utc"]), 60)
        step("the note goes to Discord", f"note {json.dumps(note)}", f"row {json.dumps(row or discord())}")
        check(bool(row), "the channel sent at or after the fire, with no error")
        human(f"the lock screen's notification reads (write it down): expected {(note or {}).get('text')!r}")
    finally:
        post(f"/verb/desk/{desk}/watches/remove", {"id": watch})


def ask():
    linked_or_exit()
    desk, before = book_or_exit()
    word = nonce()
    step("a question with the window closed", f"desk {desk}, chat {before}",
         "Close Taji's window first (the kernel stays behind its tray item).")
    t0 = int(time.time())
    send(f"What is AAPL's last price? ({word})")
    session, frames = turn(word)
    check(frames is not None and ended(frames), "the phone's question ran a turn to its end on the desk's chat")
    check(before is None or session == before, "it continued the desk's last chat")
    check(bool(said(frames or [])), "the turn's last message has text")
    check(bool(wait_for(lambda: sent_since(t0), 60)), "the answer was sent to Discord with no error")
    human(f"the phone shows: {said(frames or [])[:200]!r}")
    word = nonce()
    step("a chart with the window open", "Open Taji's window (`taji ui`) on that desk, a chart showing.")
    send(f"show me the chart ({word})")
    _, frames = turn(word)
    check(frames is not None and ended(frames), "the turn ran to its end")
    check(completed(frames or [], "channels/send"), "a call of channels/send completed in that turn")
    human("the chart arrived as a picture on the phone")


def card():
    linked_or_exit()
    desk, _ = book_or_exit()
    word = nonce()
    step("a shell card answered from the phone", f"desk {desk}; the chat in a mode that asks, the window closed",
         "When the card arrives, first reply `yes zzzzz`: Taji answers \"No such request.\" and the card stays.",
         "Then tap the card's Yes button: the buttons go.",
         "From another Discord account sharing a server with the bot, DM it anything: nothing answers.")
    # Claude Code runs a read-only command such as `echo` unasked, which raises no card.
    send(f"Run exactly the shell command `python3 -c \"print('taji-walk-{word}')\"` with your shell tool and reply with its output.")
    _, frames = turn(word)
    frames = frames or []
    check(any(e == "permission" for e, _ in frames), "the turn raised a card")
    check(ended(frames) and completed(frames), "the card was answered and the tool completed")
    check(f"taji-walk-{word}" in said(frames), "the reply carries the command's output")
    human('the card read `Allow `Bash`?` with the command in code and Yes, Always and No buttons; '
          '`yes zzzzz` was answered "No such request."; the stranger\'s DM was answered nothing')


def paper_row():
    """The venue paper row to order on; exits (nothing called) while any live row is linked or no Discord is."""
    rows = get("/read/link/accounts")[1] or []
    live = [r["id"] for r in rows if r.get("live")]
    if live:
        print(f"a live row is linked ({live}); this walk orders on paper alone. Nothing was called."); sys.exit(2)
    if not rows:
        print("no account row. Nothing was called."); sys.exit(1)
    linked_or_exit()
    # A venue's paper row: the window turns approvals off only on a venue's row, never the simulator's.
    row = next((r for r in rows if r.get("brokerage") != "sim"), None)
    if not row:
        print("no venue paper row: link one (Alpaca paper). Nothing was called."); sys.exit(1)
    return row


def order():
    row = paper_row()
    book_or_exit()
    acct, was = row["id"], bool(row.get("approvals"))
    try:
        post(f"/verb/link/accounts/{acct}/approvals", {"on": True})
        held = {a["id"] for a in get("/read/approvals")[1] or []}
        word = nonce()
        step("approvals on: the order parks", f"account {acct}, approvals on")
        send(f"Buy 1 AAPL at market on {acct} ({word})")
        _, frames = turn(word)
        parked = [a for a in get("/read/approvals")[1] or [] if a["id"] not in held and a.get("account") == acct and a.get("state") == "pending"]
        check(bool(parked), "an order on the paper row waits for approval")
        human(f"the reply says it waits for approval: {said(frames or [])[:200]!r}")
        for a in parked: post(f"/verb/approvals/{a['id']}/decline")
        step("approvals off: the order places", f"account {acct}",
             f"Turning approvals off is the window's alone: in `taji ui`, turn them off for {acct}.")
        off = wait_for(lambda: not next(r for r in get("/read/link/accounts")[1] if r["id"] == acct).get("approvals"), 600)
        check(bool(off), "approvals are off on the paper row")
        if not off: return
        t1, word = int(time.time()), nonce()
        send(f"Buy 1 AAPL at market on {acct} ({word})")
        _, frames = turn(word)
        placed = [o for o in (get(f"/read/trading/{acct}/orders")[1] or {}).get("rows", [])
                  if (o.get("at_utc") or 0) >= t1 and "AAPL" in json.dumps(o)]
        check(bool(placed), "an AAPL order landed on the paper row, as from the panel")
        for o in placed:
            if o.get("state") in WORKING and o.get("intent_id"):
                post(f"/verb/trading/{acct}/orders/{o['intent_id']}/cancel")
        human("the reply named the order")
    finally:
        if was: post(f"/verb/link/accounts/{acct}/approvals", {"on": True})
        elif next(r for r in get("/read/link/accounts")[1] if r["id"] == acct).get("approvals"):
            print(f"\n    Approvals were off on {acct} before the walk: turn them off again in the window.")


def command():
    linked_or_exit()
    desk, before = book_or_exit()
    step("taji status", f"desk {desk}, chat {before}; the window closed")
    t0 = int(time.time())
    send("taji status")
    check(bool(wait_for(lambda: sent_since(t0), 60)), "the kernel answered on Discord with no error")
    check(book() == (desk, before), "the desk's chat is unchanged")
    human("the phone shows Desk:, Agent: and, when known, Mode: and Thread: lines")
    step("taji new", "a new chat on the desk's agent, and the next question runs on it")
    t1 = int(time.time())
    send("taji new")
    fresh = wait_for(lambda: (lambda d, c: c if d == desk and c and c != before else None)(*book()), 120)
    check(bool(fresh), "the desk's current chat is a new one")
    check(bool(wait_for(lambda: sent_since(t1), 60)), "the kernel answered on Discord")
    human('the phone shows "New thread on <agent>, desk <name>. Your next message starts it."')
    word, tq = nonce(), int(time.time())
    send(f"What is AAPL's last price? ({word})")
    session, frames = turn(word)
    check(frames is not None and ended(frames), "the next question ran a turn to its end")
    check(bool(fresh) and session == fresh, "it ran on the new chat")
    # The answer is sent after the turn ends: wait for it, else it reads as `taji agent`'s reply below.
    check(bool(wait_for(lambda: sent_since(tq), 60)), "the answer reached Discord")
    step("taji agent", "the agent list, nothing started")
    t2, held = int(time.time()), book()
    send("taji agent")
    check(bool(wait_for(lambda: sent_since(t2), 60)), "the kernel answered on Discord")
    check(book() == held, "no chat was started")
    human("the phone lists the agents by id and name, an unavailable one with its reason")
    step("/split watchlist", "one more watchlist pane on the desk's layout, which the walk then closes")
    layout = lambda: get(f"/read/desk/{desk}/layout")[1]

    def tree(node):
        if "split" in node: return tree(node["split"]["a"]) + tree(node["split"]["b"])
        return node["stack"]["panes"]
    watchlists = lambda l: sum(p["kind"] == "watchlist" for p in l["panes"])
    held, ids = layout(), set(tree(layout()["layout"]["value"]["root"]))
    t3, chat = int(time.time()), book()
    send("/split watchlist")
    check(bool(wait_for(lambda: sent_since(t3), 60)), "the kernel answered on Discord")
    after = layout()
    check(watchlists(after) == watchlists(held) + 1, "the layout holds one more watchlist pane")
    check(book() == chat, "the desk's chat is unchanged")
    human('the phone shows "Done on desk <name>."')
    for new in set(tree(after["layout"]["value"]["root"])) - ids:
        post(f"/verb/desk/{desk}/layout/close_pane", {"pane_id": new})
    step("/alert", "answered by the kernel, nothing run")
    t4, chat = int(time.time()), book()
    send("/alert")
    check(bool(wait_for(lambda: sent_since(t4), 60)), "the kernel answered on Discord")
    check(book() == chat, "the desk's chat is unchanged")
    human("the phone shows \"`/alert` runs in Taji's window.\"")


def regular_hours_or_skip():
    now = datetime.now(ZoneInfo("America/New_York"))
    if now.weekday() >= 5 or not clock(9, 30) <= now.time() < clock(16):
        print(f"\n    SKIP · {now:%a %H:%M} ET is outside regular US equity hours. Nothing was called."); sys.exit(0)


def market(acct, side):
    """One AAPL share at market on the paper row."""
    return post("/verb/trading/orders/equity/place", {
        "kind": {"Order": {"instrument": {"Equity": {"symbol": "AAPL"}}, "side": side, "qty": "1", "entry": "Market", "tif": "Day"}},
        "account": acct, "live": False})


def events_after(seq):
    return (get(f"/read/events?after={seq}")[1] or {}).get("rows") or []


def number(text): return text.rstrip("0").rstrip(".") if "." in text else text


def phone(row):
    """The title and body the phone must show for an events row."""
    a = row["account"]
    name = a.get("alias") or a.get("brokerage")
    account = f"{name} …{a['tail']}" if a.get("tail") else name
    stage = "Live" if a.get("live") else "Paper"
    if row["kind"] in ("filled", "exit_fired"):
        parts = [{"buy": "Buy", "sell": "Sell"}.get(row.get("side")), row.get("qty") and number(row["qty"])]
        if row.get("price"): parts.append(f"at {number(row['price'])}")
        parts = [p for p in parts if p]
        by = row.get("who") and f"by {row['who']}"
        return f"{stage}: {row['title']}{', ' + ' '.join(parts) if parts else ''}", ", ".join(x for x in (account, by) if x)
    return f"{stage}: {row['title']}", ", ".join(x for x in (account, row.get("words")) if x)


def fill():
    acct = paper_row()["id"]
    regular_hours_or_skip()
    seq = get("/read/events")[1]["seq"]
    st, body = market(acct, "Buy")
    step("buy one AAPL at market", f"account {acct}", f"{st} {json.dumps(body)}")
    check(st == 202, "the place is accepted")
    if st != 202: return
    row = None
    try:
        row = wait_for(lambda: next((r for r in events_after(seq) if r["kind"] == "filled" and (r.get("account") or {}).get("id") == acct), None), 120)
        check(bool(row), "a `filled` row naming the account is on /read/events within 120 s")
        if not row: return
        sent = wait_for(lambda: sent_since(row["at_utc"]), 60)
        step("the fill goes to Discord", f"row {json.dumps(row)}", f"channel {json.dumps(sent or discord())}")
        check(bool(sent), "the channel sent at or after the fill, with no error")
        title, text = phone(row)
        human(f"the lock screen reads title {title!r}, body {text!r}; the flatten's fill follows as a second message")
    finally:
        if row: print("    flatten", *market(acct, "Sell"))
        else: print(f"    no fill seen: no flatten sent; check {acct}'s position and working orders.")


def burst():
    acct = paper_row()["id"]
    regular_hours_or_skip()
    seq, t0 = get("/read/events")[1]["seq"], time.time()
    statuses = [market(acct, "Buy" if i % 2 == 0 else "Sell")[0] for i in range(20)]
    took = time.time() - t0
    step("twenty one-share market orders", f"account {acct}, statuses {statuses}, {took:.0f} s")
    check(statuses.count(202) == 20 and took <= 60, "all twenty were accepted within a minute")

{"link": link, "alert": alert, "ask": ask, "card": card, "order": order, "command": command, "fill": fill, "burst": burst}[phase]()
print(f"\n{len(fails)} FAIL" + "".join(f"\n  - {f}" for f in fails))
sys.exit(len(fails))
