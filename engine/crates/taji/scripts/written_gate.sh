#!/usr/bin/env bash
# The packaged write's gate: a staged tree's (`stage.sh <os> <dir>`) or Taji.app's kernel writes a Python and a
# TypeScript backend with none of the tools a write runs on its `PATH`. Needs curl, the checkout's `.python` (`make
# setup`), which drives the wire and decodes the rows, and the network: the writes lay each backend's packages from PyPI
# and npm; the checkers are the package's own. The kernel boots headless on new `mktemp -d` state, store and home, on the package's own
# Python, with every `PATH` entry holding a `bun`, `uv`, `python3`, `ruff`, `ty`, `tsc` or `biome` left out; the sandbox's
# own tools found in such an entry (`bwrap`, `slirp4netns`, `iptables`, `ip`) are linked into a directory of the gate's.
# `TAJI_PLUGINS` holds one Python plugin, `gateprobe`, granted a host, whose row says whether this host's sandbox admits a
# process behind a proxy, as every registry run of a write is. Checks: `bun`, `uv` and `taji-process.js` with its
# declarations lie beside the kernel, the checkers' environments in the package's `python/envs/` and `bun/envs/` under
# their locks' names, and none of those tools is on its `PATH`. Where the sandbox admits it: `taji plugin
# check` starts a TypeScript plugin declaring no package (`hello`; its log printed where it fails); the write of
# `gatepy` (`[process.python] packages = ["numpy"]`) and of `gatets` (`package.json` declaring `simple-statistics`) each
# answer `<id>@1` seated, `<N>/files` carries the kernel's lock, and `get/<id>.average` serves its rows, the running mean
# of ten closes computed by the package, stamped `version: "1"`; a Python write (`gatepychild`, `subprocess.run` of its
# own interpreter) and a TypeScript one (`gatetschild`, `Bun.spawnSync` of its own Bun) each serve the `42` a child
# printed, as a package that starts a program does; a pane-only write (`gatepane`: `[[ui.panes]]`, no `[process]`, its entry `ui/plugin.tsx`) answers
# `gatepane@1` and its frame document's entry module is served 200 as JavaScript; then a write failing each of the four checkers (ruff,
# ty, tsc, Biome) is 422 `check` with the finding at its file and line, storing nothing; after every write, the state dir
# holds neither checkers' environment, so a write declaring no package used no registry. It prints the first write's
# seconds in each language, which lay the backend's packages, and the state dir's size after. Where it does
# not: each write is 500 `checker` with the probe's sentence, the sandbox gate's (P2). Under Windows' process container,
# which runs no Bun plugin (#56), the TypeScript rows hold the refusal: `taji plugin check` does not start the plugin and
# says why, each TypeScript write is 409 `manifest` with the sentence and stores nothing, and tsc and Biome refuse a
# pane's `ui/plugin.tsx`, the one TypeScript a write there checks. The kernel is stopped by its PID.
# A CI job names the leg its runner must take, so a sandbox that stops admitting cannot pass on the refusal:
# `WRITTEN_GATE_SANDBOX=required` fails the refusal leg, `refused` the writing one; unset, either passes.
#   bash engine/crates/taji/scripts/written_gate.sh <staged dir or Taji.app>
# Exit code = FAIL count.
ROOT=$(cd "$(dirname "$0")/../../../.." && { pwd -W 2>/dev/null || pwd; })
source "$ROOT/engine/crates/taji/scripts/boot.sh"
[ -d "${1:-}" ] || { echo "usage: written_gate.sh <staged dir or Taji.app>" >&2; exit 1; }
case ${WRITTEN_GATE_SANDBOX:-} in
  "" | required | refused) ;;
  *) echo "WRITTEN_GATE_SANDBOX is required or refused, not $WRITTEN_GATE_SANDBOX" >&2; exit 1 ;;
esac
PACKAGE=$(cd "$1" && pwd)
case $PACKAGE in
  *.app) BIN=$PACKAGE/Contents/Resources/bin ;;
  *) BIN=$PACKAGE/bin ;;
esac
# The checkers' environments, named by their locks' sha256 as the kernel names them.
sha256() { if command -v sha256sum > /dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1; }
CHECKER_ENVS="python/envs/$(sha256 "$ROOT/substrate/taji-python/checkers.lock") bun/envs/$(sha256 "$ROOT/engine/crates/taji-host/checkers/bun.lock")"
EXE=""; [ -e "$BIN/taji.exe" ] && EXE=.exe
PY=$ROOT/.python/python  # on Windows too: python.exe beside it lacks the env that holds pyarrow
[ -x "$PY" ] || { echo "no $PY: make setup" >&2; exit 1; }

FAILED=0
N=0
check() { # <ok?> <what>
  N=$((N + 1))
  if [ "$1" = 0 ]; then printf '%2d PASS  %s\n' "$N" "$2"
  else printf '%2d FAIL  %s\n' "$N" "$2"; FAILED=$((FAILED + 1)); fi
}
verdict() { echo; echo "VERDICT: $([ "$FAILED" = 0 ] && echo PASS || echo "FAIL ($FAILED)")"; exit "$FAILED"; }

R=$(mktemp -d "${TMPDIR:-/tmp}/written_gate.XXXXXX")
PID=""
stop() {
  if [ -n "$PID" ]; then
    kill "$PID" 2> /dev/null
    local until=$((SECONDS + 60))
    while kill -0 "$PID" 2> /dev/null && [ "$SECONDS" -lt "$until" ]; do sleep 0.2; done
  fi
  rm -rf "$R"
}
trap stop EXIT

packaged_path "$R/path"

for f in "bun$EXE" "uv$EXE" taji-process.js taji-process.d.ts; do
  [ -f "$BIN/$f" ]; check $? "bin/$f lies beside the kernel"
done
for env in $CHECKER_ENVS; do
  [ -d "$BIN/../$env" ]; check $? "$env lies in the package"
done
for t in $PACKAGED_TOOLS; do
  ! (PATH=$KPATH; command -v "$t" > /dev/null); check $? "no $t on the kernel's PATH"
done

mkdir -p "$R/plugins/gateprobe" "$R/state" "$R/store" "$R/home" "$R/user"
cat > "$R/plugins/gateprobe/taji-plugin.toml" << 'TOML'
id = "gateprobe"
name = "Gate probe"
version = "0.1.0"
taji = ">=0.4, <0.5"

[process]
run = ["main.py"]
python = {}

[grants.net]
hosts = ["example.com"]
TOML
printf 'import taji\n\ntaji.plugin().run()\n' > "$R/plugins/gateprobe/main.py"
cp "$ROOT/engine/crates/taji/src/plugin_dev/keyless.json" "$R/state/settings.json"
taji_boot "$R/state" "$R/boot.log" env -u TAJI_PYTHON PATH="$KPATH" HOME="$R/user" USERPROFILE="$R/user" \
  XDG_CONFIG_HOME="$R/user/.config" APPDATA="$R/user/AppData/Roaming" \
  TAJI_STORE_DIR="$R/store" TAJI_HOME="$R/home" TAJI_PLUGINS="$R/plugins" TAJI_NO_UPDATE_CHECK=1 TAJI_NO_REPORT=1 \
  "$BIN/taji$EXE"
check $? "the kernel boots headless"
[ -n "$PID" ] || verdict

"$PY" - "$ROOT" "$PORT" "$R/state/wire-token" "$N" "$R" "$BIN/taji$EXE" "$KPATH" "$CHECKER_ENVS" << 'PY'
import glob, json, os, re, subprocess, sys, time, urllib.error, urllib.request
root, port, token_file, n, scratch, kernel, kpath, checker_envs = sys.argv[1:]
sys.path.insert(0, f"{root}/engine/crates/taji/scripts")
import wirearrow
token = open(token_file).read().strip()
said = {"n": int(n), "failed": 0}

def check(ok, what):
    said["n"] += 1
    print(f"{said['n']:2d} {'PASS' if ok else 'FAIL'}  {what}", flush=True)
    said["failed"] += 0 if ok else 1

def ask(method, path, body=None):
    data = None if body is None else json.dumps(body).encode()
    req = urllib.request.Request(f"http://127.0.0.1:{port}{path}", data=data, method=method,
                                 headers={"x-taji-token": token, "content-type": "application/json"})
    try:
        with urllib.request.urlopen(req, timeout=900) as r:
            return r.status, r.headers.get("content-type"), r.read()
    except urllib.error.HTTPError as e:
        return e.code, e.headers.get("content-type"), e.read()

def manifest(id, script, runtime):
    return f'''id = "{id}"
name = "Gate"
version = "0.1.0"
taji = ">=0.4, <0.5"

[process]
run = ["{script}"]

{runtime}

[grants]
reads = ["bars"]

[[sources]]
id = "{id}"
reads = [{{ class = "equity", product = "{id}.average", span = "history" }}]

[[products]]
name = "average"
description = "The running mean of ten closes."
shape = "values"
needs = [{{ product = "bars", span = "history" }}]
columns = [{{ name = "ts_utc", type = "int" }}, {{ name = "average", type = "float" }}]
'''

def python(id, script, packages=""):
    return [{"path": "main.py", "text": script},
            {"path": "taji-plugin.toml", "text": manifest(id, "main.py", f"[process.python]\n{packages}")}]

def typescript(id, script, dependencies=None):
    files = [{"path": "main.ts", "text": script},
             {"path": "taji-plugin.toml", "text": manifest(id, "main.ts", "[process.bun]")}]
    if dependencies:
        files.append({"path": "package.json", "text": json.dumps({"dependencies": dependencies})})
    return files

# The stream's rows and the read's are one fixed set, so the check's `read` meets live at each instant.
GATEPY = '''import numpy as np

import taji

p = taji.plugin()
START = 1_700_000_000
CLOSES = np.arange(10.0, 20.0)


def rows():
    means = np.cumsum(CLOSES) / np.arange(1, len(CLOSES) + 1)
    return [{"ts_utc": START + 60 * k, "average": float(m)} for k, m in enumerate(means)]


@p.read("gatepy.average")
def read(ask):
    return rows()


@p.stream
async def stream(sub):
    p.push(sub["sub"], rows())
    p.end(sub["sub"], 503, "the fixtures are played")


p.run()
'''

GATETS = '''import { plugin } from "@taji/process";
import { mean } from "simple-statistics";

const p = plugin();
const START = 1_700_000_000;
const CLOSES = [10, 11, 12, 13, 14, 15, 16, 17, 18, 19];
const rows = () => CLOSES.map((_, k) => ({ ts_utc: START + 60 * k, average: mean(CLOSES.slice(0, k + 1)) }));

p.read("gatets.average", async () => rows());
p.stream(async (sub) => {
  p.push(sub.sub, rows());
  p.end(sub.sub, 503, "the fixtures are played");
});
p.run();
'''

# A child's stdout as the row: the confined process starts a program, as a package's own code may.
GATEPYCHILD = '''import subprocess
import sys

import taji

p = taji.plugin()
START = 1_700_000_000


def rows():
    out = subprocess.run([sys.executable, "-c", "print(41+1)"], capture_output=True, text=True, check=True).stdout
    return [{"ts_utc": START, "average": float(out)}]


@p.read("gatepychild.average")
def read(ask):
    return rows()


@p.stream
async def stream(sub):
    p.push(sub["sub"], rows())
    p.end(sub["sub"], 503, "the fixtures are played")


p.run()
'''

# `Bun` and `process` are no declarations a written plugin is given; a package's JavaScript reaches them so.
GATETSCHILD = '''import { plugin } from "@taji/process";

// The checker types neither `Bun` nor `process`; a package's own JavaScript reaches them untyped.
const { Bun: bun, process: proc } = globalThis as unknown as {
  Bun: { spawnSync(argv: string[]): { stdout: Uint8Array } };
  process: { execPath: string };
};
const p = plugin();
const START = 1_700_000_000;
const rows = () => {
  const out = bun.spawnSync([proc.execPath, "-e", "console.log(41+1)"]).stdout;
  return [{ ts_utc: START, average: Number(new TextDecoder().decode(out)) }];
};

p.read("gatetschild.average", async () => rows());
p.stream(async (sub) => {
  p.push(sub.sub, rows());
  p.end(sub.sub, 503, "the fixtures are played");
});
p.run();
'''

def write(id, files):
    code, _, raw = ask("POST", f"/verb/plugins/{id}/write", {"base": None, "files": files, "note": "written_gate"})
    try:
        return code, json.loads(raw)
    except ValueError:
        return code, {"raw": raw[:300].decode(errors="replace")}

good = [("Python", "gatepy", python("gatepy", GATEPY, 'packages = ["numpy"]\n'), "requirements.lock"),
        ("TypeScript", "gatets", typescript("gatets", GATETS, {"simple-statistics": "8.0.0"}), "bun.lock")]

plugins = json.loads(ask("GET", "/read/plugins")[2])
probe = next((p for p in plugins if p["id"] == "gateprobe"), None)
check(probe is not None, f"gateprobe is listed: {[p['id'] for p in plugins]}")
probe = probe or {}
shut = probe.get("reason") or ""
refused = not probe.get("enabled") and "no sandbox: " in shut
want = os.environ.get("WRITTEN_GATE_SANDBOX", "")
if want:
    check(refused == (want == "refused"), f"this runner's sandbox is {want} (WRITTEN_GATE_SANDBOX): {probe}")
if refused:
    print(f"   this host's sandbox admits no process behind a proxy: {shut}")
    for language, id, files, _ in good:
        code, body = write(id, files)
        check((code, body.get("error"), body.get("reason")) == (500, "checker", shut),
              f"{language} write refused with the sandbox gate's sentence: {code} {body}")
    sys.exit(said["failed"])
check(probe.get("enabled") and probe.get("sandbox"), f"gateprobe runs in the sandbox: {probe}")
# Windows' process container runs no Bun plugin (#56): there each TypeScript backend's refusal is the row.
no_bun = probe.get("sandbox") == "processcontainer"
NO_TS = ("[process.bun]: Windows' process isolation runs no TypeScript backend (oven-sh/bun#48581), "
         "so write it on Python: `run = [\"main.py\"]` and `[process.python]`")

def unhosted(id, files):
    code, body = write(id, files)
    check((code, body.get("error"), body.get("reason")) == (409, "manifest", NO_TS),
          f"TypeScript write of {id} refused with the container's sentence: {code} {body}")
    code, _, _ = ask("GET", f"/read/plugins/{id}/versions")
    check(code == 404, f"{id} stored nothing: versions {code}")

# A TypeScript plugin with no packages, on the package's Bun and taji-process.js: its log is kept, where a write's is not.
dev = os.path.join(scratch, "gatetsdev")
os.makedirs(dev)
with open(os.path.join(dev, "taji-plugin.toml"), "w") as f:
    f.write('id = "gatetsdev"\nname = "Gate"\nversion = "0.1.0"\ntaji = ">=0.4, <0.5"\n\n'
            '[process]\nrun = ["main.ts"]\n\n[process.bun]\n')
with open(os.path.join(dev, "main.ts"), "w") as f:
    f.write('import { plugin } from "@taji/process";\n\nplugin().run();\n')
user = os.path.join(scratch, "user")
env = {k: v for k, v in os.environ.items() if k != "TAJI_PYTHON"}
env.update(PATH=kpath, HOME=user, USERPROFILE=user, XDG_CONFIG_HOME=f"{user}/.config",
           APPDATA=f"{user}/AppData/Roaming",
           TAJI_STATE_DIR=os.path.join(scratch, "devstate"), TAJI_STORE_DIR=os.path.join(scratch, "store"),
           TAJI_HOME=os.path.join(scratch, "home"), TAJI_NO_UPDATE_CHECK="1", TAJI_NO_REPORT="1")
ran = subprocess.run([kernel, "plugin", "check", "."], cwd=dev, env=env, capture_output=True, text=True, timeout=300)
steps = [l for l in ran.stdout.splitlines() if l.split(" ", 1)[0] in ("PASS", "FAIL", "SKIP")]
hello = any(l.startswith("PASS hello") for l in steps)
logs = "" if hello else "".join(f"\n--- {at}\n" + open(at, errors="replace").read()[-4000:]
                                for at in glob.glob(os.path.join(dev, "target", "check", "**", "log"), recursive=True))
if no_bun:
    check(any(l.startswith("FAIL hello: not started: ") and "runs no Bun" in l for l in steps),
          f"taji plugin check starts no TypeScript plugin under the container, and says why: {steps or ran.stderr[-2000:]}")
else:
    check(hello, f"taji plugin check starts a TypeScript plugin under the sandbox: {steps or ran.stderr[-2000:]}{logs}")

START = 1_700_000_000

def served(id):
    """`get/<id>.average`'s rows as (ts_utc, average, version), polled under a hang guard alone: the seat starts its process."""
    deadline = time.monotonic() + 60
    while True:
        code, ct, raw = ask("GET", f"/get/{id}.average?symbols=equity:SPY&from={START}&to={START + 600}")
        table = wirearrow.body(ct, raw) if code == 200 else None
        if isinstance(table, wirearrow.Arrow) or time.monotonic() > deadline:
            break
        time.sleep(0.5)
    rows = table.rows if isinstance(table, wirearrow.Arrow) else []
    return code, [(r["ts_utc"], r["average"], r["version"]) for r in rows], raw

for language, id, files, lock in good:
    if no_bun and language == "TypeScript":
        unhosted(id, files)
        continue
    t0 = time.monotonic()
    code, body = write(id, files)
    seconds = time.monotonic() - t0
    steps = [f"{l['step']} {l['state']}" for l in (body.get("report") or {}).get("lines", [])]
    answer = {k: body.get(k) for k in ("name", "version", "seated", "hosts", "added")}
    check(code == 200 and answer == {"name": f"{id}@1", "version": 1, "seated": 1, "hosts": [], "added": []},
          f"{language} write of {id}: {code} {answer if code == 200 else body}; {steps}")
    print(f"   {language}'s first write, laying {id}'s packages: {seconds:.1f} s")
    code, _, raw = ask("GET", f"/read/plugins/{id}/1/files")
    held = json.loads(raw) if code == 200 else {}
    check((held.get("lock") or {}).get("path") == lock, f"{id}/1/files carries its {lock}: {code}")
    code, got, raw = served(id)
    want = [(START + 60 * k, 10 + k / 2, "1") for k in range(10)]
    check(got == want, f"get/{id}.average serves the package's rows: {code} {got[:3] or raw[:200]}")

for language, id, files in [("Python", "gatepychild", python("gatepychild", GATEPYCHILD)),
                            ("TypeScript", "gatetschild", typescript("gatetschild", GATETSCHILD))]:
    if no_bun and language == "TypeScript":
        unhosted(id, files)
        continue
    code, body = write(id, files)
    answer = {k: body.get(k) for k in ("name", "version", "seated")}
    check(code == 200 and answer == {"name": f"{id}@1", "version": 1, "seated": 1},
          f"{language} write of {id}, whose read starts a child: {code} {answer if code == 200 else body}")
    code, got, raw = served(id)
    check(got == [(START, 42.0, "1")], f"get/{id}.average serves its child's 42: {code} {got or raw[:200]}")

# A pane-only plugin: no process, so no packages; its frame document names the entry module the kernel transformed.
def pane(id, after=""):
    """A pane-only plugin's files, `after` ending its entry."""
    return [{"path": "taji-plugin.toml", "text": f"""id = "{id}"
name = "Gate pane"
version = "0.1.0"
taji = ">=0.4, <0.5"

[[ui.panes]]
kind = "{id}.board"
label = "Board"
"""}, {"path": "ui/plugin.tsx", "text": f"""import {{ definePlugin, type PaneProps }} from "@taji/plugin";

function Board(p: PaneProps) {{
  return <p>{{p.place}}</p>;
}}

export default definePlugin({{ id: "{id}", panes: [{{ kind: "{id}.board", label: "Board", Body: Board }}] }});
{after}"""}]

code, body = write("gatepane", pane("gatepane"))
answer = {k: body.get(k) for k in ("name", "version", "seated")}
check(code == 200 and answer == {"name": "gatepane@1", "version": 1, "seated": 1},
      f"pane write of gatepane: {code} {answer if code == 200 else body}")
code, _, raw = ask("GET", "/plugin/gatepane/frame")
module = re.search(rb'data-module="([^"]+)"', raw)
code, ct, raw = ask("GET", module.group(1).decode()) if module else (0, None, b"no data-module in the frame document")
check(code == 200 and (ct or "").startswith("text/javascript"), f"gatepane's entry module is served: {code} {ct} {raw[:120]}")

# Each checker's finding, at its file and line. No packages: no registry.
failing = [
    ("ruff", "gateruff", python("gateruff", "import os\nimport taji\n\ntaji.plugin().run()\n"), ("main.py", 1, "F401")),
    ("ty", "gatety", python("gatety", "import taji\n\nx = 1 + \"a\"\nprint(x)\ntaji.plugin().run()\n"),
     ("main.py", 3, "unsupported-operator")),
    ("tsc", "gatetsc", typescript("gatetsc", "const n: number = \"a\";\n\nconsole.log(n);\n"), ("main.ts", 1, "TS2322")),
    ("Biome", "gatebiome", typescript("gatebiome", "let a = 1;\na = a;\nconsole.log(a);\n"),
     ("main.ts", 2, "lint/correctness/noSelfAssign")),
]
if no_bun:
    # No TypeScript backend is written there, so tsc and Biome are shown on a pane's entry, after its seven lines.
    failing[2:] = [
        ("tsc", "gatetsc", pane("gatetsc", "const n: number = \"a\";\nconsole.log(n);\n"), ("ui/plugin.tsx", 8, "TS2322")),
        ("Biome", "gatebiome", pane("gatebiome", "let a = 1;\na = a;\nconsole.log(a);\n"),
         ("ui/plugin.tsx", 9, "lint/correctness/noSelfAssign")),
    ]
for checker, id, files, (file, line, rule) in failing:
    code, body = write(id, files)
    found = (body.get("report") or {}).get("diagnostics", [])
    lines = [f"{d['file']}:{d['line']}:{d['column']} {d['rule']}: {d['message']}" for d in found]
    hit = any((d["file"], d["line"], d["rule"]) == (file, line, rule) for d in found)
    check(code == 422 and body.get("error") == "check" and hit,
          f"{checker} refuses {id} at {file}:{line} {rule}: {code} {lines or body}")
    code, _, raw = ask("GET", f"/read/plugins/{id}/versions")
    check(code == 404, f"{id} stored nothing: versions {code}")
for env in checker_envs.split():
    check(not os.path.exists(os.path.join(scratch, "state", env)), f"the state dir holds no {env}: the package's checkers ran")
sys.exit(said["failed"])
PY
rc=$?
FAILED=$((FAILED + rc))
echo "   the state dir after: $(du -sk "$R/state" | cut -f1) KiB"
verdict
