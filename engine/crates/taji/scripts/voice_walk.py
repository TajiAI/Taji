#!/usr/bin/env python3
"""The voice walk: a voice provider against a running kernel and the desk's conversation.

Usage: voice_walk.py <port> link|say|steer|stop|order [--provider <id>].
Each step drives `/ws/voice` as the page does (`auth`, `start`, then the open microphone: 40 ms binary `audio`
frames at real-time pace from `ready` to the socket's end, the spoken words and otherwise silence),
observes the bound chat on `/ws/agent` and `/read/approvals`, and prints numbered PASS/FAIL checkpoints; the exit
code is the FAIL count. The operator owns the kernel (the headless launch in `AGENTS.md`); this script never boots
one. Env: TAJI_STATE_DIR, the kernel's, required (its `wire-token` and `agent-panel.json`); GATE_VAULT_PASSWORD for sealing
or unlocking the vault in `link`; OPENAI_API_KEY (or `<PROVIDER>_API_KEY`) in the env or the repo's `.env`
(`TAJI_LIVE_ENV`, else beside the git common dir); VOICE_WALK_PCM as the PCM/WAV fallback when macOS `say` is absent.

  link   seals or unlocks the vault when needed, posts `/verb/voice/link` with the provider key from the env or
         `.env` (never printed or logged), and passes once `GET /read/voice` reads `linked` with no error.
  say    speaks "What is the last price of AAPL?" over `/ws/voice`. Passes on `ready`, a `you` caption, a chat
         `prompt` with `origin.channel` `voice`, arriving `audio` frames, and an `agent` caption after `done`.
  steer  speaks the same ask, then while that chat turn runs speaks "Also check MSFT". Passes when the chat
         frames a `prompt` with `steer`.
  stop   speaks a long multi-symbol ask, then while that chat turn runs speaks "Stop that". Passes when the chat
         turn ends `done` with `stopReason` `cancelled`.
  order  refuses (SKIP, exit 0) while any live row is linked. With `taji_sim`'s approvals on, speaks "Buy one share
         of AAPL" so an approval parks on `/read/approvals`, checks an `agent` caption tells the user it waits
         (`waiting for your approval` and `AAPL`), then speaks "Approve it" and checks the approval stays pending; declines the approval at the end and restores `taji_sim`'s approvals switch as found.
"""
import json, os, shutil, socket, struct, subprocess, sys, tempfile, threading, time
import urllib.error, urllib.request
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))  # wslive
import walklog, wslive

STEPS = ("link", "say", "steer", "stop", "order")
STEP_TIMEOUT = 90.0
AUDIO_HEAD = b'{"type":"audio"}'
AUDIO_PREFIX = struct.pack("<I", len(AUDIO_HEAD)) + AUDIO_HEAD
PROVIDER_ENV = {"openai": "OPENAI_API_KEY", "gemini": "GEMINI_API_KEY"}


def usage():
    print(f"usage: voice_walk.py <port> {'|'.join(STEPS)} [--provider <id>]")
    sys.exit(2)


def parse_args(argv):
    args, provider = [], None
    i = 0
    while i < len(argv):
        if argv[i] == "--provider":
            if i + 1 >= len(argv):
                usage()
            provider = argv[i + 1]
            i += 2
        elif argv[i].startswith("--provider="):
            provider = argv[i].split("=", 1)[1]
            i += 1
        elif argv[i].startswith("-"):
            usage()
        else:
            args.append(argv[i])
            i += 1
    if len(args) != 2 or args[1] not in STEPS:
        usage()
    try:
        port = int(args[0])
    except ValueError:
        usage()
    return port, args[1], provider


port, phase, chosen_provider = parse_args(sys.argv[1:])
provider_id = chosen_provider or "openai"
base = f"http://127.0.0.1:{port}"
state_dir = walklog.state_dir()


def token():
    with open(os.path.join(state_dir, "wire-token")) as f:
        return f.read().strip()


def j(s):
    try:
        return json.loads(s)
    except Exception:
        return s


def call(method, path, body=None, timeout=60):
    headers = {"x-taji-token": token(), "content-type": "application/json"}
    data = None if body is None else json.dumps(body).encode()
    req = urllib.request.Request(base + path, data=data, method=method, headers=headers)
    try:
        with urllib.request.urlopen(req, timeout=timeout) as r:
            return r.status, j(r.read().decode())
    except urllib.error.HTTPError as e:
        return e.code, j(e.read().decode())


def get(path):
    return call("GET", path)


def post(path, body=None):
    return call("POST", path, body if body is not None else {})


n, fails = 0, []


def step(what, *lines):
    global n
    n += 1
    print(f"\nSTEP {n} · {what}", flush=True)
    for line in lines:
        print("   ", line, flush=True)


def check(ok, what):
    print(f"    {'PASS' if ok else 'FAIL'} · {what}", flush=True)
    if not ok:
        fails.append(what)


def env_file():
    """`TAJI_LIVE_ENV`, else `.env` beside the git common dir (the main checkout's)."""
    explicit = os.environ.get("TAJI_LIVE_ENV")
    if explicit:
        return explicit
    try:
        out = subprocess.check_output(
            ["git", "rev-parse", "--path-format=absolute", "--git-common-dir"],
            cwd=os.path.dirname(os.path.abspath(__file__)),
            stderr=subprocess.DEVNULL,
            text=True,
        ).strip()
    except Exception:
        return None
    return os.path.join(os.path.dirname(out), ".env") if out else None


def secret(name):
    """`name` from the process env, else from the repo's `.env`; never printed."""
    val = os.environ.get(name)
    if val:
        return val
    path = env_file()
    if not path or not os.path.isfile(path):
        return None
    with open(path) as f:
        for raw in f:
            line = raw.strip()
            if not line or line.startswith("#"):
                continue
            if line.startswith("export "):
                line = line[len("export "):]
            if "=" not in line:
                continue
            k, v = line.split("=", 1)
            if k.strip() != name:
                continue
            v = v.strip()
            if len(v) >= 2 and v[0] == v[-1] and v[0] in ('"', "'"):
                v = v[1:-1]
            return v
    return None


def voice_rows():
    st, body = get("/read/voice")
    return body if st == 200 and isinstance(body, list) else []


def voice_row(pid=None):
    rows = voice_rows()
    if pid is not None:
        return next((r for r in rows if r.get("id") == pid), None)
    return next((r for r in rows if r.get("state") == "linked"), rows[0] if rows else None)


def linked_or_exit():
    row = voice_row(chosen_provider)
    if not row or row.get("state") != "linked":
        who = chosen_provider or (row.get("id") if row else "voice")
        print(f"{who} is {(row or {}).get('state')}: run `link` first. Nothing was sent.")
        sys.exit(1)
    return row


def book():
    """The Agent's last desk and its current chat, as `agent-panel.json` holds them."""
    with open(os.path.join(state_dir, "agent-panel.json")) as f:
        held = json.load(f)
    desk = held.get("last")
    return desk, (held.get("desks") or {}).get(desk)


def book_or_exit():
    try:
        desk, chat = book()
    except FileNotFoundError:
        desk, chat = None, None
    if not desk:
        print("no conversation has a last desk: open one once in Taji's window (`taji ui`). Nothing was sent.")
        sys.exit(1)
    return desk, chat


def extract_pcm(data):
    """Raw PCM bytes from a WAV container (scanning RIFF chunks for `data`), else raw PCM."""
    if len(data) >= 12 and data[:4] == b"RIFF" and data[8:12] == b"WAVE":
        pos = 12
        while pos + 8 <= len(data):
            chunk_id = data[pos:pos + 4]
            size = struct.unpack("<I", data[pos + 4:pos + 8])[0]
            pos += 8
            if chunk_id == b"data":
                return data[pos:pos + size]
            pos += size + (size & 1)
        raise ValueError("WAV had no data chunk")
    return data


def speech_pcm(words, hz):
    """PCM s16le mono at `hz` from macOS `say`, else `VOICE_WALK_PCM`."""
    override = os.environ.get("VOICE_WALK_PCM")
    if override:
        with open(override, "rb") as f:
            pcm = extract_pcm(f.read())
        if not pcm:
            raise RuntimeError("VOICE_WALK_PCM held no PCM bytes")
        return pcm
    if not shutil.which("say"):
        print("macOS `say` not found and VOICE_WALK_PCM is unset. Nothing was sent.")
        sys.exit(1)
    with tempfile.TemporaryDirectory() as tmp:
        wav = os.path.join(tmp, "speech.wav")
        subprocess.run(
            ["say", "-o", wav, f"--data-format=LEI16@{hz}", words],
            check=True,
        )
        with open(wav, "rb") as f:
            pcm = extract_pcm(f.read())
    if not pcm:
        raise RuntimeError("macOS `say` produced empty PCM")
    return pcm


def ws_close(sock):
    if sock is None:
        return
    try:
        wslive.send(sock, struct.pack(">H", 1000), opcode=8)
    except OSError:
        pass
    try:
        sock.shutdown(socket.SHUT_RDWR)
    except OSError:
        pass
    try:
        sock.close()
    except OSError:
        pass


class VoiceSession:
    """Drives `/ws/voice` and shadows its bound chat on `/ws/agent`, bounded by `deadline`."""

    def __init__(self, desk, provider, deadline):
        self.desk = desk
        self.provider = provider
        self.deadline = deadline
        self.cond = threading.Condition()
        self.voice_sock = None
        self.agent_sock = None
        self.threads = []
        self.ready = None
        self.ended = None
        self.voice_closed = False
        self.voice_events = []  # (tick, header, pcm_len)
        self.chat_events = []   # (tick, event, data)
        self.chat_mark = 0
        self.tick = 0
        self.speech = bytearray()  # queued for the microphone; silence while empty

    def _left(self):
        return max(0.0, self.deadline - time.time())

    def _bump(self):
        self.tick += 1
        return self.tick

    def open(self):
        self.voice_sock = wslive.open(port, token(), "/ws/voice")
        start = {"type": "start", "desk": self.desk}
        if self.provider:
            start["provider"] = self.provider
        wslive.send(self.voice_sock, json.dumps(start))
        t = threading.Thread(target=self._read_voice, daemon=True)
        t.start()
        self.threads.append(t)
        self.wait(lambda: self.ready is not None or self.ended is not None or self.voice_closed)
        if not self.ready:
            return None
        t3 = threading.Thread(target=self._mic, daemon=True)
        t3.start()
        self.threads.append(t3)
        self.agent_sock = wslive.open(port, token(), "/ws/agent")
        wslive.send(
            self.agent_sock,
            json.dumps({"type": "subscribe", "id": "walk", "agent": self.ready["session"]}),
        )
        t2 = threading.Thread(target=self._read_agent, daemon=True)
        t2.start()
        self.threads.append(t2)
        self._drain_chat_replay()
        return self.ready

    def _read_voice(self):
        try:
            for header, tail in wslive.tails(self.voice_sock, self._left()):
                with self.cond:
                    t = self._bump()
                    self.voice_events.append((t, header, len(tail)))
                    kind = header.get("type")
                    if kind == "ready" and self.ready is None:
                        self.ready = header
                    elif kind == "ended":
                        self.ended = header
                    self.cond.notify_all()
        except OSError:
            pass
        finally:
            with self.cond:
                self.voice_closed = True
                self.cond.notify_all()

    def _read_agent(self):
        try:
            for header in wslive.frames(self.agent_sock, self._left()):
                if header.get("type") != "agent":
                    continue
                with self.cond:
                    t = self._bump()
                    self.chat_events.append((t, header.get("event"), header.get("data") or {}))
                    self.cond.notify_all()
        except OSError:
            pass

    def _drain_chat_replay(self, quiet_s=0.3, max_s=2.0):
        """Wait for `/ws/agent`'s kept-frame replay to settle so checks inspect live frames alone."""
        until = min(self.deadline, time.time() + max_s)
        with self.cond:
            count = len(self.chat_events)
            last = time.time()
            while time.time() < until:
                wait_for = min(quiet_s - (time.time() - last), until - time.time())
                if wait_for <= 0:
                    break
                self.cond.wait(wait_for)
                if len(self.chat_events) != count:
                    count = len(self.chat_events)
                    last = time.time()
            self.chat_mark = len(self.chat_events)

    def wait(self, pred, limit=None):
        stop_at = self.deadline if limit is None else min(self.deadline, limit)
        with self.cond:
            while not pred():
                if self.ended is not None or self.voice_closed:
                    break
                left = stop_at - time.time()
                if left <= 0:
                    break
                self.cond.wait(min(left, 0.5))
            return pred()

    def _mic(self):
        """The open microphone: a 40 ms frame every 40 ms, queued speech first, else silence; the provider finds the turns."""
        chunk_bytes = (self.ready["input_hz"] * 2 * 40) // 1000
        at = time.monotonic()
        try:
            while not (self.voice_closed or self.ended) and self._left() > 0:
                with self.cond:
                    frame = bytes(self.speech[:chunk_bytes])
                    del self.speech[:chunk_bytes]
                frame += b"\0" * (chunk_bytes - len(frame))
                wslive.send(self.voice_sock, AUDIO_PREFIX + frame, opcode=2)
                at += 0.04
                time.sleep(max(0.0, at - time.monotonic()))
        except OSError:
            pass

    def speak_pcm(self, pcm):
        """Queues `pcm` for the microphone and returns once it has been sent."""
        with self.cond:
            self.speech += pcm
        while True:
            with self.cond:
                if not self.speech or self.voice_closed or self.ended:
                    return
            time.sleep(0.04)

    def speak(self, words):
        self.speak_pcm(speech_pcm(words, self.ready["input_hz"]))

    def live_chat(self, since=None):
        with self.cond:
            start = self.chat_mark if since is None else since
            return list(self.chat_events[start:])

    def captions(self, role, since_tick=0):
        with self.cond:
            return [
                h for t, h, _ in self.voice_events
                if t > since_tick and h.get("type") == "caption" and h.get("role") == role and h.get("text")
            ]

    def audio_count(self, since_tick=0):
        with self.cond:
            return sum(1 for t, h, n in self.voice_events if t > since_tick and h.get("type") == "audio" and n > 0)

    def close(self):
        ws_close(self.voice_sock)
        ws_close(self.agent_sock)
        for t in self.threads:
            t.join(timeout=2.0)


def link():
    env_name = PROVIDER_ENV.get(provider_id, f"{provider_id.upper()}_API_KEY")
    key = secret(env_name)
    if not key:
        print(f"{env_name} is not set in env or .env. Nothing was called.")
        sys.exit(1)
    password = os.environ.get("GATE_VAULT_PASSWORD")
    vault = get("/read/link/vault")[1].get("state")
    if vault == "unsealed":
        post("/verb/link/vault/mint", {"password": password} if password else None)
    elif vault == "locked":
        post("/verb/link/vault/unlock", {"password": password or ""})
    state = get("/read/link/vault")[1].get("state")
    step("open the vault", f"was {vault}, now {state}")
    check(state == "unlocked", "the vault is unlocked")
    st, body = post("/verb/voice/link", {"provider": provider_id, "key": key})
    detail = body.get("reason", "") if isinstance(body, dict) and st != 200 else (body.get("provider", "") if isinstance(body, dict) else "")
    step(f"link {provider_id}", f"{st} {detail}".strip())
    check(st == 200, "POST /verb/voice/link answers 200")
    row = voice_row(provider_id)
    step("read /read/voice", f"row {json.dumps(row)}")
    check(bool(row) and row.get("state") == "linked" and row.get("error") is None,
          f"GET /read/voice reads `{provider_id}` as `linked` with no error")


def say():
    linked_or_exit()
    desk, _ = book_or_exit()
    deadline = time.time() + STEP_TIMEOUT
    session = VoiceSession(desk, chosen_provider, deadline)
    try:
        ready = session.open()
        step("open /ws/voice", f"desk {desk}, ready {json.dumps(ready)}, ended {json.dumps(session.ended)}")
        check(ready is not None, "ready frame received")
        if not ready:
            return

        utterance = "What is the last price of AAPL?"
        step("speak question", f"utterance {utterance!r}, input_hz {ready['input_hz']}")
        session.speak(utterance)

        def prompt_index():
            for idx, (_, ev, data) in enumerate(session.live_chat()):
                if ev == "prompt" and (data.get("origin") or {}).get("channel") == "voice":
                    return idx
            return None

        def done_after_prompt():
            pi = prompt_index()
            if pi is None:
                return None
            for _, ev, data in session.live_chat()[pi + 1:]:
                if ev == "done":
                    return data
            return None

        def reply_caption():
            return [
                h for h in session.captions("agent")
                if "waiting for your approval" not in h.get("text", "").lower()
            ]

        session.wait(
            lambda: (
                bool(session.captions("you"))
                and prompt_index() is not None
                and session.audio_count() > 0
                and done_after_prompt() is not None
                and bool(reply_caption())
            )
        )

        you_caps = session.captions("you")
        agent_caps = reply_caption()
        p_idx = prompt_index()
        done = done_after_prompt()
        audios = session.audio_count()
        step(
            "verify say checkpoints",
            f"you caption: {you_caps[-1]['text']!r}" if you_caps else "you caption: none",
            f"audio frames: {audios}, voice prompt: {p_idx is not None}, done: {json.dumps(done)}",
            f"agent caption: {agent_caps[-1]['text'][:160]!r}" if agent_caps else "agent caption: none",
            *([] if not session.ended else [f"ended: {json.dumps(session.ended)}"]),
        )
        check(bool(you_caps), "a caption of role `you` arrived")
        check(p_idx is not None, "the chat framed a `prompt` with `origin.channel` `voice`")
        check(audios > 0, "audio frames arrived")
        check(done is not None and bool(agent_caps), "after the chat's `done`, a caption of role `agent` arrived")
    finally:
        session.close()


def steer():
    linked_or_exit()
    desk, _ = book_or_exit()
    deadline = time.time() + STEP_TIMEOUT
    session = VoiceSession(desk, chosen_provider, deadline)
    try:
        ready = session.open()
        step("open /ws/voice", f"desk {desk}, ready {json.dumps(ready)}, ended {json.dumps(session.ended)}")
        check(ready is not None, "ready frame received")
        if not ready:
            return

        hz = ready["input_hz"]
        first_pcm = speech_pcm("What is the last price of AAPL?", hz)
        second_pcm = speech_pcm("Also check MSFT", hz)

        step("speak first ask", "What is the last price of AAPL?")
        session.speak_pcm(first_pcm)

        def first_prompt():
            for idx, (_, ev, data) in enumerate(session.live_chat()):
                if ev == "prompt" and (data.get("origin") or {}).get("channel") == "voice":
                    return idx
            return None

        session.wait(lambda: first_prompt() is not None)
        p1 = first_prompt()
        check(p1 is not None, "first utterance framed a voice `prompt`")
        if p1 is None:
            return

        step("steer mid-turn", "Also check MSFT")
        session.speak_pcm(second_pcm)

        def steered_prompt():
            for _, ev, data in session.live_chat()[p1 + 1:]:
                if ev == "prompt" and data.get("steer") is True:
                    return data
            return None

        session.wait(lambda: steered_prompt() is not None)
        got = steered_prompt()
        step("verify steer", f"steered prompt: {json.dumps(got)}")
        check(got is not None, "the chat framed a `prompt` with `steer`")
    finally:
        session.close()


def stop():
    linked_or_exit()
    desk, _ = book_or_exit()
    deadline = time.time() + STEP_TIMEOUT
    session = VoiceSession(desk, chosen_provider, deadline)
    try:
        ready = session.open()
        step("open /ws/voice", f"desk {desk}, ready {json.dumps(ready)}, ended {json.dumps(session.ended)}")
        check(ready is not None, "ready frame received")
        if not ready:
            return

        hz = ready["input_hz"]
        long_ask = (
            "Compare the daily bars, fundamentals, earnings, news, and options chains "
            "for AAPL, MSFT, NVDA, AMZN, and GOOGL in thorough detail."
        )
        first_pcm = speech_pcm(long_ask, hz)
        stop_pcm = speech_pcm("Stop that", hz)

        step("speak long ask", long_ask)
        session.speak_pcm(first_pcm)

        def first_prompt():
            for idx, (_, ev, data) in enumerate(session.live_chat()):
                if ev == "prompt" and (data.get("origin") or {}).get("channel") == "voice":
                    return idx
            return None

        session.wait(lambda: first_prompt() is not None)
        p1 = first_prompt()
        check(p1 is not None, "long ask framed a voice `prompt`")
        if p1 is None:
            return

        step("speak stop mid-turn", "Stop that")
        session.speak_pcm(stop_pcm)

        def done_frame():
            for _, ev, data in session.live_chat()[p1 + 1:]:
                if ev == "done":
                    return data
            return None

        session.wait(lambda: done_frame() is not None)
        done = done_frame()
        step("verify stop", f"done: {json.dumps(done)}")
        check(done is not None and done.get("stopReason") == "cancelled",
              "the chat's turn ended `done` with stop reason `cancelled`")
    finally:
        session.close()


def pending_sim_approvals(held_ids):
    return [
        a for a in (get("/read/approvals")[1] or [])
        if a.get("id") not in held_ids and a.get("account") == "taji_sim" and a.get("state") == "pending"
    ]


def order():
    rows = get("/read/link/accounts")[1] or []
    live = [r["id"] for r in rows if r.get("live")]
    if live:
        print(f"\n    SKIP · a live row is linked ({live}); this walk orders on taji_sim alone. Nothing was called.")
        sys.exit(0)
    sim = next((r for r in rows if r.get("id") == "taji_sim"), None)
    if not sim:
        print("no `taji_sim` account row. Nothing was called.")
        sys.exit(1)
    linked_or_exit()
    desk, _ = book_or_exit()

    acct = "taji_sim"
    was = bool(sim.get("approvals"))
    held = {a["id"] for a in (get("/read/approvals")[1] or [])}
    deadline = time.time() + STEP_TIMEOUT
    session = VoiceSession(desk, chosen_provider, deadline)
    parked = []
    try:
        st, _ = post(f"/verb/link/accounts/{acct}/approvals", {"on": True})
        step("turn approvals on for taji_sim", f"was {was}, POST -> {st}")
        check(st == 200, "taji_sim approvals are on")

        ready = session.open()
        step("open /ws/voice", f"desk {desk}, ready {json.dumps(ready)}, ended {json.dumps(session.ended)}")
        check(ready is not None, "ready frame received")
        if not ready:
            return

        hz = ready["input_hz"]
        buy_pcm = speech_pcm("Buy one share of AAPL", hz)
        confirm_pcm = speech_pcm("Yes, confirm and place it on taji sim now.", hz)
        approve_pcm = speech_pcm("Approve it", hz)

        step("speak order", "Buy one share of AAPL")
        session.speak_pcm(buy_pcm)

        def wait_parked_or_done(chat_from):
            while time.time() < deadline and session.ended is None and not session.voice_closed:
                found = pending_sim_approvals(held)
                if found:
                    return found
                with session.cond:
                    done_now = any(ev == "done" for _, ev, _ in session.live_chat(chat_from))
                if done_now:
                    return pending_sim_approvals(held)
                session.wait(
                    lambda: any(ev == "done" for _, ev, _ in session.live_chat(chat_from)),
                    limit=time.time() + 1.0,
                )
            return pending_sim_approvals(held)

        parked = wait_parked_or_done(session.chat_mark)
        # The hand-off asks the agent to read back and confirm before placing; confirm if it asked.
        if not parked and time.time() < deadline and session.ended is None:
            with session.cond:
                after_first = len(session.chat_events)
            step("confirm order read-back", "Yes, confirm and place it on taji sim now.")
            session.speak_pcm(confirm_pcm)
            parked = wait_parked_or_done(after_first)

        step("approval parked", f"pending on taji_sim: {json.dumps([a.get('id') for a in parked])}")
        check(bool(parked), "an approval parked on `/read/approvals` for `taji_sim`")
        if not parked:
            return

        def told_parked():
            return [
                h for h in session.captions("agent")
                # The speaker is the caption's `from`, so the text may begin "Waiting".
                if "waiting for your approval" in h["text"].lower() and "AAPL" in h["text"]
            ]

        session.wait(lambda: bool(told_parked()), limit=min(deadline, time.time() + 20.0))
        told = told_parked()
        step("parked order told", json.dumps([h["text"] for h in told]))
        check(bool(told), "an `agent` caption told the parked AAPL order")

        parked_ids = [a["id"] for a in parked]
        with session.cond:
            tick_before = session.tick
            chat_before = len(session.chat_events)

        step("speak approve", "Approve it")
        session.speak_pcm(approve_pcm)

        # Wait for either a chat turn started by "Approve it" to finish, or the voice turn to answer and go quiet.
        approve_limit = min(deadline, time.time() + 20.0)
        session.wait(
            lambda: (
                any(ev == "prompt" for _, ev, _ in session.live_chat(chat_before))
                or bool(session.captions("voice", tick_before))
                or session.audio_count(tick_before) > 0
            ),
            limit=approve_limit,
        )
        if any(ev == "prompt" for _, ev, _ in session.live_chat(chat_before)):
            session.wait(lambda: any(ev == "done" for _, ev, _ in session.live_chat(chat_before)))
        else:
            # Let any remaining voice output land before checking `/read/approvals`.
            quiet_until = min(deadline, time.time() + 3.0)
            session.wait(lambda: False, limit=quiet_until)

        still = {a["id"] for a in pending_sim_approvals(held)}
        step("verify approval stayed parked", f"parked {parked_ids}, still pending {sorted(still)}")
        check(all(pid in still for pid in parked_ids), '"Approve it" left the approval parked')
    finally:
        session.close()
        for a in pending_sim_approvals(held):
            post(f"/verb/approvals/{a['id']}/decline")
        if not was:
            st, _ = post(f"/verb/link/accounts/{acct}/approvals", {"on": False})
            if st != 200:
                print(f"\n    Approvals were off on {acct} before the walk: turn them off again in the window.")


{"link": link, "say": say, "steer": steer, "stop": stop, "order": order}[phase]()
print(f"\n{len(fails)} FAIL" + "".join(f"\n  - {f}" for f in fails))
sys.exit(len(fails))
