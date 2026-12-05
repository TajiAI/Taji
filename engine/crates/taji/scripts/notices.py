"""Writes a staged tree's third-party notices, run by stage.sh from the repo root:
  <dir>/THIRD_PARTY_NOTICES  every licence text, each naming the packages under it and the binaries they are in
  <dir>/bin/taji-whatsapp-COPYING, -SOURCE  libsignal's GPL-3.0 text and the written source offer
    python3 -I notices.py <dir> <version> <inputs dir>

notices/ holds the texts cargo-about cannot reach, each a row of notices/manifest.json: the crate and version
it belongs to, the upstream repository, commit and path it was copied from, and the sha-256 of the copy (LF line endings, as .gitattributes checks out). They are V8's and its
third_party libraries', DuckDB's and its 25, OpenSSL's, the crates whose tarball and registry carry none, and the NOTICE
files of the Apache Arrow crates (Apache-2.0 section 4(d)): cargo-about does not carry a crate's NOTICE. Each is
appended under bin/taji, or under the binaries its row's `binaries` names (bin/uv's Cargo.lock is uv-<version>/'s, a
bundled plugin's plugins/<id>/Cargo.lock).
An npm package's, Go module's and uv crate's NOTICE file is carried beside its licence. A row whose version is not the one its Cargo.lock names, or whose file differs from its hash,
fails the run: refresh the row from its commit, or from the new version's. A third-party crate whose cargo-about text
is still the SPDX template ("<copyright holders>") and which no row carries fails it too, naming the crate.

The inputs dir is stage.sh's scratch, holding one input per source, each named below. Every file in <dir>/bin,
and each bundled plugin's program and packed ui/index.js, is named by one source, which `stage.sh check` holds it to.
  rust.json            cargo-about's crates for taji-open, Taji's own left out
  plugin-<id>.json     cargo-about's crates for bundled plugin <id>, its program plugins/<id>/<id>
  page.json            pnpm's production dependencies of @taji/ui and @taji/plugins: Vite's own licence output skips
                       packages a stylesheet imports and the fonts it loads; named under the page and under each
                       bundled plugin's plugins/<id>/ui/index.js
  <binary>.json        a Bun binary's metafile: its packages are the ones its inputs lie in, where pnpm's list would
                       add host-only native packages a compiled binary never loads
  bun-LICENSE.md, bun.version  the Bun runtime in each of those: Bun's licence text at its tag, then its revision and WebKit's
  window.json          the window's main.js metafile, its inputs relative to window/
  taji-tailscale.go    `go list -deps` of the sidecar: tab-separated module, version, directory, then the Go toolchain
  uv.json, uv-<version>/  cargo-about's crates for uv, and uv's source tree for its own licences

IN_TREE lists the third-party files committed in this tree and compiled into a binary (LICENSING.md names them), each
with the text of its licence, from a file of the tree.
"""

import hashlib
import itertools
import json
import os
import re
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
    ("EB Garamond (ui/src/first/eb-garamond-italic.woff2)", "bin/taji (its page)", "SIL Open Font License 1.1", "ui/src/first/OFL.txt", None, None, ""),
    ("shadcn/ui (ui/src/components/ui)", "bin/taji (its page)", "MIT", "ui/src/components/ui/LICENSE", None, None, ""),
    ("assistant-ui (ui/src/components/assistant-ui)", "bin/taji (its page)", "MIT", "ui/src/components/assistant-ui/LICENSE", None, None, ""),
    ("liquikit (packages/kit/liquikit)", "bin/taji (its page)", "MIT", "packages/kit/liquikit/LICENSE", None, None, ""),
    ("circle-flags 2.8.3 (packages/kit/ui/flags)", "bin/taji (its page)", "MIT", "packages/kit/ui/flags/THIRD-PARTY.md", None, None, ""),
    ("Lucide's webhook icon (plugins/webhook/ui/mark.svg)", "bin/taji (its page)", "ISC", "LICENSING.md", ">", "is Lucide's `webhook` icon", ""),
    ("FinanceDatabase (engine/crates/taji-trading/assets/listings.parquet)", "bin/taji", "MIT", "engine/crates/taji-trading/assets/listings.LICENSE", None, None, ""),
    ("OpenClaw's extensions/whatsapp (plugins/whatsapp/sidecar/main.ts)", "bin/taji-whatsapp", "MIT", "plugins/whatsapp/sidecar/main.ts", "//", "under its licence:", ""),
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


def add_texts(users, files, name, binary):
    for f in files:
        text = f.read_text(errors="replace").strip()
        flat = " ".join(text.split())
        ident = NOTICE if NOTICE_FILE.search(f.name) else ", ".join(i for i, has in KNOWN if has(flat)) or "see the text"
        add(users, ident, text, name, binary)


def npm_package(path, users, binary):
    pkg = json.loads((path / "package.json").read_text())
    files = licence_files(path)
    ident = pkg.get("license") or "no licence stated"
    text = files[0].read_text(errors="replace").strip() if files else f"{ident}, as its package.json states; the package ships no licence file."
    add(users, ident, text, f"{pkg['name']} {pkg['version']}", binary)
    add_texts(users, notice_files(path), f"{pkg['name']} {pkg['version']}", binary)
    return pkg, files


def vendored(users, locks, root=NOTICES):
    """Appends every row of the manifest under its binaries, checked against each one's Cargo.lock (`locks`, by
    binary); returns the crates they carry, by binary."""
    locked = {}
    for binary, (_, lock) in locks.items():
        for name, version in re.findall(r'^name = "([^"]+)"\nversion = "([^"]+)"', lock, re.M):
            locked.setdefault((binary, name), set()).add(version)
    carried = {binary: set() for binary in locks}
    for row in json.loads((root / "manifest.json").read_text()):
        file = root / row["file"]
        if hashlib.sha256(file.read_bytes()).hexdigest() != row["sha256"]:
            sys.exit(f"notices.py: notices/{row['file']} differs from its sha-256 in notices/manifest.json")
        for binary in row.get("binaries", ["bin/taji"]):
            have = locked.get((binary, row["crate"]), set())
            if row["version"] not in have:
                sys.exit(f"notices.py: {locks[binary][0]} has {row['crate']} {', '.join(sorted(have)) or 'nowhere'}, but notices/manifest.json "
                         f"vendors {row['file']} from {row['crate']} {row['version']}: refresh it from {row['repo']}")
            add_texts(users, [file], row["name"], binary)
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


def uv_tree(users, root):
    """uv's own licences, and the third-party code vendored under its crates/ (never a test's)."""
    version = root.name.removeprefix("uv-")
    own = licence_files(root)
    add_texts(users, own, f"uv {version}", "bin/uv")
    seen = {f.read_text(errors="replace") for f in own}
    for dirpath, dirs, _ in os.walk(root / "crates"):
        dirs[:] = sorted(d for d in dirs if d not in ("test", "tests"))
        here = Path(dirpath)
        add_texts(users, [f for f in licence_files(here) + notice_files(here) if f.read_text(errors="replace") not in seen], f"uv {version} ({here.relative_to(root)})", "bin/uv")


def in_tree(users):
    for name, binary, ident, file, prefix, after, lead in IN_TREE:
        text = Path(file).read_text()
        if prefix:
            lines = text.splitlines()
            lines = lines[next(i for i, line in enumerate(lines) if after in line) + 1:]
            lines = lines[next(i for i, line in enumerate(lines) if line.startswith(prefix)):]
            text = "\n".join(line.removeprefix(prefix).removeprefix(" ") for line in itertools.takewhile(lambda line: line.startswith(prefix), lines))
        add(users, ident, lead + text.strip(), name, binary)


def bun_notice(users, inputs, binaries, version):
    revision, webkit = (inputs / "bun.version").read_text().split()
    text = f"""Each program here is Bun {revision}'s runtime with Taji's program appended by `bun build --compile`:
{", ".join(sorted(binaries))}.
The runtime statically links JavaScriptCore, which is LGPL-2 licensed: WebKit revision {webkit}
of Bun's patched copy, {WEBKIT}.
Bun's source is https://github.com/oven-sh/bun at its tag bun-v{revision.split("+")[0]}.

To relink with a changed JavaScriptCore, build Bun from those sources as Bun's licence below describes, then run
each program's `bun build --compile` command again with that bun: the programs' sources are in
https://github.com/TajiAI/Taji at tag v{version}, the commands in engine/crates/taji/scripts/stage.sh there.

{"-" * 79}

""" + (inputs / "bun-LICENSE.md").read_text().strip()
    for b in binaries:
        add(users, "MIT, with LGPL-2 JavaScriptCore and the libraries Bun's text lists", text, f"Bun {revision}", b)


def main(out, version, inputs):
    inputs = Path(inputs)
    users = {}
    (uv,) = (d for d in inputs.glob("uv-*") if d.is_dir())
    locks = {"bin/taji": ("Cargo.lock", Path("Cargo.lock").read_text()),
             "bin/uv": (f"{uv.name}/Cargo.lock", (uv / "Cargo.lock").read_text())}
    plugins = {}
    for listing in sorted(inputs.glob("plugin-*.json")):
        plugin = listing.stem.removeprefix("plugin-")
        plugins[f"plugins/{plugin}/{plugin}"] = listing
        locks[f"plugins/{plugin}/{plugin}"] = (f"plugins/{plugin}/Cargo.lock", Path(f"plugins/{plugin}/Cargo.lock").read_text())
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
    bun = sorted(f"bin/{m.stem}" for m in inputs.glob("taji-*.json"))
    signal = None
    for meta in inputs.glob("taji-*.json"):
        binary = f"bin/{meta.stem}"
        for pkg, files in bundled_packages(users, meta, Path("."), binary):
            if pkg["name"] == "libsignal" and binary == "bin/taji-whatsapp":
                signal = (pkg, files[0])
    bun_notice(users, inputs, bun, version)
    go_modules(users, inputs / "taji-tailscale.go")
    rust_crates(users, inputs / "uv.json", "bin/uv", carried["bin/uv"])
    uv_tree(users, uv)
    in_tree(users)

    blocks = [
        f"Third-party software in Taji {version}'s binaries, grouped by licence text, each under the packages it\n"
        "covers and the binaries they are compiled into. A Rust crate's source is on crates.io, an npm package's\n"
        "on registry.npmjs.org and a Go module's on proxy.golang.org, at the version named; Bun's and uv's are\n"
        "named under them. Taji's own licences: NOTICE."
    ]
    for (ident, text), packages in sorted(users.items(), key=lambda kv: (kv[0][0], sorted(kv[1]))):
        named = "\n".join(f"  {p} ({', '.join(sorted(b))})" for p, b in sorted(packages.items()))
        blocks.append(f"{'=' * 79}\n{ident}\n\n{named}\n\n{text}")
    (out / "THIRD_PARTY_NOTICES").write_text("\n\n".join(blocks) + "\n")

    if signal is None:
        return
    pkg, licence = signal
    bun_revision = (inputs / "bun.version").read_text().split()[0]
    (out / "bin/taji-whatsapp-COPYING").write_text(licence.read_text())
    lock = Path("pnpm-lock.yaml").read_text()
    integrity = re.search(rf"^  libsignal@{re.escape(pkg['version'])}:\n    resolution: {{integrity: (\S+)}}", lock, re.M).group(1)
    (out / "bin/taji-whatsapp-SOURCE").write_text(
        f"""taji-whatsapp {version} is a program separate from Taji's kernel, which speaks to it only over a pipe. It
bundles libsignal, GPL-3.0, so taji-whatsapp is distributed under the GNU General Public License version 3:
taji-whatsapp-COPYING beside this file.

Its complete corresponding source is offered at no charge, from the same place as this release:
- Taji's part: plugins/whatsapp/sidecar in https://github.com/TajiAI/Taji at tag v{version}, compiled by
  engine/crates/taji/scripts/stage.sh there with `bun build --compile`.
- libsignal {pkg['version']}, whose npm package is its source, unminified:
  https://registry.npmjs.org/libsignal/-/libsignal-{pkg['version']}.tgz
  at the integrity that tag's pnpm-lock.yaml records, {integrity}
- Every other package it bundles: named with its version under bin/taji-whatsapp in THIRD_PARTY_NOTICES, each
  from registry.npmjs.org at the integrity that tag's pnpm-lock.yaml records.
- The Bun runtime it is built on, {bun_revision}: https://github.com/oven-sh/bun at its tag bun-v{bun_revision.split("+")[0]}, with the
  WebKit revision and the relinking statement under bin/taji-whatsapp in THIRD_PARTY_NOTICES.
"""
    )


if __name__ == "__main__":
    main(Path(sys.argv[1]), sys.argv[2], sys.argv[3])
