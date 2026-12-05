"""Which of ci.yml's suites a pull request's changed files need, after Zed's run_tests.yml.

Reads changed paths on stdin, one per line; prints `key=value` lines for $GITHUB_OUTPUT:
  rust       the root workspace's tests run
  filter     a nextest filterset of what the change can break; empty runs every test
  scope      cargo's package arguments: `--workspace`, or with a filter `-p` for each package it names and every
             member depending on them, so a narrowed pull request builds those alone
  shards     test-linux's matrix: four shards, or one for a narrowed pull request whose tests leave out taji's (most of the suite)
  substrate  substrate/'s own workspace runs
  ts         the TypeScript tests, type-check and lint run
  ts_full    every TypeScript test runs; false narrows them to those importing a changed `.ts`/`.tsx` (`bun test --changed`)
  gates      the kernel-booting gates run: every test runs, or a gate script or a plugin's Python changed
  docs       the docs site builds and tests
  workspaces the separate Cargo workspaces under WORKSPACES run
A path no rule names runs everything: an unknown path costs time, never a miss. A push to main runs it all.
"""

import fnmatch
import glob
import os
import sys
import tomllib

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

# Both suites in full.
EVERYTHING = (".github/workflows/*", ".github/scripts/*", ".mise.toml", "Makefile", "Cargo.toml", "Cargo.lock", "rust-toolchain.toml", ".cargo/*", ".config/*")
# Read by neither suite: docs-site/ is the docs job's.
NEITHER = ("docs-site/*", ".github/ISSUE_TEMPLATE/*", "LICENSE*", ".gitignore", ".gitattributes")
# Read by taji's tests/docs.rs: every page, link and plugin page.
DOCS = ("docs/*", "*.md", "llms.txt")
# Nothing TypeScript reads these.
RUST_ONLY = DOCS + ("engine/*", "substrate/*", "packages/taji-rs/*", "packages/taji-py/*", "*.rs", "supply-chain/*", "deny.toml", "about.toml")
# Where taji's tests/docs.rs looks for `TAJI_*` variables (ENV_ROOTS) and the schemas it reads.
DOCS_TEST = DOCS + ("engine/*", "window/*", "agent/src/*", "substrate/*", "plugins/*", "schema/taji.json", "schema/wire.json")
# What taji's lib test `the_wire_fixture_is_the_kernels` writes and holds (src/wire/fixture.rs).
FIXTURE = ("docs/reference/coverage/*", "schema/wire.json", "packages/wire/wire.ts", "engine/crates/taji/tests/fixtures/wire/*")
FIXTURE_TEST = "(binary_id(taji) & test(=wire::fixture::the_wire_fixture_is_the_kernels))"
# Members reading a path outside their own directory, which no Cargo edge records.
READERS = (
    # taji's build.rs and wire/app.rs embed ui/dist, built from ui/ and what it imports: the kit, the plugin SDK, the wire
    # types and every plugins/*/ui/plugin.tsx (ui/plugins.vite.ts).
    (("ui/*", "packages/kit/*", "packages/plugin/*", "packages/wire/*", "plugins/*/ui/*"), "taji"),
    # taji's agent.rs and kernel.rs tests read agent/src and agent/skills; taji-open's tests/headless/mcp.rs runs the bridge.
    (("agent/*",), "taji"),
    # taji-tailscale's lib.rs include_str!s it.
    (("ui/public/offline.html",), "taji-tailscale"),
)
# Their own Cargo workspaces and lockfiles, which no root run reaches: the `workspaces` job's (ci.yml lists the same).
WORKSPACES = ("packages/taji-rs/*", "plugins/taji-gex/*", "plugins/taji-darkpool/*", "plugins/taji-orderflow/*")
# The heavy crate: a narrowed run holding its tests takes every shard.
HEAVY = "taji"
# What docs-site/ reads beside itself (lib/pages.ts, lib/home.ts, lib/recipes.ts).
DOCS_SITE = ("docs-site/*", "docs/*", "*.md", "llms.txt", "schema/*", "ui/src/art/*", "packages/kit/tokens.css")
# Known to be read by none of the docs site: a path outside every list runs it too.
NOT_DOCS_SITE = ("engine/*", "substrate/*", "window/*", "agent/*", "ui/*", "packages/*", "supply-chain/*", "deny.toml", "about.toml")
EVERY_SHARD = "[1, 2, 3, 4]"


def matches(path, patterns):
    return any(fnmatch.fnmatch(path, p) for p in patterns)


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


def closure(names, graph):
    seen, todo = set(), list(names)
    while todo:
        name = todo.pop()
        if name not in seen:
            seen.add(name)
            todo.extend(graph.get(name, ()))
    return seen


def suites(paths, packages, graph):
    rust = ts = substrate = full = docs = ts_full = gates = workspaces = False
    tests, owners, alone = set(), set(), set()
    for path in paths:
        if matches(path, EVERYTHING):
            return {"rust": True, "filter": "", "scope": "--workspace", "shards": EVERY_SHARD, "substrate": True, "ts": True, "ts_full": True, "docs": True, "gates": True, "workspaces": True}
        # The gates' scripts, and the Python they boot.
        if path.startswith("engine/crates/taji/scripts/") or (path.startswith("plugins/") and path.endswith(".py")):
            gates = True
        # A plugin's code is not the docs site's; its manifest, golden pictures and pages are.
        if matches(path, DOCS_SITE) or not (matches(path, NOT_DOCS_SITE) or (path.startswith("plugins/") and path.endswith(".rs"))):
            docs = True
        if matches(path, NEITHER):
            continue
        if not matches(path, RUST_ONLY):
            ts = True
            # bun's --changed follows imports alone: a manifest, lockfile, stylesheet or fixture runs every file.
            ts_full = ts_full or not path.endswith((".ts", ".tsx"))
        rust = True
        if matches(path, DOCS_TEST):
            tests.add("binary_id(taji::docs)")
            alone.add("taji")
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
            continue
        readers = {name for patterns, name in READERS if matches(path, patterns)}
        owner = max((d for d in packages if path.startswith(d)), key=len, default=None)
        if owner is not None:
            readers.add(packages[owner])
        tests.update(f"rdeps({name})" for name in readers)
        owners |= readers
        if not (readers or matches(path, DOCS + FIXTURE + ("window/*",))):
            full = True
    narrowed = not full and bool(tests)
    return {
        "rust": rust,
        "filter": " | ".join(sorted(tests)) if narrowed else "",
        "scope": " ".join(f"-p {name}" for name in sorted(alone | closure(owners, graph))) if narrowed else "--workspace",
        "shards": "[1]" if narrowed and HEAVY not in closure(owners, graph) else EVERY_SHARD,
        "substrate": substrate,
        "ts": ts,
        "ts_full": ts_full,
        "docs": docs,
        "gates": gates or (rust and not narrowed),
        "workspaces": workspaces,
    }


if __name__ == "__main__":
    result = suites([line.strip() for line in sys.stdin if line.strip()], members(), dependents())
    for key, value in result.items():
        print(f"{key}={str(value).lower() if isinstance(value, bool) else value}")
