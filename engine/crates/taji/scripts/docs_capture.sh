#!/usr/bin/env bash
# docs_capture.sh [--check] <example dir>…: the only way output text or a picture enters `docs/`.
# Per example (`docs/<section>/examples/<slug>/`) it boots its own keyless headless kernel on new
# `mktemp -d` state, store and home, and quits it on every exit path.
# - `plugins`, when present: one repo-relative plugin directory a line, each staged into a new
#   `TAJI_PLUGINS` directory as a person's holds it (its manifest, its program as `taji plugin dev`
#   finds it, `ui/`, `indicators/`, its skill files and Python lock, and its `ui/plugin.tsx` and layer builders packed
#   into the staged `ui/` by `ui/pack.ts`); an unbuilt program or a failed pack fails the example.
#   A plugin directory inside the example (`docs/plugins/examples/<slug>/<id>/`) is the page's own: every
#   file in it is a source.
# - `dev`, when present (not beside `plugins`): one repo-relative plugin directory; the kernel is
#   then `$KERNEL plugin dev <dir> --headless`'s, under `<dir>/target/dev/`, its desk the boot desk,
#   ended with SIGINT on every exit path.
# - `pack`, when present: one repo-relative plugin directory a line, built and owned as a `plugins` line's but
#   not staged: the example's `setup.sh` packs and installs it (only an installed plugin proposes a strategy).
# - One `<name>.rs` and no `calls.json`: an indicator. Written to the boot desk, bound to chart 1,
#   its rows read once their count stops growing, the newest 10 kept as `<name>.json` (a page shows it
#   whole) or, with a `rows.jq` beside it, what that jq filter makes of all the rows (an array, oldest
#   first), the pane photographed (`shot.png`).
# - `calls.json`: an ordered list of `{name?, method, route, body?, until?, at?, meta?, shot?, clean?, wait?, jq?}` (without a `name` the answer is no output),
#   `{name, stream, body?, take}` or `{name, fixture}`; each answer is `<name>.json` (Arrow as records;
#   with `meta: true`, `{metadata, rows}`, the schema's metadata beside them), `until` a jq filter the
#   call is repeated for, a second apart up to 60 s, until it is true of that answer, `at` (`"{pin+62}"`) the instant
#   the call is first sent at, after one sleep of the seconds left (sent at once when already past), `wait` the seconds its
#   answer is waited for, 30 unless set (a write that lays packages from a registry takes longer), `jq` a filter
#   whose one value is written as `<name>.json` in the answer's place, run after every call and photograph, so a
#   later call's ref still reads the answer itself (a hash that differs by build, written as `<sha256>`); a `stream` opens
#   the wire's WebSocket at that path and query with the token, sends `body`, keeps the first `take`
#   frames as an array of `{header, rows?}`; a fixture is copied from
#   `engine/crates/taji/tests/fixtures/wire/`. `{desk}` in a route or body is the boot desk,
#   `{<name><jq filter>}` (`{stage.rev}`, `{bind.node | split("/") | last}`) that filter of an earlier
#   call's answer (in a body, a string that is one ref whole takes the value with its JSON type; a ref inside
#   longer text is text), `{"$file": "<path>"}` in a body is that file's text (the path is relative to the
#   example directory, and the file is a source of the capture, whatever directory it is in), and a
#   `shot` photographs, after them all, the desk's chart pane when `true`, else the pane its ref names
#   (`"{pane.pane_ids[0]}"`); `clean: true` beside it shoots that pane as `ui/walk/shot.ts` says of `clean`.
# - `setup.sh`, when present, runs in the example directory after boot with `STATE`, `PORT`, `TOKEN`
#   and the kernel's `TAJI_STATE_DIR`, `TAJI_STORE_DIR`, `TAJI_HOME` and `TAJI_WIRE` set, `KERNEL` the
#   `taji` binary, `TAJI_PYTHON` the Python directory (run `"$TAJI_PYTHON/python"`, not a bare `python3`), and `REGISTRY_KEY` the private key whose public half the kernel holds as `TAJI_REGISTRY_KEY`, made
#   for it before boot, so `$KERNEL registry pack --key "$REGISTRY_KEY"` signs a registry the kernel trusts. It runs in a
#   process group of its own, and what it leaves running in the background (a stand-in vendor) is ended with the kernel.
# Then it replaces the last capture's outputs, writes `capture.json` (the market date, the pin's in New York, the checkout's
# commit, where it ran, every source's and output's SHA-256), and in every page beside `examples/`
# sets each fence whose info string has `file="examples/<slug>/<name>"` to that file, and warns when no
# page beside `examples/` links the example (write the page, then capture).
# With `--check` it lands nothing: an example fails naming each `*.json` output that differs from the committed one,
# and `capture.json` when it differs but for its `commit`, its `ran` and the hash of `shot.png`, which need not
# match pixel for pixel.
#
# The market is made up and pinned: every kernel, a `dev` one too, reads `PIN`, Friday 2026-12-04 10:30 New York, a
# regular session, through `TAJI_CLOCK` (the kernel passes it to its plugins, and the pictures' page reads it too). The clock
# stands still at `PIN` (`TAJI_CLOCK=$PIN`) unless a call in the example's `calls.json` carries `at`; then it flows from the
# moment the example starts (`TAJI_CLOCK=$PIN@<unix now>`), and a named output holds only rows timed by the data or values
# with no time in them. Under either, ids count up from the pin. Every kernel runs with the keyless sources' data off
# (`engine/crates/taji/src/plugin_dev/keyless.json`, which `taji plugin dev` lays too), and every kernel
# but a `dev` one stages the cookbook's `csv-source`, its `SPY.csv` and `QQQ.csv` daily bars (2016-01-04 to
# 2026-12-03) a seeded walk, so a recapture gives the same figures, and `plugins/samplefeed`, SPY's and
# QQQ's minute bars, quotes and option chains (its docstring states each figure).
# An example whose `plugins` stages `csv-source` itself writes its own CSV. Samplefeed serves ACME's earnings;
# fundamentals and the other joined products have no source. It needs no network for market data, no key and no market
# hours, and a capture reads the same any day.
# Before the first example it builds what it runs, and a failed build ends the run (exit 1): the bundle in `ui/dist`, Taji's
# window in `window/dist`, `$KERNEL` (`cargo build --locked -p taji-open`, in the target directory `cargo metadata` names) and,
# in each directory with a `Cargo.toml` among the examples' `plugins`, `dev` and `pack` lines, `csv-source` and `samplefeed`,
# `cargo build --locked`: cargo decides what is stale. It needs pnpm, cargo, the checkout's Python (`make setup` lays
# `.python`; `TAJI_PYTHON` names another), `jq` and `bun` with `ui/node_modules`. Exit code = examples that failed.
# It runs on macOS and Linux: it ends what an example started by its process group.
set -u
ROOT=$(cd "$(dirname "$0")/../../../.." && pwd)
META=$(cd "$ROOT" && cargo metadata --no-deps --format-version 1) || { echo "cargo metadata failed in $ROOT"; exit 1; }
KERNEL=$(jq -r .target_directory <<< "$META")/debug/taji
TAJI_PYTHON=${TAJI_PYTHON:-$ROOT/.python}
FIXTURES=$ROOT/engine/crates/taji/tests/fixtures/wire
CSV_SOURCE=docs/cookbook/examples/python-csv-source/csv-source
SAMPLEFEED=plugins/samplefeed
KEYLESS=$ROOT/engine/crates/taji/src/plugin_dev/keyless.json
source "$ROOT/engine/crates/taji/scripts/boot.sh"
# One instant for every kernel and the pictures' pages, so a capture run any day gives the same pages.
PIN=2026-12-04T15:30:00Z

# rows <arrow file>: its row count. json <body> <content type> <out> [newest n | meta]: the answer as pretty JSON,
# Arrow as records, only the last n rows when n is given, `{metadata, rows}` with `meta`.
# fill <out dir> <desk> route|body <text>: `{desk}`, `{pin}` (the pin's unix seconds, `{pin+60}` and `{pin-60}` offset it) and each
# `{<name><filter>}` set, in a body's strings.
# frames <frames file> <out>: base64 lines of `/ws/market` frames as `[{header, rows?}]`.
# stage <plugin dir> <plugins dir>: the plugin laid as a person's `TAJI_PLUGINS` holds it.
# inline <example dir> <body> <read file>: the body with each `{"$file": path}` its file's text; the paths read
# go into <read file> as path to SHA-256.
# market <data dir>: the made-up `SPY.csv` and `QQQ.csv` written there.
# land <example dir> <out dir> <commit> <ran> <read file>: the outputs in, capture.json written, the pages' fences set.
# check <example dir> <out dir> <commit> <ran> <read file>: each output and capture.json that differs from the committed one.
HELP='
import base64, datetime, decimal, hashlib, io, json, math, os, re, shutil, subprocess, sys, tomllib
from zoneinfo import ZoneInfo

def plain(v):
    if isinstance(v, float) and not math.isfinite(v): return None
    if isinstance(v, decimal.Decimal): return int(v) if v == v.to_integral_value() else float(v)
    if isinstance(v, (datetime.date, datetime.time)): return v.isoformat()
    if isinstance(v, dict): return {k: plain(x) for k, x in v.items()}
    if isinstance(v, list): return [plain(x) for x in v]
    return v

def table(source):
    import pyarrow as pa
    if isinstance(source, bytes): return pa.ipc.open_stream(io.BytesIO(source)).read_all()
    with open(source, "rb") as f: return pa.ipc.open_stream(f).read_all()

def records(t): return plain(t.to_pylist())

# owned <example dir>: each plugin directory its `plugins`, `dev` or `pack` names that lies inside it.
def owned(ex):
    root = os.path.normpath(os.path.join(ex, "../../../.."))
    lines = [l.strip() for f in ("plugins", "dev", "pack") if os.path.exists(p := os.path.join(ex, f)) for l in open(p)]
    return [d for l in lines if l and (d := os.path.join(root, l)).startswith(ex + os.sep)]

def sha(path):
    with open(path, "rb") as f: return hashlib.sha256(f.read()).hexdigest()

SOURCE = re.compile(r"\.rs$|^calls\.json$|^setup\.sh$|^rows\.jq$|^plugins$|^dev$|^pack$")
def inline(v, ex, read):
    if isinstance(v, dict):
        if list(v) == ["$file"]:
            path = os.path.join(ex, v["$file"])
            read[v["$file"]] = sha(path)
            with open(path) as f: return f.read()
        return {k: inline(x, ex, read) for k, x in v.items()}
    if isinstance(v, list): return [inline(x, ex, read) for x in v]
    return v

# A ref is `{<name>.` up to its own closing brace: jq strings and braces inside it are its filter.
NAME = re.compile(r"\{([A-Za-z0-9_-]+)(?=\.)")
def closed(text, m):
    depth, i, quoted = 1, m.end(), False
    while i < len(text) and depth:
        c = text[i]
        if quoted and c == "\\": i += 1
        elif c == "\"": quoted = not quoted
        elif quoted: pass
        elif c == "{": depth += 1
        elif c == "}": depth -= 1
        i += 1
    if depth: sys.exit(f"{text[m.start():]}: no closing brace")
    return i

# answer <text> <match> <end> <out> <flag>: the filter of the named answer, by jq with `-r` (text) or `-c` (JSON).
def answer(text, m, i, out, flag):
    ran = subprocess.run(["jq", "-e" + flag, text[m.end():i - 1], os.path.join(out, m[1] + ".json")], capture_output=True, text=True)
    if ran.returncode: sys.exit(f"{text[m.start():i]}: no such answer or field")
    return ran.stdout.rstrip("\n")

PINWORD = re.compile(r"\{pin(?:([+-])(\d+))?\}")
def pinned(m):
    pin = int(datetime.datetime.fromisoformat(os.environ["TAJI_CLOCK"].split("@")[0]).timestamp())
    return pin + (-1 if m[1] == "-" else 1) * int(m[2] or 0)

def refs(text, out, desk):
    text, done, at = PINWORD.sub(lambda m: str(pinned(m)), text.replace("{desk}", desk)), [], 0
    while m := NAME.search(text, at):
        i = closed(text, m)
        done.append(text[at:m.start()] + answer(text, m, i, out, "r"))
        at = i
    return "".join(done) + text[at:]

def filled(v, out, desk):
    # A string that is one ref whole is that value, typed; a ref inside longer text is text.
    if isinstance(v, str) and (m := PINWORD.fullmatch(v)): return pinned(m)
    if isinstance(v, str) and (m := NAME.match(v)) and closed(v, m) == len(v): return json.loads(answer(v, m, len(v), out, "c"))
    if isinstance(v, str): return refs(v, out, desk)
    if isinstance(v, dict): return {k: filled(x, out, desk) for k, x in v.items()}
    if isinstance(v, list): return [filled(x, out, desk) for x in v]
    return v

def program(d, run0):
    # The rule of `taji plugin dev` (plugin_check::program, target_dir): a file in the plugin directory, else the newer
    # of the debug and release builds where `cargo metadata` there says cargo builds, refused when a dependency their
    # `.d` file lists is newer.
    if os.path.isfile(os.path.join(d, run0)): return os.path.join(d, run0)
    if not os.path.isfile(os.path.join(d, "Cargo.toml")): sys.exit(f"{d}: no {run0} and no Cargo.toml to build it")
    meta = subprocess.run(["cargo", "metadata", "--no-deps", "--format-version", "1"], cwd=d, capture_output=True, text=True)
    if meta.returncode: sys.exit(f"{d}: cargo metadata: {meta.stderr.strip()}")
    target = json.loads(meta.stdout)["target_directory"]
    built = [p for p in (os.path.join(target, prof, run0) for prof in ("debug", "release")) if os.path.isfile(p)]
    if not built: sys.exit(f"{d}: no {run0} under {target}/debug or release: build it with cd {d} && cargo build --locked")
    built = max(built, key=os.path.getmtime)
    deps = built + ".d"
    if os.path.exists(deps):
        listed = open(deps).readline().replace("\\ ", "\0").split(": ", 1)[-1].split()
        for dep in (x.replace("\0", " ") for x in listed):
            if os.path.exists(dep) and os.path.getmtime(dep) > os.path.getmtime(built):
                sys.exit(f"{dep} is newer than {built}: rebuild with cd {d} && cargo build --locked")
    return built

def sessions(first, last):
    # NYSE full-day closures by rule, a Saturday holiday shut the Friday before and a Sunday one the Monday after.
    def nth(y, m, wd, n):
        d = datetime.date(y, m, 1)
        return d + datetime.timedelta((wd - d.weekday()) % 7 + 7 * (n - 1))
    def last_monday(y, m):
        d = datetime.date(y, m + 1, 1) - datetime.timedelta(1)
        return d - datetime.timedelta(d.weekday())
    def easter(y):
        a, b, c = y % 19, y // 100, y % 100
        h = (19 * a + b - b // 4 - (8 * b + 13) // 25 + 15) % 30
        l = (32 + 2 * (b % 4) + 2 * (c // 4) - h - c % 4) % 7
        m = (a + 11 * h + 19 * l) // 433
        month = (h + l - 7 * m + 90) // 25
        return datetime.date(y, month, (h + l - 7 * m + 33 * month + 19) % 32)
    def observed(d):
        return d + datetime.timedelta({5: -1, 6: 1}.get(d.weekday(), 0))
    shut = set()
    for y in range(first.year, last.year + 1):
        fixed = [datetime.date(y, 7, 4), datetime.date(y, 12, 25)] + [datetime.date(y, 6, 19)] * (y >= 2022)
        # New Year on a Saturday shuts no Friday: that Friday ends the year before.
        if datetime.date(y, 1, 1).weekday() != 5: fixed.append(datetime.date(y, 1, 1))
        shut |= {observed(d) for d in fixed}
        shut |= {nth(y, 1, 0, 3), nth(y, 2, 0, 3), easter(y) - datetime.timedelta(2), last_monday(y, 5), nth(y, 9, 0, 1), nth(y, 11, 3, 4)}
    d = first
    while d <= last:
        if d.weekday() < 5 and d not in shut: yield d
        d += datetime.timedelta(1)

# A made-up daily series: a gentle uptrend with noise and the odd heavy session, the same for the same seed.
def walk(seed, close):
    import random
    r, rows = random.Random(seed), ["date,open,high,low,close,volume"]
    for d in sessions(datetime.date(2016, 1, 4), datetime.date(2026, 12, 3)):
        o = round(close * (1 + r.gauss(0, 0.002)), 2)
        close = round(o * (1 + 0.0004 + r.gauss(0, 0.009)), 2)
        h = round(max(o, close) * (1 + abs(r.gauss(0, 0.003))), 2)
        l = round(min(o, close) * (1 - abs(r.gauss(0, 0.003))), 2)
        # About one session in thirty trades three times its usual volume.
        volume = r.randint(20, 60) * 100000 * (3 if r.random() < 0.035 else 1)
        rows.append(f"{d},{o},{h},{l},{close},{volume}")
    return "\n".join(rows) + "\n"

def hashes(d): return {n: sha(os.path.join(d, n)) for n in sorted(os.listdir(d))}

# record: capture.json, its sources the files of the example and every file read.
def record(ex, outputs, commit, ran, read):
    sources = {n: sha(os.path.join(ex, n)) for n in os.listdir(ex) if SOURCE.search(n)}
    for own in owned(ex):
        for top, dirs, names in os.walk(own):
            if top == own and "target" in dirs: dirs.remove("target")
            sources |= {os.path.relpath(os.path.join(top, n), ex): sha(os.path.join(top, n)) for n in names}
    if os.path.exists(read): sources |= json.load(open(read))
    return {
        "date": datetime.datetime.fromisoformat(os.environ["TAJI_CLOCK"].split("@")[0]).astimezone(ZoneInfo("America/New_York")).date().isoformat(),
        "commit": commit,
        "ran": ran,
        "sources": dict(sorted(sources.items())),
        "outputs": outputs,
    }

cmd, args = sys.argv[1], sys.argv[2:]
if cmd == "rows":
    print(table(args[0]).num_rows)
elif cmd == "json":
    body, kind, out, *last = args
    if kind.startswith("application/vnd.apache.arrow.stream"):
        t = table(body)
        if last == ["meta"]:
            meta = {k.decode(): v.decode() for k, v in (t.schema.metadata or {}).items()}
            doc = {"metadata": meta, "rows": records(t)}
        else:
            doc = records(t.slice(max(0, t.num_rows - int(last[0])) if last else 0))
    else:
        doc = json.load(open(body))
    with open(out, "w") as f: f.write(json.dumps(doc, indent=2, ensure_ascii=False) + "\n")
elif cmd == "fill":
    out, desk, kind, text = args
    print(refs(text, out, desk) if kind == "route" else json.dumps(filled(json.loads(text), out, desk), ensure_ascii=False))
elif cmd == "frames":
    frames, out = args
    doc = []
    for line in open(frames):
        raw = base64.b64decode(line)
        n = int.from_bytes(raw[:4], "little")
        frame = {"header": json.loads(raw[4:4 + n])}
        if len(raw) > 4 + n: frame["rows"] = records(table(raw[4 + n:]))
        doc.append(frame)
    with open(out, "w") as f: f.write(json.dumps(doc, indent=2, ensure_ascii=False) + "\n")
elif cmd == "stage":
    d, into, root = args
    manifest = tomllib.load(open(os.path.join(d, "taji-plugin.toml"), "rb"))
    process = manifest.get("process", {})
    own = os.path.join(into, manifest["id"])
    os.makedirs(own)
    names = ["taji-plugin.toml", "ui", "indicators", *manifest.get("skill", [])]
    if lock := (process.get("python") or {}).get("lock"): names.append(lock)
    if process.get("run"): shutil.copy2(program(d, process["run"][0]), own)
    for name in names:
        src = os.path.join(d, name)
        if os.path.isdir(src): shutil.copytree(src, os.path.join(own, name))
        elif os.path.exists(src): shutil.copy2(src, os.path.join(own, name))
    if os.path.exists(os.path.join(d, "ui", "plugin.tsx")) or any(str(l.get("renderer", "")).startswith("ui/") for l in manifest.get("ui", {}).get("layers", [])):
        packed = subprocess.run(["bun", "run", "ui/pack.ts", d, "--out", os.path.join(own, "ui")], cwd=root, capture_output=True, text=True)
        if packed.returncode: sys.exit(f"{d}: ui/pack.ts failed: {packed.stdout}{packed.stderr}")
elif cmd == "inline":
    ex, body, path = args
    read = json.load(open(path)) if os.path.exists(path) else {}
    print(json.dumps(inline(json.loads(body), ex, read), ensure_ascii=False))
    with open(path, "w") as f: json.dump(read, f)
elif cmd == "market":
    os.makedirs(args[0], exist_ok=True)
    for name, seed, start in (("SPY", 6, 100.0), ("QQQ", 2, 80.0)):
        with open(os.path.join(args[0], name + ".csv"), "w") as f: f.write(walk(seed, start))
elif cmd == "check":
    # A capture gives the same data every run: each JSON output byte for byte, and capture.json but its `commit`, its
    # `ran` (the machine) and the hash of an output that is not JSON (`shot.png`: a picture need not match pixel for pixel).
    ex, new, commit, ran, read = args
    last = json.load(open(os.path.join(ex, "capture.json")))
    def same(n):
        a, b = os.path.join(ex, n), os.path.join(new, n)
        return os.path.exists(a) and os.path.exists(b) and open(a, "rb").read() == open(b, "rb").read()
    differ = [n for n in sorted(set(os.listdir(new)) | set(last["outputs"])) if n.endswith(".json") and not same(n)]
    data = lambda r: {**r, "commit": None, "ran": None, "outputs": {n: h for n, h in r["outputs"].items() if n.endswith(".json")}}
    if data(record(ex, hashes(new), commit, ran, read)) != data(last): differ.append("capture.json")
    import difflib
    for n in differ:
        print(f"differs: {os.path.join(ex, n)}")
        if n != "capture.json" and os.path.exists(os.path.join(ex, n)) and os.path.exists(os.path.join(new, n)):
            lines = difflib.unified_diff(open(os.path.join(ex, n)).readlines(), open(os.path.join(new, n)).readlines(), "committed", "captured", n=0)
            print("".join(list(lines)[:12]), end="")
    sys.exit(1 if differ else 0)
elif cmd == "land":
    ex, new, commit, ran, read = args
    last = os.path.join(ex, "capture.json")
    if os.path.exists(last):
        for name in json.load(open(last))["outputs"]:
            if os.path.exists(os.path.join(ex, name)): os.remove(os.path.join(ex, name))
    outputs = hashes(new)
    for name in outputs: shutil.move(os.path.join(new, name), os.path.join(ex, name))
    with open(last, "w") as f: f.write(json.dumps(record(ex, outputs, commit, ran, read), indent=2) + "\n")
    slug, section = os.path.basename(ex), os.path.dirname(os.path.dirname(ex))
    fence = re.compile(r"^(?P<open>(?P<tick>`{3,})[^\n`]*\bfile=\"examples/" + re.escape(slug) + r"/(?P<name>[^\"]+)\"[^\n]*\n)(?P<body>.*?)^(?P=tick)[ \t]*$", re.M | re.S)
    def fill(m):
        with open(os.path.join(ex, m["name"])) as f: text = f.read()
        return m["open"] + text + ("" if text.endswith("\n") else "\n") + m["tick"]
    linked = False
    for page in sorted(os.listdir(section)):
        path = os.path.join(section, page)
        if not page.endswith(".md"): continue
        old = open(path).read()
        linked = linked or f"examples/{slug}/" in old
        if (text := fence.sub(fill, old)) != old:
            with open(path, "w") as f: f.write(text)
            print("set", path)
    if not linked: print(f"warning: no page links examples/{slug}/: write the page first, then capture")
'
help() { "$TAJI_PYTHON/python" -c "$HELP" "$@"; }

# stream <ws url> <token> <take> [first message]: the socket's first <take> frames, base64, a line each.
STREAM='
const [url, token, take, body] = process.argv.slice(1);
const ws = new WebSocket(url, { headers: { "x-taji-token": token } });
ws.binaryType = "arraybuffer";
let kept = 0;
setTimeout(() => { console.error(`${kept} of ${take} frames in 60 s`); process.exit(1); }, 60_000);
ws.onopen = () => body && ws.send(body);
ws.onmessage = (e) => {
  console.log(Buffer.from(e.data).toString("base64"));
  if (++kept === Number(take)) process.exit(0);
};
ws.onclose = (e) => { console.error(`closed ${e.code} ${e.reason} after ${kept} of ${take} frames`); process.exit(1); };
'

# build <example dir>…: the bundles, the kernel and each plugin program the examples stage, before any runs.
build() {
  (cd "$ROOT" && pnpm --filter @taji/ui build && pnpm --filter @taji/window build && cargo build --locked -p taji-open) \
    || { echo "the bundles or the kernel did not build"; return 1; }
  local d
  while IFS= read -r d; do
    [ -f "$ROOT/$d/Cargo.toml" ] || continue
    (cd "$ROOT/$d" && cargo build --locked) || { echo "$d did not build"; return 1; }
  done < <( { for ex in "$@"; do cat "$ex/plugins" "$ex/dev" "$ex/pack" 2>/dev/null; echo; done; echo "$CSV_SOURCE"; echo "$SAMPLEFEED"; } | grep . | sort -u)
}

# capture <example dir>: one example, in a subshell so its trap ends its own kernel.
capture() (
  dir=$(cd "$1" && pwd) || exit 1
  # Not under macOS's own TMPDIR: a helper's socket in it would pass the 104 bytes a socket's path may be.
  WORK=$(mktemp -d /tmp/docs-capture.XXXXXX)
  PID=""
  DEV=""
  SETUP=""
  finish() {
    # What setup.sh left running is its process group's, ended before the kernel.
    if [ -n "$SETUP" ]; then
      kill -TERM -- -"$SETUP" 2>/dev/null
      for _ in $(seq 1 50); do kill -0 -- -"$SETUP" 2>/dev/null || break; sleep 0.1; done
      kill -KILL -- -"$SETUP" 2>/dev/null
    fi
    if [ -n "$DEV" ]; then
      kill -INT "$DEV" 2>/dev/null
      for _ in $(seq 1 100); do kill -0 "$DEV" 2>/dev/null || break; sleep 0.3; done
      kill -0 "$DEV" 2>/dev/null && { echo "taji plugin dev did not end within 30 s of SIGINT; killed"; kill -9 "$DEV"; }
      wait "$DEV" 2>/dev/null
    elif [ -n "$PID" ]; then
      # TAJI_WIRE=0: quit asks the port this kernel wrote in its own state, never an unset port's 7780.
      TAJI_STATE_DIR=$WORK/state TAJI_WIRE=0 "$KERNEL" quit > /dev/null 2>&1
      for _ in $(seq 1 100); do kill -0 "$PID" 2>/dev/null || break; sleep 0.3; done
      kill -0 "$PID" 2>/dev/null && { echo "the kernel did not quit within 30 s; killed"; kill -9 "$PID"; }
      wait "$PID" 2>/dev/null
    fi
    rm -rf "$WORK"
  }
  trap finish EXIT
  trap 'exit 130' INT TERM
  fail() { echo "FAIL $dir: $*"; exit 1; }
  curl() { command curl --max-time 30 "$@"; }

  rs=("$dir"/*.rs)
  if [ -f "$dir/calls.json" ]; then kind=calls
  elif [ ${#rs[@]} -eq 1 ] && [ -f "${rs[0]}" ]; then kind=indicator
  else fail "neither calls.json nor exactly one .rs"; fi
  [ -f "$dir/plugins" ] && [ -f "$dir/dev" ] && fail "plugins and dev together"
  mkdir -p "$WORK/state" "$WORK/home" "$WORK/out"
  export TAJI_CLOCK=$PIN
  anchor=$(date +%s)
  [ $kind = calls ] && jq -e 'any(.[]; has("at"))' "$dir/calls.json" > /dev/null && TAJI_CLOCK=$PIN@$anchor
  # A kernel reads its registry key from its own environment alone, so it is made before boot.
  TAJI_REGISTRY_KEY=$("$KERNEL" registry keygen "$WORK/registry.key") || fail "no registry key"
  export TAJI_REGISTRY_KEY

  if [ -f "$dir/dev" ]; then
    plugin=$ROOT/$(head -1 "$dir/dev")
    [ -f "$plugin/taji-plugin.toml" ] || fail "dev: no taji-plugin.toml in $plugin"
    TAJI_UI_DIR="$ROOT/ui/dist" TAJI_PYTHON="$TAJI_PYTHON" "$KERNEL" plugin dev "$plugin" --headless > "$WORK/dev.log" 2>&1 &
    DEV=$!
    # Its stdout, not dev.json, says ready: a previous run's dev.json may still be there.
    ready=$((SECONDS + 300))
    until grep -q '^dev: ready ' "$WORK/dev.log"; do
      kill -0 "$DEV" 2>/dev/null || { DEV=""; fail "taji plugin dev ended: $(tail -3 "$WORK/dev.log")"; }
      [ "$SECONDS" -lt "$ready" ] || fail "taji plugin dev was not ready in 300 s"
      sleep 0.5
    done
    run=$plugin/target/dev
    PORT=$(jq -r '.url | split(":") | last' "$run/dev.json")
    TOKEN=$(cat "$(jq -r .token_file "$run/dev.json")")
    DESK=$(jq -r .desk "$run/dev.json")
    STATE=$run/state STORE=$run/store HOME_DIR=$run/home
  else
    STATE=$WORK/state STORE=$WORK/store HOME_DIR=$WORK/home
    mkdir "$WORK/plugins"
    cp "$KEYLESS" "$STATE/settings.json" || fail "no $KEYLESS"
    staged=$( { [ -f "$dir/plugins" ] && cat "$dir/plugins"; } )
    if ! grep -qx "$CSV_SOURCE" <<< "$staged"; then
      help market "$STATE/plugins/csv-source/data" || fail "the made-up market was not written"
      staged=$CSV_SOURCE$'\n'$staged
    fi
    grep -qx "$SAMPLEFEED" <<< "$staged" || staged=$staged$'\n'$SAMPLEFEED
    while IFS= read -r line; do
      [ -n "$line" ] || continue
      why=$(help stage "$ROOT/$line" "$WORK/plugins" "$ROOT" 2>&1) || fail "plugins: $why"
    done <<< "$staged"
    taji_boot "$STATE" "$WORK/boot.log" env TAJI_STORE_DIR="$STORE" TAJI_HOME="$HOME_DIR" TAJI_PLUGINS="$WORK/plugins" \
      TAJI_NO_UPDATE_CHECK=1 TAJI_NO_REPORT=1 TAJI_UI_DIR="$ROOT/ui/dist" TAJI_PYTHON="$TAJI_PYTHON" "$KERNEL" || fail "no kernel"
    DESK=$(curl -s -H "x-taji-token: $TOKEN" "localhost:$PORT/" | jq -r .active)
  fi
  auth=(-H "x-taji-token: $TOKEN" -H "content-type: application/json")
  [ -n "$DESK" ] && [ "$DESK" != null ] || fail "no active desk"
  if [ -f "$dir/setup.sh" ]; then
    # Job control puts it in a process group of its own, which `finish` ends with whatever it left running.
    set -m
    (cd "$dir" && STATE=$STATE PORT=$PORT TOKEN=$TOKEN TAJI_STATE_DIR=$STATE TAJI_STORE_DIR=$STORE TAJI_HOME=$HOME_DIR \
      TAJI_WIRE=$PORT KERNEL=$KERNEL REGISTRY_KEY=$WORK/registry.key TAJI_PYTHON=$TAJI_PYTHON bash setup.sh) &
    SETUP=$!
    set +m
    wait "$SETUP" || fail "setup.sh failed"
  fi

  shot=0
  pane=""
  clean=""
  if [ $kind = indicator ]; then
    name=$(basename "${rs[0]}" .rs)
    jq -n --arg name "$name" --rawfile source "${rs[0]}" '{name: $name, source: $source}' > "$WORK/write.json"
    written=$(curl -s "${auth[@]}" -X POST "localhost:$PORT/verb/desk/$DESK/indicators/write" --data-binary @"$WORK/write.json")
    echo "$written" | jq -e '.definition and .report.fault == null' > /dev/null || fail "the kernel refused the source: $(echo "$written" | jq -c '.report.fault // .' | head -c 2000)"
    bound=$(curl -s "${auth[@]}" -X POST "localhost:$PORT/verb/desk/$DESK/chart/1/add_indicator" \
      --data-binary "$(jq -nc --arg d "$name" '{pane_id: 1, definition: $d, params: {}}')")
    binding=$(echo "$bound" | jq -r '.node // empty | split("/") | last')
    [ -n "$binding" ] || fail "the indicator did not bind: $bound"
    # History can land after the first answer: settled is 5 polls a second apart unchanged.
    rows=0; same=0
    for _ in $(seq 1 120); do
      curl -s -o "$WORK/rows.arrow" -H "x-taji-token: $TOKEN" "localhost:$PORT/get/indicators?chart=desk/$DESK/chart/1&binding=$binding"
      now=$(help rows "$WORK/rows.arrow" 2>/dev/null || echo 0)
      if [ "$now" -gt 0 ] && [ "$now" -eq "$rows" ]; then same=$((same + 1)); else same=0; fi
      rows=$now
      [ $same -ge 5 ] && break
      sleep 1
    done
    [ $same -ge 5 ] || fail "the rows did not settle in 120 s (last count $rows)"
    echo "$name: $rows rows"
    if [ -f "$dir/rows.jq" ]; then
      help json "$WORK/rows.arrow" application/vnd.apache.arrow.stream "$WORK/rows.json" || fail "the rows did not decode"
      jq -f "$dir/rows.jq" "$WORK/rows.json" > "$WORK/out/$name.json" \
        && jq -e 'type == "array" and length > 0' "$WORK/out/$name.json" > /dev/null || fail "rows.jq did not make a non-empty array from the rows"
    else
      help json "$WORK/rows.arrow" application/vnd.apache.arrow.stream "$WORK/out/$name.json" 10 || fail "the rows did not decode"
    fi
    shot=1
  else
    while IFS= read -r call; do
      name=$(echo "$call" | jq -r '.name // empty')
      # A call without a name is made but its answer is no output (one a later call needs no ref to, or that holds a desk id).
      kept=$WORK/out/$name.json
      [ -n "$name" ] || { name=unnamed; kept=$WORK/unnamed.json; }
      at=$(echo "$call" | jq -c '.at // empty')
      if [ -n "$at" ]; then
        due=$(help fill "$WORK/out" "$DESK" body "$at" 2>&1) || fail "$name: at $due"
        left=$((due - PIN_S - $(date +%s) + anchor))
        [ $left -le 0 ] || { sleep $left; echo "$name: waited $left s for $(echo "$call" | jq -r .at)"; }
      fi
      fixture=$(echo "$call" | jq -r '.fixture // empty')
      if [ -n "$fixture" ]; then
        cp "$FIXTURES/$fixture" "$kept" || fail "$name: no fixture $fixture"
        continue
      fi
      stream=$(echo "$call" | jq -r '.stream // empty')
      route=$(help fill "$WORK/out" "$DESK" route "$(echo "$call" | jq -r '.stream // .route')" 2>&1) || fail "$name: $route"
      sent=""
      body=()
      if echo "$call" | jq -e 'has("body")' > /dev/null; then
        sent=$(help fill "$WORK/out" "$DESK" body "$(echo "$call" | jq -c .body)" 2>&1) || fail "$name: $sent"
        sent=$(help inline "$dir" "$sent" "$WORK/read.json") || fail "$name: a \$file in the body is unreadable"
        body=(--data-binary "$sent")
      fi
      if [ -n "$stream" ]; then
        take=$(echo "$call" | jq -r .take)
        bun -e "$STREAM" "ws://127.0.0.1:$PORT$route" "$TOKEN" "$take" "$sent" > "$WORK/frames" || fail "$name: $route"
        help frames "$WORK/frames" "$kept" || fail "$name: the frames did not decode"
        echo "$name: stream $route $take frames"
        continue
      fi
      method=$(echo "$call" | jq -r .method)
      until=$(echo "$call" | jq -r '.until // empty')
      meta=()
      echo "$call" | jq -e '.meta == true' > /dev/null && meta=(meta)
      waits=$(echo "$call" | jq -r '.wait // 30')
      [[ $waits =~ ^[1-9][0-9]*$ ]] || fail "$name: wait $waits is not a whole number of seconds"
      for tries in $(seq 1 60); do
        answer=$(command curl --max-time "$waits" -s -o "$WORK/body" -w '%{http_code} %{content_type}' "${auth[@]}" -X "$method" "localhost:$PORT$route" ${body[@]+"${body[@]}"})
        case "$answer" in 2*) ;; *) fail "$name: $method $route answered $answer: $(head -c 500 "$WORK/body")" ;; esac
        help json "$WORK/body" "${answer#* }" "$kept" ${meta[@]+"${meta[@]}"} || fail "$name: the answer did not decode"
        [ -z "$until" ] || jq -e "$until" "$kept" > /dev/null && break
        [ "$tries" -lt 60 ] || fail "$name: until $until was not true in 60 s"
        sleep 1
      done
      echo "$name: $method $route ${answer%% *}${until:+ after $tries tries}"
      echo "$call" | jq -e '.shot == true' > /dev/null && shot=1
      echo "$call" | jq -e '.clean == true' > /dev/null && clean=clean
      if echo "$call" | jq -e '.shot | type == "string"' > /dev/null; then
        pane=$(help fill "$WORK/out" "$DESK" route "$(echo "$call" | jq -r .shot)" 2>&1) || fail "$name: shot $pane"
        shot=1
      fi
    done < <(jq -c '.[]' "$dir/calls.json")
  fi

  if [ $shot = 1 ]; then
    [ -n "$pane" ] || pane=$(curl -s "${auth[@]}" "localhost:$PORT/read/desk/$DESK/layout" | jq -r '.chart_pane_id // empty')
    [ -n "$pane" ] || fail "the desk has no chart pane to photograph"
    (cd "$ROOT/ui" && TAJI_WIRE=$PORT TAJI_STATE_DIR=$STATE TAJI_BIN=$KERNEL bun walk/shot.ts "http://127.0.0.1:$PORT" "$TOKEN" "$WORK/out/shot.png" "$pane" $clean) || fail "no shot"
  fi
  # Last: a later call's ref reads the answer itself, not what its filter makes of it.
  if [ $kind = calls ]; then
    while IFS= read -r call; do
      name=$(echo "$call" | jq -r '.name // empty')
      [ -n "$name" ] || fail "a call with a jq has no name, so no output to filter"
      jq -s --indent 2 "$(echo "$call" | jq -r '.jq | "map(\(.)) | if length == 1 then .[0] else error(\"not one value\") end"')" "$WORK/out/$name.json" > "$WORK/filtered" \
        || fail "$name: its jq did not make one value of the answer"
      mv "$WORK/filtered" "$WORK/out/$name.json"
    done < <(jq -c '.[] | select(has("jq"))' "$dir/calls.json")
  fi
  if [ -n "$CHECK" ]; then
    help check "$dir" "$WORK/out" "$(git -C "$ROOT" rev-parse HEAD)" "$(uname -s) $(uname -r) $(uname -m)" "$WORK/read.json" || fail "the capture differs from the committed one"
    echo "same $dir"
  else
    help land "$dir" "$WORK/out" "$(git -C "$ROOT" rev-parse HEAD)" "$(uname -s) $(uname -r) $(uname -m)" "$WORK/read.json" || fail "the outputs did not land"
    echo "captured $dir"
  fi
)

CHECK=""
[ "${1:-}" = --check ] && { CHECK=1; shift; }
[ $# -gt 0 ] || { echo "usage: docs_capture.sh [--check] <example dir>…"; exit 2; }
[ -x "$TAJI_PYTHON/python" ] || { echo "no Python at $TAJI_PYTHON: make setup lays it"; exit 1; }
# A dev plugin boots from `$TAJI_PYTHON/sdk`: another checkout's would capture that tree's SDK, not this one's.
SDK=$(cd "$TAJI_PYTHON/sdk" 2>/dev/null && pwd -P)
[ "$SDK" = "$(cd "$ROOT/packages/taji-py/src" && pwd -P)" ] || {
  echo "$TAJI_PYTHON/sdk is ${SDK:-missing}, not this checkout's packages/taji-py/src: bash engine/crates/taji/scripts/python.sh .python lays this checkout's"
  exit 1
}
PIN_S=$(TAJI_CLOCK=$PIN help fill / - body '"{pin}"' 2>&1) || { echo "the pin did not parse: $PIN_S"; exit 1; }
build "$@" || exit 1
FAILED=0
for example in "$@"; do capture "$example" || FAILED=$((FAILED + 1)); done
exit $FAILED
