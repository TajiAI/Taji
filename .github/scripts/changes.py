"""Which of ci.yml's suites a pull request's changed files need, after Zed's run_tests.yml.

Reads changed paths on stdin, one per line; prints `key=value` lines for $GITHUB_OUTPUT:
  rust       the root workspace's tests run
  filter     a nextest filterset of what the change can break; empty runs every test
  scope      cargo's package arguments: `--workspace`, or with a filter `-p` for each package it names and every
             member depending on them, so a narrowed pull request builds those alone
  shards     test-linux's matrix: each entry the crates one job builds (`crates` its name, `scope` cargo's package arguments) and the
             slice of their tests it runs (`slice` of `of`); a narrowed pull request leaves out the entries it builds nothing of
  substrate  substrate/'s own workspace runs
  ts         the TypeScript tests, type-check and lint run
  gates      the kernel-booting gates run: every test runs, or a gate script, a plugin's Python, or the sidecars example changed
  docs       the docs site builds and tests
  workspaces the separate Cargo workspaces under WORKSPACES run
  code       clippy and the doc tests run: a changed path ends `.rs`, `.toml` or `.lock`, or every test runs
  sidecar    the Tailscale sidecar's Go job runs: a path under plugins/tailscale/sidecar/, or every test runs
A path no rule names runs everything: an unknown path costs time, never a miss. A push to main reads no paths: ci.yml runs everything.
A script under engine/crates/taji/scripts/ that an always-on job tests (SCRIPTS_TESTED_ELSEWHERE) selects the docs tests alone,
and python.sh, which lays `.python` for every Python test, runs everything. The `.github` templates run nothing.
"""

import fnmatch
import glob
import json
import os
import re
import sys
import tomllib

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

# Both suites in full.
EVERYTHING = (".github/workflows/*", ".github/scripts/*", ".mise.toml", "Makefile", "Cargo.toml", "Cargo.lock", "rust-toolchain.toml", ".cargo/*", ".config/*")
# Read by neither suite: docs-site/ is the docs job's.
NEITHER = ("docs-site/*", "LICENSE*", ".gitignore", ".gitattributes")
# Tested by no suite and read by neither, the docs site included (`allowed_signers` is tag_test.sh's, in the always-on `workflows`).
INERT = (".github/pull_request_template.md", ".github/dependabot.yml", ".github/allowed_signers", ".github/ISSUE_TEMPLATE/*")
# The README's images, which taji-docs's tests/docs.rs checks resolve: no page, no TypeScript, not the docs site's.
README_ART = (".github/readme/*", ".github/hero.gif", ".github/social.png")
# Read by taji-docs's tests/docs.rs: every page, link and plugin page.
DOCS = ("docs/*", "*.md", "llms.txt")
# Nothing TypeScript reads these.
RUST_ONLY = DOCS + README_ART + ("engine/*", "substrate/*", "packages/taji-rs/*", "packages/taji-py/*", "*.rs", "supply-chain/*", "deny.toml", "about.toml")
# Where taji-docs's tests/docs.rs looks for `TAJI_*` variables (ENV_ROOTS) and the schemas it reads.
DOCS_TEST = DOCS + README_ART + ("engine/*", "window/*", "agent/src/*", "substrate/*", "plugins/*", "schema/taji.json", "schema/wire.json")
# What taji's lib test `the_wire_fixture_is_the_kernels` writes and holds (src/wire/fixture.rs).
FIXTURE = ("docs/reference/coverage/*", "schema/wire.json", "packages/wire/wire.ts", "engine/crates/taji/tests/fixtures/wire/*")
# taji-docs's tests/legacy_words.rs scans docs/, window/ and scripts/ for retired words; it runs wherever the docs test does.
DOCS_TESTS = "binary_id(taji-docs::docs) | binary_id(taji-docs::legacy_words)"
DOCS_CRATE = "taji-docs"
# taji-bun's checkout test greps every Rust source for `env!("CARGO_MANIFEST_DIR")`: any `.rs` change runs it.
SOURCE_SCAN = "binary_id(taji-bun::checkout)"
FIXTURE_TEST = "(binary_id(taji) & test(=wire::fixture::the_wire_fixture_is_the_kernels))"
# Members reading a path outside their own directory, which no Cargo edge records; `included` finds those their sources include.
READERS = (
    # taji's build.rs and wire/app.rs embed ui/dist, built from ui/ and what it imports: the kit, the plugin SDK, the wire
    # types and every plugins/*/ui/plugin.tsx (ui/plugins.vite.ts).
    (("ui/*", "packages/kit/*", "packages/plugin/*", "packages/wire/*", "plugins/*/ui/*"), "taji"),
    # taji's agent.rs and kernel.rs tests read agent/src and agent/skills; taji-open's tests/headless/mcp.rs runs the bridge.
    (("agent/*",), "taji"),
)
SCRIPTS = "engine/crates/taji/scripts/"
# Run by an always-on job (`workflows`, `licences`), and read by no Rust code (a test checks): they select the docs tests alone.
SCRIPTS_TESTED_ELSEWHERE = tuple(SCRIPTS + name for name in (
    "tag.sh", "tag_test.sh", "docs_capture_test.sh", "release_test.py", "deb_files.py", "package.sh", "electron_pin.sh", "notices.py", "notices_test.py", "notices/*", "stage_check_test.py",
))
# Lays `.python`, which every Python test needs.
PYTHON_SH = SCRIPTS + "python.sh"
# The tools each release left (src/made.rs).
MADE = "engine/crates/taji/tests/fixtures/made/"
# RUST_ONLY's that a TypeScript test reads, so `bun test --changed` misses them: `window/test/packaging.test.ts` reads
# stage.sh and package.sh; `agent/src/mcp/skill.test.ts` the skill and the SDK sources its references are held to;
# `eject.test.ts`, `entries.test.ts` and `kit.runtime.test.tsx` the pane each release left; boundaries.test.ts every `.sh`,
# and the docs' `.py`, for the clock; and `make test` runs bundle.test.ts, in no package `--changed` reaches.
# changes_test.py finds a path missing here.
TS_READS = (
    "*.sh", SCRIPTS + "bundle.ts", SCRIPTS + "*.test.ts", "agent/skills/*", "substrate/taji-sdk/src/*", "packages/taji-py/src/taji/__init__.py",
    "packages/taji-py/src/taji/net.py", "engine/crates/taji/tests/fixtures/*", "engine/crates/taji/src/agent_tools.json",
    "engine/crates/taji/src/wire/mod.rs", "engine/crates/taji-pane-layout/src/settings.rs", "engine/crates/taji-script/build.rs",
    "engine/crates/taji/src/resources.rs", "substrate/taji-python/requirements.lock", "docs/plugins/window.md", "docs/guide/app.md",
    "docs/reference/compatibility.md", "docs/*.py", "ui/mock/app/site/zones.rs",
)
# The sidecars example: its own workspace, which sidecar_gate.sh builds and boots.
SIDECARS_EXAMPLE = "docs/plugins/examples/sidecars/sidecars/*"
# The strategy example: its own workspace, a copy of which each of STRATEGY_TESTS builds, installs and arms.
STRATEGY_EXAMPLE = "docs/plugins/examples/strategy/strategy/*"
STRATEGY_TESTS = "(binary_id(taji-open::heavy_headless) & test(/^strategies::/))"
# What python_gate.sh, desk_gate.sh, register_gate.sh and sidecar_gate.sh run beyond a plugin's Python and the scripts' own `.py`.
GATES = tuple(SCRIPTS + name for name in ("boot.sh", "python_gate.sh", "desk_gate.sh", "register_gate.sh", "sidecar_gate.sh")) + (
    "plugins/*/scripts/python_gate.sh", "engine/crates/taji/src/plugin_dev/replay.py", "engine/crates/taji/src/plugin_dev/replay_test.py",
    "agent/src/register.ts", "agent/src/mcp/*", "agent/skills/*", "packages/taji-py/now_test.py", SIDECARS_EXAMPLE, MADE + "*/python/*",
)
# Their own Cargo workspaces and lockfiles, which no root run reaches: the `workspaces` job's (ci.yml lists the same).
WORKSPACES = ("packages/taji-rs/*", "plugins/taji-gex/*", "plugins/taji-darkpool/*", "plugins/taji-orderflow/*", SIDECARS_EXAMPLE, STRATEGY_EXAMPLE)
# Read by a workspace's tests: taji-rs's hub test holds each row to its columns.
WORKSPACES_READ = ("schema/wire.json",)
# No job builds every member: compiling them all took one longer than their tests. Each name here is a job's crates and the
# slices of their tests, one when a change reaches none of them; every other member is `rest`'s.
SHARDS = {"kernel": (("taji",), 2), "app": (("taji-host", "taji-open", "taji-script"), 2)}
# What docs-site/ reads beside itself (lib/pages.ts, lib/home.ts, lib/recipes.ts).
DOCS_SITE = ("docs-site/*", "docs/*", "*.md", "llms.txt", "schema/*", "ui/src/art/*", "packages/kit/tokens.css")
# Known to be read by none of the docs site: a path outside every list runs it too.
NOT_DOCS_SITE = README_ART + INERT + ("engine/*", "substrate/*", "window/*", "agent/*", "ui/*", "packages/*", "supply-chain/*", "deny.toml", "about.toml")


def shards(packages=None, reached=()):
    """test-linux's matrix for `packages`, or for every member; `reached` are those a change touched or that depend on one."""
    out = []
    for name, (crates, slices) in SHARDS.items():
        held = [crate for crate in crates if packages is None or crate in packages]
        if held:
            of = slices if packages is None or set(held) & set(reached) else 1
            out += [{"crates": name, "scope": " ".join(f"-p {crate}" for crate in held), "slice": n + 1, "of": of} for n in range(of)]
    own = sorted(crate for crates, _ in SHARDS.values() for crate in crates)
    rest = ["--workspace"] + [f"--exclude {crate}" for crate in own] if packages is None else [f"-p {crate}" for crate in sorted(set(packages) - set(own))]
    if rest:
        out.append({"crates": "rest", "scope": " ".join(rest), "slice": 1, "of": 1})
    return json.dumps(out)


EVERY_SHARD = shards()
EVERYTHING_RESULT = {"rust": True, "filter": "", "scope": "--workspace", "shards": EVERY_SHARD, "substrate": True, "ts": True, "docs": True, "gates": True, "workspaces": True, "code": True, "sidecar": True}


def matches(path, patterns):
    return any(fnmatch.fnmatch(path, p) for p in patterns)


def runs_gates(path):
    if path.startswith(SCRIPTS):
        return matches(path, GATES) or (path.endswith(".py") and not matches(path, SCRIPTS_TESTED_ELSEWHERE))
    if path.startswith("plugins/") and path.endswith(".py"):
        return True
    return matches(path, GATES) and not path.endswith(".test.ts")


def members(root=ROOT):
    """Each root workspace member's directory, with a trailing slash, mapped to its package name."""
    with open(os.path.join(root, "Cargo.toml"), "rb") as f:
        workspace = tomllib.load(f)["workspace"]
    out = {}
    for pattern in workspace["members"]:
        for directory in glob.glob(pattern, root_dir=root):
            manifest = os.path.join(root, directory, "Cargo.toml")
            if os.path.exists(manifest):
                with open(manifest, "rb") as f:
                    out[directory.rstrip("/") + "/"] = tomllib.load(f)["package"]["name"]
    return out


def dependents(root=ROOT):
    """Each root workspace member's package name mapped to the members depending on it directly, by any table or target."""
    with open(os.path.join(root, "Cargo.toml"), "rb") as f:
        shared = tomllib.load(f)["workspace"].get("dependencies", {})
    names = members(root)
    out = {name: set() for name in names.values()}
    for directory, name in names.items():
        with open(os.path.join(root, directory, "Cargo.toml"), "rb") as f:
            manifest = tomllib.load(f)
        tables = [manifest] + list(manifest.get("target", {}).values())
        for table in tables:
            for kind in ("dependencies", "dev-dependencies", "build-dependencies"):
                for key, dep in table.get(kind, {}).items():
                    if not isinstance(dep, dict):
                        continue
                    if dep.get("workspace"):
                        dep, base = shared.get(key, {}), root
                    else:
                        base = os.path.join(root, directory)
                    if isinstance(dep, dict) and "path" in dep:
                        target = os.path.relpath(os.path.normpath(os.path.join(base, dep["path"])), root) + "/"
                        if target in names:
                            out[names[target]].add(name)
    return out


def included(packages, root=ROOT):
    """Each path outside a member's directory that its sources `include_str!` or `include_bytes!`, mapped to those members' names."""
    out = {}
    for directory, name in packages.items():
        for source in glob.glob(os.path.join(root, directory, "**", "*.rs"), recursive=True):
            with open(source, encoding="utf-8") as f:
                for path in re.findall(r'include_(?:str|bytes)!\(\s*"(\.\./[^"]+)"', f.read()):
                    path = os.path.relpath(os.path.join(os.path.dirname(source), path), root)
                    if not path.startswith(directory):
                        out.setdefault(path, set()).add(name)
    return out


def closure(names, graph):
    seen, todo = set(), list(names)
    while todo:
        name = todo.pop()
        if name not in seen:
            seen.add(name)
            todo.extend(graph.get(name, ()))
    return seen


def suites(paths, packages, graph, includes):
    rust = ts = substrate = full = docs = gates = workspaces = code = sidecar = False
    tests, owners, alone = set(), set(), set()
    for path in paths:
        if matches(path, EVERYTHING) or path == PYTHON_SH:
            return dict(EVERYTHING_RESULT)
        if matches(path, INERT):
            continue
        code = code or path.endswith((".rs", ".toml", ".lock"))
        sidecar = sidecar or path.startswith("plugins/tailscale/sidecar/")
        gates = gates or runs_gates(path)
        workspaces = workspaces or matches(path, WORKSPACES_READ)
        # A plugin's code is not the docs site's; its manifest and pages are.
        if matches(path, DOCS_SITE) or not (matches(path, NOT_DOCS_SITE) or (path.startswith("plugins/") and path.endswith(".rs"))):
            docs = True
        if matches(path, NEITHER):
            continue
        ts = ts or not matches(path, RUST_ONLY) or matches(path, TS_READS)
        rust = True
        readers = {name for patterns, name in READERS if matches(path, patterns)} | includes.get(path, set())
        tests.update(f"rdeps({name})" for name in readers)
        owners |= readers
        if matches(path, DOCS_TEST):
            tests.add(DOCS_TESTS)
            alone.add(DOCS_CRATE)
        if path.endswith(".rs"):
            tests.add(SOURCE_SCAN)
            alone.add("taji-bun")
        if matches(path, SCRIPTS_TESTED_ELSEWHERE):
            continue
        if matches(path, FIXTURE):
            tests.add(FIXTURE_TEST)
            alone.add("taji")
        if path.startswith("substrate/"):
            # Its crates are the root workspace's path dependencies too.
            substrate = full = True
            continue
        if matches(path, WORKSPACES):
            workspaces = True
            # taji-host builds taji-sdk as a path dependency outside the workspace, which `dependents` does not follow.
            full = full or path.startswith("packages/taji-rs/")
            if matches(path, (STRATEGY_EXAMPLE,)):
                tests.add(STRATEGY_TESTS)
                alone.add("taji-open")
            continue
        owner = max((d for d in packages if path.startswith(d)), key=len, default=None)
        if owner is not None:
            tests.add(f"rdeps({packages[owner]})")
            owners.add(packages[owner])
        if not (readers or owner or matches(path, DOCS + README_ART + FIXTURE + ("window/*",))):
            full = True
    narrowed = not full and bool(tests)
    packages_run = alone | closure(owners, graph)
    return {
        "rust": rust,
        "filter": " | ".join(sorted(tests)) if narrowed else "",
        "scope": " ".join(f"-p {name}" for name in sorted(packages_run)) if narrowed else "--workspace",
        "shards": shards(packages_run, closure(owners, graph)) if narrowed else EVERY_SHARD,
        "substrate": substrate,
        "ts": ts,
        "docs": docs,
        "gates": gates or (rust and not narrowed),
        "workspaces": workspaces,
        "code": code,
        "sidecar": sidecar,
    }


if __name__ == "__main__":
    result = suites([line.strip() for line in sys.stdin if line.strip()], members(), dependents(), included(members()))
    for key, value in result.items():
        print(f"{key}={str(value).lower() if isinstance(value, bool) else value}")
