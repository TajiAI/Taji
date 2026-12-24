#!/usr/bin/env python3
"""notices.py's output over fake inputs, and `stage.sh check` over fake trees, no build: `python3 notices_test.py`."""
import hashlib, importlib.util, json, os, re, shutil, subprocess, tempfile, unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
MANIFEST = json.loads((HERE / "notices/manifest.json").read_text())
UV_ROWS = [e for e in MANIFEST if "bin/uv" in e.get("binaries", [])]
TAJI_ROWS = [e for e in MANIFEST if "bin/taji" in e.get("binaries", ["bin/taji"])]
PLUGINS = sorted({b for e in MANIFEST for b in e.get("binaries", []) if b.startswith("plugins/")})
RUSTC_ROWS = [e for e in MANIFEST if "bin/taji-rustc" in e.get("binaries", [])]
# The sources stage.sh reads each checker's notices off: name, version, then its other columns.
CHECKERS = dict(re.findall(r"^(ruff|ty|biome) (\S+) \d ", (HERE / "stage.sh").read_text(), re.M))
# The rows of the toolchain itself are held to rust-toolchain.toml's channel, the rest to the SDK's lock.
CHANNEL = next(e["version"] for e in RUSTC_ROWS if e["crate"] == "rust")
RUST_DOC = ("COPYRIGHT.html", "COPYRIGHT-library.html", "licenses/MIT.txt", "README.md")


def write(path, text=""):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text)
    return path


def crates(name, version, licence):
    return {"licenses": [{"id": licence, "text": f"{licence} text", "used_by": [
        {"crate": {"name": name, "version": version, "source": "registry+https://crates.io"}},
        {"crate": {"name": "own", "version": "0.0.0", "source": None}},
    ]}]}


def lock(versions):
    return "".join(f'[[package]]\nname = "{n}"\nversion = "{v}"\n\n' for n, v in versions.items())


class Notices(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp())
        self.addCleanup(subprocess.run, ["rm", "-rf", str(self.tmp)])

    def run_notices(self, rust=None, versions=None, uv=None):
        return self.run_notices_with(rust=rust, versions=versions, uv=uv)

    def run_notices_with(self, **stage):
        done = self.stage(**stage)
        self.assertEqual(done.returncode, 0, done.stderr)
        return (self.tmp / "out/THIRD_PARTY_NOTICES").read_text()

    def stage(self, rust=None, versions=None, uv=None, uv_versions=None, kernel_lock=(), rustc=False, channel=CHANNEL,
              sdk_versions=None, rust_doc=RUST_DOC, checkers=False):
        t = self.tmp
        out, meta = t / "out", t / "meta"
        (out / "bin").mkdir(parents=True, exist_ok=True)
        write(t / "rust-toolchain.toml", f'[toolchain]\nchannel = "{channel}"\n')
        write(t / "substrate/taji-sdk/Cargo.lock", lock(sdk_versions or {e["crate"]: e["version"] for e in RUSTC_ROWS if e["crate"] != "rust"}))
        if rustc:
            write(out / "bin/taji-rustc/bin/rustc", "x")
            write(out / "bin/taji-rustc/lib/rustlib/aarch64-apple-darwin/bin/rust-lld", "x")
            write(out / "bin/taji-rustc/lib/rustlib/wasm32-unknown-unknown/lib/libcore.rlib", "x")
        if rustc:
            for f in rust_doc:
                write(meta / "rust-doc" / f, f"the toolchain's {f}")
        (t / "window").mkdir(exist_ok=True)
        write(meta / "rust.json", json.dumps(rust or crates("serde", "1.0.0", "MIT")))
        write(t / "Cargo.lock", lock(versions or {e["crate"]: e["version"] for e in TAJI_ROWS}))
        write(meta / "uv-0.14.0/Cargo.lock", lock(uv_versions or {e["crate"]: e["version"] for e in UV_ROWS}))
        for binary in PLUGINS:
            plugin = binary.split("/")[1]
            write(meta / f"plugin-{plugin}.json", json.dumps(crates("serde", "1.0.0", "MIT")))
            write(t / "plugins" / plugin / "Cargo.lock", lock({e["crate"]: e["version"] for e in MANIFEST if binary in e.get("binaries", [])}))
        for f in ["LICENSING.md", "LICENSE-APACHE", "ui/src/components/ui/LICENSE",
                  "ui/src/components/assistant-ui/LICENSE", "packages/kit/liquikit/LICENSE", "packages/kit/ui/flags/THIRD-PARTY.md",
                  "engine/crates/taji-trading/assets/listings.LICENSE"]:
            (t / f).parent.mkdir(parents=True, exist_ok=True)
            shutil.copy(ROOT / f, t / f)
        write(meta / "page.json", "{}")
        write(meta / "taji-mcp.json", json.dumps({"inputs": {"node_modules/.pnpm/winpkg@1.0.0/node_modules/winpkg/index.js": {}}}))
        write(meta / "bun-LICENSE.md", "Bun itself is MIT-licensed.\n\n## JavaScriptCore\n\nLGPL-2.\n")
        write(meta / "bun.version", "1.4.4+abcdef123\nd6375c72affe0f70\n")
        write(t / "node_modules/.pnpm/winpkg@1.0.0/node_modules/winpkg/package.json", '{"name":"winpkg","version":"1.0.0","license":"MIT"}')
        write(t / "node_modules/.pnpm/winpkg@1.0.0/node_modules/winpkg/LICENSE", "winpkg licence")
        write(t / "node_modules/.pnpm/winpkg@1.0.0/node_modules/winpkg/NOTICE.txt", "winpkg notice: developed at The Apache Software Foundation")
        write(meta / "window.json", json.dumps({"inputs": {"../node_modules/.pnpm/winpkg@1.0.0/node_modules/winpkg/index.js": {}}}))
        write(t / "gomod/LICENSE", "Redistribution and use in source and binary forms. Neither the name of x.")
        write(t / "gomod/NOTICE", "gomod notice: Example Authors")
        write(t / "goroot/LICENSE", "Go Authors. Redistribution and use in source and binary forms. Neither the name of Google.")
        write(meta / "window-helper.json", json.dumps(crates("libc", "1.0.0", "MIT")))
        write(meta / "taji-tailscale.go", f"example.com/gomod\tv1.2.3\t{t}/gomod\ngo\tgo1.27.4\t{t}/goroot\n")
        write(meta / "uv.json", json.dumps(uv or crates("tokio", "1.0.0", "MIT")))
        write(meta / "uv-0.14.0/LICENSE-MIT", "Permission is hereby granted, free of charge. Astral.")
        write(meta / "uv-0.14.0/LICENSE-APACHE", "Apache License Version 2.0. Astral.")
        write(meta / "uv-0.14.0/crates/uv-pep440/License-BSD", "Redistribution and use in source and binary forms. PyPA.")
        write(meta / "uv-0.14.0/crates/uv-pep440/NOTICE", "pep440 notice: PyPA")
        write(meta / "uv-0.14.0/crates/uv-pep440/tests/LICENSE", "a test fixture's")
        if checkers:
            for name, version in CHECKERS.items():
                # ty's source holds ruff's workspace a level down, with a licence of its own.
                src = meta / f"checkers/{name}-{version}"
                ws = src / "ruff" if name == "ty" else src
                write(meta / f"checkers/{name}.json", json.dumps(crates("memchr", "2.0.0", "MIT")))
                write(ws / "Cargo.lock", lock({e["crate"]: e["version"] for e in MANIFEST if f"checkers/{name}" in e.get("binaries", [])}))
                write(src / "LICENSE", f"Permission is hereby granted, free of charge. {name}'s own.")
                write(ws / "crates/vendored/LICENSE", f"Apache License Version 2.0. {name}'s vendored.")
                if ws != src:
                    write(ws / "LICENSE", "Permission is hereby granted, free of charge. ruff's, in ty's source.")
            env = out / "bun/envs/abc/node_modules"
            for name, licence, files in [("typescript", "Apache-2.0", {"LICENSE": "Apache License Version 2.0. TypeScript."}),
                                         ("@typescript/typescript-darwin-arm64", "Apache-2.0", {"LICENSE": "Apache License Version 2.0. TypeScript.", "NOTICE.txt": "tsc's notice"}),
                                         ("@biomejs/biome", "MIT OR Apache-2.0", {"LICENSE-APACHE": "Apache License Version 2.0. Biome.", "LICENSE-MIT": "Permission is hereby granted, free of charge. Biome.", "ROME-LICENSE-MIT": "Permission is hereby granted, free of charge. Rome."}),
                                         ("@biomejs/cli-darwin-arm64", "MIT OR Apache-2.0", {}), ("csstype", "MIT", {"LICENSE": "Permission is hereby granted, free of charge. csstype."})]:
                write(env / name / "package.json", json.dumps({"name": name, "version": "1.0.0", "license": licence}))
                for f, text in files.items():
                    write(env / name / f, text)
        return subprocess.run(["python3", "-I", str(HERE / "notices.py"), str(out), "0.1.0", str(meta), *kernel_lock], cwd=t, capture_output=True, text=True)

    def test_every_executable_and_the_window_is_named(self):
        text = self.run_notices()
        for want in ["bin/taji-tailscale", "bin/taji-robinhood-window", "bin/uv", "bin/bun", "bin/taji-mcp.js", "Taji.app (the window)", "(bin/taji)",
                     "example.com/gomod v1.2.3", "go1.27.4", "tokio 1.0.0", "uv 0.14.0", "winpkg 1.0.0",
                     "serde 1.0.0"]:
            self.assertIn(want, text)
        for binary in PLUGINS:
            self.assertIn(binary, text)

    def test_a_bundle_of_taji_code_alone_and_its_declarations_are_named_under_notice(self):
        write(self.tmp / "meta/taji-process.json", json.dumps({"inputs": {"packages/taji-ts/boot.ts": {}, "packages/taji-ts/index.ts": {}}}))
        write(self.tmp / "out/bin/taji-process.d.ts", "export declare const now: () => number;\n")
        head = self.run_notices().split("=" * 79)[0]
        self.assertIn("bin/taji-process.js, bin/taji-process.d.ts (Taji's code alone", head)
        self.assertNotIn("bin/taji-mcp.js", head)
        # As `stage.sh check` reads a bin/ file's name.
        for f in ["taji-process.js", "taji-process.d.ts"]:
            self.assertRegex(head, rf"bin/{re.escape(f)}([,) ]|$)")

    def test_the_touch_id_helper_is_named_under_notice(self):
        write(self.tmp / "out/bin/taji-unlock", "x")
        self.assertRegex(self.run_notices().split("=" * 79)[0], r"bin/taji-unlock([,) ]|$)")

    def test_the_rustc_bundle_carries_rust_llvm_and_the_crates_compiled_into_a_module(self):
        text = self.run_notices_with(rustc=True)
        # As `stage.sh check` reads a bin/ file's name.
        self.assertRegex(text, r"bin/taji-rustc([,) ]|$)")
        for want in [rf"  Rust {re.escape(CHANNEL)}'s toolchain files[^\n]*\(bin/taji-rustc\)\n",
                     r"Copyright \(c\) The Rust Project Contributors",
                     rf"Rust {re.escape(CHANNEL)}'s aarch64-apple-darwin toolchain, unmodified",
                     r"Apache-2\.0 WITH LLVM-exception AND NCSA\n\n  LLVM [^\n]*\(bin/taji-rustc\)\n",
                     r"  lld, LLVM [^\n]*\(bin/taji-rustc\)\n", r"University of Illinois at Urbana-Champaign",
                     r"  compiler_builtins [^\n]*\(bin/taji-rustc\)\n", r"The compiler-builtins crate is available",
                     r"  libm 0\.2\.16 \(bin/taji, bin/taji-rustc,", r"  dlmalloc [\d.]+ \(bin/taji-rustc\)\n",
                     r"  cfg-if [\d.]+ \(bin/taji-rustc\)\n", r"share/doc/rust/COPYRIGHT\.html"]:
            self.assertRegex(text, want)
        doc = self.tmp / "out/bin/taji-rustc/share/doc/rust"
        for f in ["COPYRIGHT.html", "COPYRIGHT-library.html", "licenses/MIT.txt"]:
            self.assertEqual((doc / f).read_text(), f"the toolchain's {f}")
        self.assertFalse((doc / "README.md").exists())

    def test_a_tree_without_the_bundle_names_none_of_it(self):
        text = self.run_notices()
        self.assertNotIn("bin/taji-rustc", text)
        self.assertNotIn("LLVM Exceptions", text)

    def test_the_bundle_without_the_toolchains_own_notices_fails_and_names_what_is_missing(self):
        for missing, gone in [("COPYRIGHT.html", "COPYRIGHT.html"), ("COPYRIGHT-library.html", "COPYRIGHT-library.html"),
                              ("licenses/", "licenses/MIT.txt")]:
            with self.subTest(missing=missing):
                for d in ["out", "meta"]:
                    shutil.rmtree(self.tmp / d, ignore_errors=True)
                done = self.stage(rustc=True, rust_doc=[f for f in RUST_DOC if f != gone])
                self.assertNotEqual(done.returncode, 0)
                self.assertIn(f"rust-doc has no {missing}: stage.sh copies the pinned toolchain's share/doc/rust there", done.stderr)
                self.assertNotIn("Traceback", done.stderr)

    def test_a_toolchain_channel_that_drifts_from_the_rows_fails_and_is_named(self):
        done = self.stage(rustc=True, channel="9.9.9")
        self.assertNotEqual(done.returncode, 0)
        self.assertIn("rust-toolchain.toml", done.stderr)
        self.assertIn("rust 9.9.9", done.stderr)

    def test_an_sdk_crate_that_drifts_from_its_row_fails_and_is_named(self):
        drifted = {e["crate"]: "9.9.9" if e["crate"] == "dlmalloc" else e["version"] for e in RUSTC_ROWS if e["crate"] != "rust"}
        done = self.stage(rustc=True, sdk_versions=drifted)
        self.assertNotEqual(done.returncode, 0)
        self.assertIn("substrate/taji-sdk/Cargo.lock", done.stderr)
        self.assertIn("dlmalloc 9.9.9", done.stderr)

    def test_bun_carries_its_revision_webkit_and_a_relink_statement(self):
        text = self.run_notices()
        for want in ["1.4.4+abcdef123", "d6375c72affe0f70", "relink", "Bun itself is MIT-licensed."]:
            self.assertIn(want, text)
        self.assertIn("  Bun 1.4.4+abcdef123 (bin/bun)\n", text)
        self.assertNotRegex(text, r"  Bun 1\.4\.4\+abcdef123 \([^)]*\.js")

    def test_the_checkers_listings_sources_and_packages_are_named_under_each_checker(self):
        text = self.run_notices_with(checkers=True)
        for name, version in CHECKERS.items():
            self.assertRegex(text, rf"  memchr 2\.0\.0 \([^)]*checkers/{name}[,)]")
            self.assertRegex(text, rf"  {name} {re.escape(version)} \(checkers/{name}\)\n")
            self.assertRegex(text, rf"  {name} {re.escape(version)} \({'ruff/' if name == 'ty' else ''}crates/vendored\) \(checkers/{name}\)\n")
        self.assertIn("ruff's, in ty's source", text)
        self.assertRegex(text, r"  ty 1\.5\.0 \(ruff\) \(checkers/ty\)\n")
        # A crate given the SPDX template, carried by its row under the checker its listing is for.
        self.assertRegex(text, r"  boa_ast 0\.22\.0 \(checkers/biome\)\n")
        self.assertRegex(text, r"  seahash 4\.1\.0 \(bin/uv, checkers/ruff, checkers/ty\)\n")
        for package, binary in [("typescript", "tsc"), ("@typescript/typescript-darwin-arm64", "tsc"), ("csstype", "tsc"),
                                ("@biomejs/biome", "biome"), ("@biomejs/cli-darwin-arm64", "biome")]:
            self.assertIn(f"  {package} 1.0.0 (checkers/{binary})\n", text)
        for want in ["tsc's notice", "Biome.", "Rome."]:
            self.assertIn(want, text)

    def test_each_checkers_notices_are_off_the_version_the_package_carries(self):
        npm = json.loads((ROOT / "engine/crates/taji-host/checkers/package.json").read_text())["dependencies"]
        pypi = dict(re.findall(r"^(\w+)==(\S+)", (ROOT / "substrate/taji-python/checkers.lock").read_text(), re.M))
        self.assertEqual(CHECKERS, {"ruff": pypi["ruff"], "ty": pypi["ty"], "biome": npm["@biomejs/biome"]})

    def test_a_checker_crate_that_drifts_from_its_row_fails_and_is_named(self):
        src = self.tmp / f"meta/checkers/biome-{CHECKERS['biome']}"
        self.stage(checkers=True)
        write(src / "Cargo.lock", lock({e["crate"]: "9.9.9" if e["crate"] == "boa_ast" else e["version"] for e in MANIFEST
                                        if "checkers/biome" in e.get("binaries", [])}))
        shutil.rmtree(self.tmp / "out")
        done = self.stage()
        self.assertNotEqual(done.returncode, 0)
        self.assertIn(f"checkers/biome-{CHECKERS['biome']}/Cargo.lock has boa_ast 9.9.9", done.stderr)

    def test_uv_in_tree_licences_are_named_and_its_test_fixtures_are_not(self):
        text = self.run_notices()
        self.assertIn("uv 0.14.0 (crates/uv-pep440)", text)
        self.assertNotIn("a test fixture's", text)

    def test_duckdb_and_openssl_notices_are_appended_to_the_kernel(self):
        text = self.run_notices()
        for want in ["Copyright 2021-2026 Stichting DuckDB Foundation", "zstd (DuckDB", "OpenSSL 4.1.0", "Apache License"]:
            self.assertIn(want, text)
        self.assertRegex(text, r"DuckDB v[\d.]+ \(bin/taji\)")

    def test_apache_notice_files_ship_from_the_manifest_npm_go_and_uv(self):
        text = self.run_notices()
        for want in ["Apache Arrow\nCopyright", "This product includes software developed at\nThe Apache Software Foundation",
                     "Apache Arrow Object Store", "winpkg notice", "gomod notice", "pep440 notice"]:
            self.assertIn(want, text)
        self.assertRegex(text, r"NOTICE[^\n]*\n\n  Apache Arrow's NOTICE[^\n]*\(bin/taji\)")

    def test_in_tree_third_party_files_ship_with_their_licences(self):
        text = self.run_notices()
        for want in ["Copyright (c) 2023 shadcn", "AgentbaseAI Inc.",
                     "Himanshu Aggarwal", "HatScripts", "Jeroen Bouma",
                     "Lucide Icons and Contributors", "Anthropic, PBC", "Apache License"]:
            self.assertIn(want, text)

    def test_a_crate_version_that_drifts_from_the_manifest_fails_and_is_named(self):
        done = self.stage(versions={e["crate"]: "9.9.9" if e["crate"] == "duckdb" else e["version"] for e in MANIFEST})
        self.assertNotEqual(done.returncode, 0)
        self.assertIn("duckdb", done.stderr)
        self.assertIn("9.9.9", done.stderr)

    def test_the_manifest_matches_this_trees_cargo_locks(self):
        locks = {"bin/taji": ROOT / "Cargo.lock", "plugins/taji-gex/taji-gex": ROOT / "plugins/taji-gex/Cargo.lock",
                 "bin/taji-rustc": ROOT / "substrate/taji-sdk/Cargo.lock"}
        for row in MANIFEST:
            for binary in row.get("binaries", ["bin/taji"]):
                # bin/uv's and each checker's lock is the release source stage.sh fetches, not this tree's.
                if binary == "bin/uv" or binary.startswith("checkers/"):
                    continue
                with self.subTest(crate=row["crate"], binary=binary):
                    if row["crate"] == "rust":
                        self.assertIn(f'\nchannel = "{row['version']}"\n', (ROOT / "rust-toolchain.toml").read_text())
                    else:
                        self.assertIn(f'name = "{row['crate']}"\nversion = "{row['version']}"\n', locks[binary].read_text())

    def test_a_kernel_lock_given_is_the_one_its_rows_are_held_to(self):
        rows = {e["crate"]: e["version"] for e in TAJI_ROWS}
        drifted = {**rows, "duckdb": "9.9.9"}
        theirs = write(self.tmp / "composer/Cargo.lock", lock(rows))
        done = self.stage(versions=drifted, kernel_lock=[str(theirs)])
        self.assertEqual(done.returncode, 0, done.stderr)
        theirs.write_text(lock(drifted))
        done = self.stage(kernel_lock=[str(theirs)])
        self.assertNotEqual(done.returncode, 0)
        self.assertIn(str(theirs), done.stderr)

    def test_a_crate_gone_from_the_lock_fails(self):
        done = self.stage(versions={e["crate"]: e["version"] for e in MANIFEST if e["crate"] != "openssl-src"})
        self.assertNotEqual(done.returncode, 0)
        self.assertIn("openssl-src", done.stderr)

    def test_a_vendored_file_that_differs_from_its_hash_fails(self):
        spec = importlib.util.spec_from_file_location("notices_under_test", HERE / "notices.py")
        mod = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(mod)
        root = self.tmp / "vendored"
        write(root / "manifest.json", json.dumps([{**MANIFEST[0], "file": "x", "sha256": "0" * 64}]))
        write(root / "x", "changed")
        with self.assertRaises(SystemExit) as raised:
            mod.vendored({}, {"bin/taji": ("Cargo.lock", mod.versions(lock({MANIFEST[0]["crate"]: MANIFEST[0]["version"]})))}, root)
        self.assertIn("x", str(raised.exception))

    def test_template_text_in_a_third_party_block_fails_unless_the_manifest_carries_the_crate(self):
        template = {"licenses": [{"id": "MIT", "text": "Copyright (c) <year> <copyright holders>", "used_by": [
            {"crate": {"name": "bare", "version": "1.0.0", "source": "registry+https://crates.io"}},
            {"crate": {"name": "duckdb", "version": "1.20001.0", "source": "registry+https://crates.io"}}]}]}
        done = self.stage(rust=template)
        self.assertNotEqual(done.returncode, 0)
        self.assertIn("bare 1.0.0", done.stderr)
        self.assertNotIn("duckdb 1.20001.0", done.stderr)
        template["licenses"][0]["used_by"].pop(0)
        self.assertNotIn("<copyright holders>", self.run_notices(rust=template))

    def test_a_uv_crate_the_manifest_carries_is_held_to_uvs_lock_and_named_under_bin_uv(self):
        row = next(e for e in UV_ROWS if e not in TAJI_ROWS)
        template = {"licenses": [{"id": "MIT", "text": "Copyright (c) <year> <copyright holders>", "used_by": [
            {"crate": {"name": row["crate"], "version": row["version"], "source": "registry+https://crates.io"}}]}]}
        text = self.run_notices(uv=template)
        self.assertRegex(text, rf"  {row['name']} \(bin/uv\)")
        both = next(e for e in UV_ROWS if e in TAJI_ROWS)
        self.assertRegex(text, rf"  {both['name']} \(bin/taji, bin/uv[,)]")
        done = self.stage(uv=template, uv_versions={e["crate"]: "9.9.9" if e is row else e["version"] for e in UV_ROWS})
        self.assertNotEqual(done.returncode, 0)
        self.assertIn("uv-0.14.0/Cargo.lock", done.stderr)
        self.assertIn("9.9.9", done.stderr)

    def test_taji_own_crates_may_carry_template_text(self):
        own = {"licenses": [{"id": "Apache-2.0", "text": "Copyright [yyyy] [name of copyright owner]", "used_by": [
            {"crate": {"name": "taji", "version": "0.1.0", "source": None}}]}]}
        self.assertNotIn("taji 0.1.0", self.run_notices(rust=own))


class Check(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp())
        self.addCleanup(subprocess.run, ["rm", "-rf", str(self.tmp)])

    def check(self, bins, notices):
        for f in ["NOTICE", "LICENSE-APACHE"]:
            write(self.tmp / f, "x")
        write(self.tmp / "THIRD_PARTY_NOTICES", notices)
        # The Python runtime's notices, which `check` wants on every tree (stage_check_test.py covers them).
        for f in ["THIRD-PARTY.md", "licenses/CPython-incorporated.txt", "licenses/curl_cffi-NOTICES.txt", "licenses/libiconv-SOURCE",
                  *(f"licenses/LICENSE.{n}.txt" for n in ("libffi", "expat", "mpdecimal", "zstd", "openssl-3"))]:
            write(self.tmp / "python" / f, "x")
        write(self.tmp / "python/licenses/LGPL-2.1.txt", "GNU LESSER GENERAL PUBLIC LICENSE")
        for b in bins:
            write(self.tmp / "bin" / b, "x")
        # The carried checkers, which `check` wants on every tree (stage_check_test.py covers them).
        sha = lambda path: hashlib.sha256((ROOT / path).read_bytes()).hexdigest()
        py, bun = f"python/envs/{sha('substrate/taji-python/checkers.lock')}/bin", f"bun/envs/{sha('engine/crates/taji-host/checkers/bun.lock')}/node_modules"
        for f in [f"{py}/ruff", f"{py}/ty", f"{bun}/@biomejs/cli-linux-x64/biome", f"{bun}/@typescript/typescript-linux-x64/lib/tsc"]:
            write(self.tmp / f, "x")
        with open(self.tmp / "THIRD_PARTY_NOTICES", "a") as out:
            out.write("  c 1 (checkers/ruff, checkers/ty, checkers/biome, checkers/tsc)\n")
        return subprocess.run(["bash", str(HERE / "stage.sh"), "check", str(self.tmp)], capture_output=True, text=True)

    def test_a_full_tree_passes(self):
        done = self.check(["taji", "taji-tailscale", "uv.exe"], "  a 1 (bin/taji (its page), bin/taji-tailscale)\n  b (bin/uv)\n  Taji.app (the window)\n")
        self.assertEqual(done.returncode, 0, done.stderr)

    def test_a_bin_file_no_block_names_fails_and_is_named(self):
        done = self.check(["taji", "uv"], "  a 1 (bin/taji)\n  Taji.app (the window)\n")
        self.assertEqual(done.returncode, 1)
        self.assertIn("bin/uv", done.stderr)
        self.assertNotIn("bin/taji ", done.stderr)

    def test_a_longer_name_does_not_stand_for_a_shorter_one(self):
        done = self.check(["taji"], "  a 1 (bin/taji-mcp)\n  Taji.app (the window)\n")
        self.assertEqual(done.returncode, 1)

    def test_the_window_unnamed_fails(self):
        done = self.check(["taji"], "  a 1 (bin/taji)\n")
        self.assertEqual(done.returncode, 1)
        self.assertIn("Taji.app (the window)", done.stderr)


if __name__ == "__main__":
    unittest.main()
