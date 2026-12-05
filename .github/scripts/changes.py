"""Which of ci.yml's suites a pull request's changed files need, after Zed's run_tests.yml.

Reads changed paths on stdin, one per line; prints `key=value` lines for $GITHUB_OUTPUT:
  rust       the root workspace's tests run
  filter     a nextest filterset of what the change can break; empty runs every test
  substrate  substrate/'s own workspace runs
  ts         the TypeScript tests, type-check and lint run
  docs       the docs site builds and tests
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
# Nothing Rust reads these (the kernel reads ui/, agent/, schema/, packages/plugin/, and writes packages/wire/).
TS_ONLY = ("window/*", "packages/kit/*")
# What docs-site/ reads beside itself (lib/pages.ts, lib/home.ts, lib/recipes.ts).
DOCS_SITE = ("docs-site/*", "docs/*", "*.md", "llms.txt", "schema/*", "ui/src/art/*", "packages/kit/tokens.css")
# Known to be read by none of the docs site: a path outside every list runs it too.
NOT_DOCS_SITE = ("engine/*", "substrate/*", "window/*", "agent/*", "ui/*", "packages/*", "supply-chain/*", "deny.toml", "about.toml")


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


def suites(paths, packages):
    rust = ts = substrate = full = docs = False
    tests = set()
    for path in paths:
        if matches(path, EVERYTHING):
            return {"rust": True, "filter": "", "substrate": True, "ts": True, "docs": True}
        # A plugin's code is not the docs site's; its manifest, golden pictures and pages are.
        if matches(path, DOCS_SITE) or not (matches(path, NOT_DOCS_SITE) or (path.startswith("plugins/") and path.endswith(".rs"))):
            docs = True
        if matches(path, NEITHER):
            continue
        ts = ts or not matches(path, RUST_ONLY)
        if matches(path, TS_ONLY):
            continue
        rust = True
        if matches(path, DOCS):
            tests.add("binary_id(taji::docs)")
        if path.startswith("substrate/"):
            # Its crates are the root workspace's path dependencies too.
            substrate = full = True
            continue
        owner = max((d for d in packages if path.startswith(d)), key=len, default=None)
        if owner is not None:
            tests.add(f"rdeps({packages[owner]})")
        elif not matches(path, DOCS):
            full = True
    return {"rust": rust, "filter": "" if full else " | ".join(sorted(tests)), "substrate": substrate, "ts": ts, "docs": docs}


if __name__ == "__main__":
    result = suites([line.strip() for line in sys.stdin if line.strip()], members())
    for key, value in result.items():
        print(f"{key}={str(value).lower() if isinstance(value, bool) else value}")
