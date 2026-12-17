"""Writes a staged tree's third-party notices, run by stage.sh from the repo root:
  <dir>/THIRD_PARTY_NOTICES  every licence text, each naming the packages under it and the binaries they are in
  <dir>/bin/taji-rustc/share/doc/rust/  where the tree holds the compiler bundle, the Rust project's own
                       notices for its release, unmodified: COPYRIGHT.html, COPYRIGHT-library.html and licenses/
    python3 -I notices.py <dir> <version> <inputs dir> [<the kernel's Cargo.lock>]

notices/ holds the texts cargo-about cannot reach, each a row of notices/manifest.json: the crate and version
it belongs to, the upstream repository, commit and path it was copied from, and the sha-256 of the copy (LF line endings, as .gitattributes checks out). They are DuckDB's and its 25, OpenSSL's, the crates whose tarball and registry carry none, the NOTICE
files of the Apache Arrow crates (Apache-2.0 section 4(d): cargo-about does not carry a crate's NOTICE), and the
compiler bundle's: Rust's, compiler_builtins', LLVM's and lld's, and the SDK's crates. Each is appended under bin/taji,
or under the binaries its row's `binaries` names (bin/taji's Cargo.lock is the fourth argument, else this tree's;
bin/uv's is uv-<version>/'s, checkers/<name>'s its source's, a bundled plugin's plugins/<id>/Cargo.lock;
bin/taji-rustc's substrate/taji-sdk/Cargo.lock, its rows of crate `rust` held to rust-toolchain.toml's channel), under the licence its row's `licence` names where the
text alone does not say. A row naming a binary the tree does not hold is not appended there.
An npm package's, Go module's and uv crate's NOTICE file is carried beside its licence. A row whose version is not the one its Cargo.lock names, or whose file differs from its hash,
fails the run: refresh the row from its commit, or from the new version's. A third-party crate whose cargo-about text
is still the SPDX template ("<copyright holders>") and which no row carries fails it too, naming the crate.

The inputs dir is stage.sh's scratch, holding one input per source, each named below. Every file in <dir>/bin,
and each bundled plugin's program and packed ui/index.js, is named by one source, which `stage.sh check` holds it to.
  rust.json            cargo-about's crates for the kernel (taji-open, or a composer's), its own left out
  plugin-<id>.json     cargo-about's crates for bundled plugin <id>, its program plugins/<id>/<id>
  page.json            pnpm's production dependencies of @taji/ui and @taji/plugins: Vite's own licence output skips
                       packages a stylesheet imports and the fonts it loads; named under the page and under each
                       bundled plugin's plugins/<id>/ui/index.js
  <binary>.json        a Bun bundle's metafile (`bin/<binary>.js`): its packages are the ones its inputs lie in, where
                       pnpm's list would add host-only native packages a bundle never loads; a bundle with none, and
                       its declarations `bin/<binary>.d.ts`, are named as Taji's code alone
  bun-LICENSE.md, bun.version  the shipped `bin/bun` runtime: Bun's licence text at its tag, then its revision and WebKit's
  window.json          the window's main.js metafile, its inputs relative to window/
  window-helper.json   cargo-about's crates for the sidecar `bin/taji-robinhood-window`
  taji-tailscale.go    `go list -deps` of the sidecar: tab-separated module, version, directory, then the Go toolchain
  uv.json, uv-<version>/  cargo-about's crates for uv, and uv's source tree for its own licences
  checkers/<name>.json, checkers/<name>-<version>/  the same for each Rust checker a write runs (ruff, ty, Biome),
                       named `checkers/<name>`; the npm packages carried in <dir>/bun/envs/ are read where they lie
  rust-doc/            the pinned toolchain's share/doc/rust, where the tree holds bin/taji-rustc

`bin/taji-unlock`, a mac tree's Touch ID helper, has no input: it is named as Taji's code alone.

IN_TREE lists the third-party files committed in this tree and compiled into a binary (LICENSING.md names them), each
with the text of its licence, from a file of the tree.
"""

import hashlib
import itertools
import json
import os
import re
import shutil
import sys
from pathlib import Path

LICENCE_FILE = re.compile(r"^(licen[cs]e|copying)([.-]|$)", re.I)
NOTICE_FILE = re.compile(r"(^|-)notice([.-]|$)", re.I)
NOTICE = "NOTICE (Apache-2.0 section 4(d))"
PACKAGE_DIR = re.compile(r"^(.*node_modules/(?:@[^/]+/)?[^/]+)/")
# What a bare licence text says it is, where no manifest names it (Go modules, uv's own tree).
KNOWN = [
    ("Apache-2.0", lambda t: "Apache License" in t and "Version 2.0" in t),
    ("MPL-2.0", lambda t: "Mozilla Public License" in t),
    ("MIT", lambda t: "Permission is hereby granted, free of charge" in t),
    ("ISC", lambda t: "Permission to use, copy, modify, and/or distribute" in t),
    ("BSD-3-Clause", lambda t: "Redistribution and use in source and binary forms" in t and ("Neither the name" in t or "nor the names of" in t)),
    ("BSD-2-Clause", lambda t: "Redistribution and use in source and binary forms" in t and "Neither the name" not in t and "nor the names of" not in t),
]
# (name, binary, licence, file, prefix, after, lead): the licence text is the file or, with a prefix, the first run of
# lines beginning with it after the line containing `after`, the prefix removed (a licence in a comment or a blockquote).
# The lead goes first: the copyright a licence text leaves blank.
IN_TREE = [
    ("shadcn/ui (ui/src/components/ui)", "bin/taji (its page)", "MIT", "ui/src/components/ui/LICENSE", None, None, ""),
    ("assistant-ui (ui/src/components/assistant-ui)", "bin/taji (its page)", "MIT", "ui/src/components/assistant-ui/LICENSE", None, None, ""),
    ("liquikit (packages/kit/liquikit)", "bin/taji (its page)", "MIT", "packages/kit/liquikit/LICENSE", None, None, ""),
    ("circle-flags 2.8.3 (packages/kit/ui/flags)", "bin/taji (its page)", "MIT", "packages/kit/ui/flags/THIRD-PARTY.md", None, None, ""),
    ("Lucide's webhook icon (plugins/webhook/ui/mark.svg)", "bin/taji (its page)", "ISC", "LICENSING.md", ">", "is Lucide's `webhook` icon", ""),
    ("FinanceDatabase (engine/crates/taji-trading/assets/listings.parquet)", "bin/taji", "MIT", "engine/crates/taji-trading/assets/listings.LICENSE", None, None, ""),
    ("Anthropic's claude-plugins-official imessage (plugins/imessage/src/lib.rs)", "bin/taji", "Apache-2.0", "LICENSE-APACHE", None, None, "Copyright 2026 Anthropic, PBC\n\n"),
]
WEBKIT = "https://github.com/oven-sh/WebKit"
NOTICES = Path(__file__).with_name("notices")
TEMPLATE = "<copyright holders>"


def add(users, ident, text, name, binary):
    users.setdefault((ident, text), {}).setdefault(name, set()).add(binary)


def files_like(path, pattern):
    return sorted(f for f in path.iterdir() if f.is_file() and pattern.search(f.name))


def licence_files(path):
    return files_like(path, LICENCE_FILE)


def notice_files(path):
    return files_like(path, NOTICE_FILE)


def add_texts(users, files, name, binary, licence=None):
    for f in files:
        text = f.read_text(errors="replace").strip()
        flat = " ".join(text.split())
        ident = licence or (NOTICE if NOTICE_FILE.search(f.name) else ", ".join(i for i, has in KNOWN if has(flat)) or "see the text")
        add(users, ident, text, name, binary)


def npm_package(path, users, binary):
    pkg = json.loads((path / "package.json").read_text())
    files = licence_files(path)
    ident = pkg.get("license") or "no licence stated"
    text = files[0].read_text(errors="replace").strip() if files else f"{ident}, as its package.json states; the package ships no licence file."
    add(users, ident, text, f"{pkg['name']} {pkg['version']}", binary)
    add_texts(users, notice_files(path), f"{pkg['name']} {pkg['version']}", binary)
    return pkg, files


def versions(lock):
    """A Cargo.lock's text → each crate's versions in it."""
    locked = {}
    for name, version in re.findall(r'^name = "([^"]+)"\nversion = "([^"]+)"', lock, re.M):
        locked.setdefault(name, set()).add(version)
    return locked


def vendored(users, locks, root=NOTICES):
    """Appends every row of the manifest under its binaries in `locks`, checked against each one's versions (`locks`,
    by binary: the file they are read from, then `versions`); returns the crates they carry, by binary."""
    carried = {binary: set() for binary in locks}
    for row in json.loads((root / "manifest.json").read_text()):
        file = root / row["file"]
        if hashlib.sha256(file.read_bytes()).hexdigest() != row["sha256"]:
            sys.exit(f"notices.py: notices/{row['file']} differs from its sha-256 in notices/manifest.json")
        for binary in (b for b in row.get("binaries", ["bin/taji"]) if b in locks):
            source, locked = locks[binary]
            have = locked.get(row["crate"], set())
            if row["version"] not in have:
                sys.exit(f"notices.py: {source} has {row['crate']} {', '.join(sorted(have)) or 'nowhere'}, but notices/manifest.json "
                         f"vendors {row['file']} from {row['crate']} {row['version']}: refresh it from {row['repo']}")
            add_texts(users, [file], row["name"], binary, row.get("licence"))
            carried[binary].add(row["crate"])
    return carried


def rust_crates(users, listing, binary, carried):
    bare = []
    for lic in json.loads(Path(listing).read_text())["licenses"]:
        # A crate with no source is a path crate, the program's own.
        for crate in (use["crate"] for use in lic["used_by"] if use["crate"]["source"]):
            name = f"{crate['name']} {crate['version']}"
            if TEMPLATE not in lic["text"]:
                add(users, lic["id"], lic["text"].strip(), name, binary)
            elif crate["name"] not in carried:
                bare.append(name)
    if bare:
        sys.exit(f"notices.py: {listing} gives {', '.join(sorted(bare))} the SPDX template, not the crate's licence: "
                 "clarify it in about.toml, or vendor its text in notices/")


def bundled_packages(users, meta, base, binary):
    dirs = {m.group(1) for i in json.loads(Path(meta).read_text())["inputs"] if (m := PACKAGE_DIR.match(i))}
    return [npm_package(base / d, users, binary) for d in sorted(dirs)]


def go_modules(users, listing):
    for line in Path(listing).read_text().splitlines():
        name, version, directory = line.split("\t")
        files = licence_files(Path(directory))
        if not files:
            sys.exit(f"notices.py: {name} {version} has no licence file in {directory}")
        add_texts(users, files + notice_files(Path(directory)), f"{name} {version}" if name != "go" else f"{version} standard library and runtime", "bin/taji-tailscale")


def workspace(root):
    """A Rust source's workspace: the source itself, or the directory beside its top holding the Cargo.lock (ty's ruff/)."""
    return next(d for d in (root, *sorted(root.iterdir())) if (d / "Cargo.lock").is_file())


def source_tree(users, root, binary):
    """A Rust tool's own licences in its source `<name>-<version>/`, and the third-party code vendored under its
    workspace's crates/ (never a test's)."""
    name, version = root.name.rsplit("-", 1)
    own = licence_files(root)
    add_texts(users, own, f"{name} {version}", binary)
    seen = {f.read_text(errors="replace") for f in own}
    ws = workspace(root)
    heres = [] if ws == root else [ws]
    for dirpath, dirs, _ in os.walk(ws / "crates"):
        dirs[:] = sorted(d for d in dirs if d not in ("test", "tests"))
        heres.append(Path(dirpath))
    for here in heres:
        add_texts(users, [f for f in licence_files(here) + notice_files(here) if f.read_text(errors="replace") not in seen], f"{name} {version} ({here.relative_to(root)})", binary)


def checker_packages(users, out):
    """The TypeScript checkers' packages carried in bun/envs/: Biome's under checkers/biome, the rest (tsc's, and
    React's types it reads) under checkers/tsc, each licence text a package ships (Biome's MIT beside its Apache-2.0,
    and Rome's, which it derives from)."""
    for modules in sorted(out.glob("bun/envs/*/node_modules")):
        for manifest in sorted([*modules.glob("*/package.json"), *modules.glob("@*/*/package.json")]):
            path = manifest.parent
            binary = "checkers/biome" if path.parent.name == "@biomejs" else "checkers/tsc"
            pkg, files = npm_package(path, users, binary)
            rest = [f for f in files_like(path, re.compile(r"licen[cs]e", re.I)) if f not in files[:1]]
            add_texts(users, rest, f"{pkg['name']} {pkg['version']}", binary)


def in_tree(users):
    for name, binary, ident, file, prefix, after, lead in IN_TREE:
        text = Path(file).read_text()
        if prefix:
            lines = text.splitlines()
            lines = lines[next(i for i, line in enumerate(lines) if after in line) + 1:]
            lines = lines[next(i for i, line in enumerate(lines) if line.startswith(prefix)):]
            text = "\n".join(line.removeprefix(prefix).removeprefix(" ") for line in itertools.takewhile(lambda line: line.startswith(prefix), lines))
        add(users, ident, lead + text.strip(), name, binary)


def bun_notice(users, inputs):
    revision, webkit = (inputs / "bun.version").read_text().split()
    text = f"""bin/bun is Bun {revision}'s runtime, shipped unmodified; the programs bin/taji-*.js are JavaScript it runs.
The runtime statically links JavaScriptCore, which is LGPL-2 licensed: WebKit revision {webkit}
of Bun's patched copy, {WEBKIT}.
Bun's source is https://github.com/oven-sh/bun at its tag bun-v{revision.split("+")[0]}.

To relink with a changed JavaScriptCore, build Bun from those sources as Bun's licence below describes, then replace
`bin/bun` with that bun.

{"-" * 79}

""" + (inputs / "bun-LICENSE.md").read_text().strip()
    add(users, "MIT, with LGPL-2 JavaScriptCore and the libraries Bun's text lists", text, f"Bun {revision}", "bin/bun")


def rust_toolchain(users, out, inputs, channel):
    """bin/taji-rustc's statement, and the Rust project's notices for the release laid beside it."""
    doc = inputs / "rust-doc"
    for name, there in [("COPYRIGHT.html", Path.is_file), ("COPYRIGHT-library.html", Path.is_file), ("licenses/", Path.is_dir)]:
        if not there(doc / name):
            sys.exit(f"notices.py: {doc} has no {name}: stage.sh copies the pinned toolchain's share/doc/rust there")
    beside = out / "bin/taji-rustc/share/doc/rust"
    beside.mkdir(parents=True)
    for f in ["COPYRIGHT.html", "COPYRIGHT-library.html"]:
        shutil.copyfile(doc / f, beside / f)
    shutil.copytree(doc / "licenses", beside / "licenses")
    (host,) = (d.name for d in (out / "bin/taji-rustc/lib/rustlib").iterdir() if d.name != "wasm32-unknown-unknown")
    text = f"""bin/taji-rustc holds files of Rust {channel}'s {host} toolchain, unmodified: rustc, its driver
librustc_driver, LLVM (libLLVM, or linked into the driver) and rust-lld, and the wasm32-unknown-unknown core, alloc, compiler_builtins and
rustc_std_workspace_core. Their source is https://github.com/rust-lang/rust at tag {channel}, LLVM's the
rust-lang/llvm-project commit its src/llvm-project names. The Rust project's notices for that release, the licence of
every in-tree file and of every crate its toolchain and standard library are built from, are beside them, unmodified:
bin/taji-rustc/share/doc/rust/COPYRIGHT.html and COPYRIGHT-library.html, with the licence texts they cite in licenses/.
bin/taji-rustc/taji holds Taji's indicator SDK (substrate/taji-sdk and substrate/taji-ta, under NOTICE), built with
libm, dlmalloc and cfg-if, each named below; a module the kernel compiles from an indicator carries code of core,
alloc, compiler_builtins, libm and dlmalloc."""
    add(users, "Apache-2.0 OR MIT, and each licence COPYRIGHT.html names", text, f"Rust {channel}'s toolchain files", "bin/taji-rustc")


def main(out, version, inputs, kernel_lock="Cargo.lock"):
    inputs = Path(inputs)
    users = {}
    (uv,) = (d for d in inputs.glob("uv-*") if d.is_dir())
    locks = {"bin/taji": (kernel_lock, versions(Path(kernel_lock).read_text())),
             "bin/uv": (f"{uv.name}/Cargo.lock", versions((uv / "Cargo.lock").read_text()))}
    checkers = sorted(d for d in inputs.glob("checkers/*-*") if d.is_dir())
    for src in checkers:
        lock = workspace(src) / "Cargo.lock"
        locks[f"checkers/{src.name.rsplit('-', 1)[0]}"] = (str(lock.relative_to(inputs)), versions(lock.read_text()))
    plugins = {}
    for listing in sorted(inputs.glob("plugin-*.json")):
        plugin = listing.stem.removeprefix("plugin-")
        plugins[f"plugins/{plugin}/{plugin}"] = listing
        locks[f"plugins/{plugin}/{plugin}"] = (f"plugins/{plugin}/Cargo.lock", versions(Path(f"plugins/{plugin}/Cargo.lock").read_text()))
    if (out / "bin/taji-rustc").is_dir():
        channel = re.search(r'^channel = "([^"]+)"', Path("rust-toolchain.toml").read_text(), re.M).group(1)
        locks["bin/taji-rustc"] = ("substrate/taji-sdk/Cargo.lock, and rust-toolchain.toml for rust",
                                   versions(Path("substrate/taji-sdk/Cargo.lock").read_text()) | {"rust": {channel}})
        rust_toolchain(users, out, inputs, channel)
    carried = vendored(users, locks)
    rust_crates(users, inputs / "rust.json", "bin/taji", carried["bin/taji"])
    for binary, listing in plugins.items():
        rust_crates(users, listing, binary, carried[binary])
    pages = ["bin/taji (its page)", *(f"plugins/{f.parent.parent.name}/ui/index.js" for f in sorted(out.glob("plugins/*/ui/index.js")))]
    for entries in json.loads((inputs / "page.json").read_text()).values():
        for entry in entries:
            for path in entry["paths"]:
                if "/node_modules/" in path:
                    for page in pages:
                        npm_package(Path(path), users, page)
    bundled_packages(users, inputs / "window.json", Path("window"), "Taji.app (the window)")
    own = []
    for meta in sorted(inputs.glob("taji-*.json")):
        binary = f"bin/{meta.stem}.js"
        packages = bundled_packages(users, meta, Path("."), binary)
        if not packages:
            own.append(binary)
            if (out / f"bin/{meta.stem}.d.ts").is_file():
                own.append(f"bin/{meta.stem}.d.ts")
    if (out / "bin/taji-unlock").is_file():
        own.append("bin/taji-unlock")
    rust_crates(users, inputs / "window-helper.json", "bin/taji-robinhood-window", set())
    bun_notice(users, inputs)
    go_modules(users, inputs / "taji-tailscale.go")
    rust_crates(users, inputs / "uv.json", "bin/uv", carried["bin/uv"])
    source_tree(users, uv, "bin/uv")
    for src in checkers:
        name = src.name.rsplit("-", 1)[0]
        rust_crates(users, inputs / f"checkers/{name}.json", f"checkers/{name}", carried[f"checkers/{name}"])
        source_tree(users, src, f"checkers/{name}")
    checker_packages(users, out)
    in_tree(users)

    blocks = [
        f"Third-party software in Taji {version}'s binaries, grouped by licence text, each under the packages it\n"
        "covers and the binaries they are compiled into. A Rust crate's source is on crates.io, an npm package's\n"
        "on registry.npmjs.org and a Go module's on proxy.golang.org, at the version named; Bun's, uv's and the\n"
        "checkers' (ruff's, ty's, Biome's) are named under them. Taji's own licences: NOTICE."
        + (f"\n{', '.join(own)} (Taji's code alone, no third-party package bundled) are under NOTICE alone." if own else "")
    ]
    for (ident, text), packages in sorted(users.items(), key=lambda kv: (kv[0][0], sorted(kv[1]))):
        named = "\n".join(f"  {p} ({', '.join(sorted(b))})" for p, b in sorted(packages.items()))
        blocks.append(f"{'=' * 79}\n{ident}\n\n{named}\n\n{text}")
    (out / "THIRD_PARTY_NOTICES").write_text("\n\n".join(blocks) + "\n")


if __name__ == "__main__":
    main(Path(sys.argv[1]), *sys.argv[2:])
