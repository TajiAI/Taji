#!/usr/bin/env python3
"""notices.py's output over fake inputs, and `stage.sh check` over fake trees, no build: `python3 notices_test.py`."""
import importlib.util, json, os, shutil, subprocess, tempfile, unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
MANIFEST = json.loads((HERE / "notices/manifest.json").read_text())
UV_ROWS = [e for e in MANIFEST if "bin/uv" in e.get("binaries", [])]
TAJI_ROWS = [e for e in MANIFEST if "bin/taji" in e.get("binaries", ["bin/taji"])]
PLUGINS = sorted({b for e in MANIFEST for b in e.get("binaries", []) if b.startswith("plugins/")})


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
        done = self.stage(rust, versions, uv)
        self.assertEqual(done.returncode, 0, done.stderr)
        return (self.tmp / "out/THIRD_PARTY_NOTICES").read_text()

    def stage(self, rust=None, versions=None, uv=None, uv_versions=None):
        t = self.tmp
        out, meta = t / "out", t / "meta"
        (out / "bin").mkdir(parents=True, exist_ok=True)
        (t / "window").mkdir(exist_ok=True)
        write(meta / "rust.json", json.dumps(rust or crates("serde", "1.0.0", "MIT")))
        write(t / "Cargo.lock", lock(versions or {e["crate"]: e["version"] for e in TAJI_ROWS}))
        write(meta / "uv-0.13.9/Cargo.lock", lock(uv_versions or {e["crate"]: e["version"] for e in UV_ROWS}))
        for binary in PLUGINS:
            plugin = binary.split("/")[1]
            write(meta / f"plugin-{plugin}.json", json.dumps(crates("serde", "1.0.0", "MIT")))
            write(t / "plugins" / plugin / "Cargo.lock", lock({e["crate"]: e["version"] for e in MANIFEST if binary in e.get("binaries", [])}))
        for f in ["LICENSING.md", "LICENSE-APACHE", "ui/src/first/OFL.txt", "ui/src/components/ui/LICENSE",
                  "ui/src/components/assistant-ui/LICENSE", "packages/kit/liquikit/LICENSE", "packages/kit/ui/flags/THIRD-PARTY.md",
                  "engine/crates/taji-trading/assets/listings.LICENSE", "plugins/whatsapp/sidecar/main.ts"]:
            (t / f).parent.mkdir(parents=True, exist_ok=True)
            shutil.copy(ROOT / f, t / f)
        write(meta / "page.json", "{}")
        write(meta / "taji-mcp.json", '{"inputs": {}}')
        write(meta / "bun-LICENSE.md", "Bun itself is MIT-licensed.\n\n## JavaScriptCore\n\nLGPL-2.\n")
        write(meta / "bun.version", "1.4.4+abcdef123\nd6375c72affe0f70\n")
        write(t / "node_modules/.pnpm/winpkg@1.0.0/node_modules/winpkg/package.json", '{"name":"winpkg","version":"1.0.0","license":"MIT"}')
        write(t / "node_modules/.pnpm/winpkg@1.0.0/node_modules/winpkg/LICENSE", "winpkg licence")
        write(t / "node_modules/.pnpm/winpkg@1.0.0/node_modules/winpkg/NOTICE.txt", "winpkg notice: developed at The Apache Software Foundation")
        write(meta / "window.json", json.dumps({"inputs": {"../node_modules/.pnpm/winpkg@1.0.0/node_modules/winpkg/index.js": {}}}))
        write(t / "gomod/LICENSE", "Redistribution and use in source and binary forms. Neither the name of x.")
        write(t / "gomod/NOTICE", "gomod notice: Example Authors")
        write(t / "goroot/LICENSE", "Go Authors. Redistribution and use in source and binary forms. Neither the name of Google.")
        write(meta / "taji-tailscale.go", f"example.com/gomod\tv1.2.3\t{t}/gomod\ngo\tgo1.27.4\t{t}/goroot\n")
        write(meta / "uv.json", json.dumps(uv or crates("tokio", "1.0.0", "MIT")))
        write(meta / "uv-0.13.9/LICENSE-MIT", "Permission is hereby granted, free of charge. Astral.")
        write(meta / "uv-0.13.9/LICENSE-APACHE", "Apache License Version 2.0. Astral.")
        write(meta / "uv-0.13.9/crates/uv-pep440/License-BSD", "Redistribution and use in source and binary forms. PyPA.")
        write(meta / "uv-0.13.9/crates/uv-pep440/NOTICE", "pep440 notice: PyPA")
        write(meta / "uv-0.13.9/crates/uv-pep440/tests/LICENSE", "a test fixture's")
        return subprocess.run(["python3", "-I", str(HERE / "notices.py"), str(out), "0.1.0", str(meta)], cwd=t, capture_output=True, text=True)

    def test_every_executable_and_the_window_is_named(self):
        text = self.run_notices()
        for want in ["bin/taji-tailscale", "bin/uv", "bin/taji-mcp", "Taji.app (the window)", "(bin/taji)",
                     "example.com/gomod v1.2.3", "go1.27.4", "tokio 1.0.0", "uv 0.13.9", "winpkg 1.0.0",
                     "serde 1.0.0"]:
            self.assertIn(want, text)
        for binary in PLUGINS:
            self.assertIn(binary, text)

    def test_bun_carries_its_revision_webkit_and_a_relink_statement(self):
        text = self.run_notices()
        for want in ["1.4.4+abcdef123", "d6375c72affe0f70", "relink", "Bun itself is MIT-licensed."]:
            self.assertIn(want, text)

    def test_uv_in_tree_licences_are_named_and_its_test_fixtures_are_not(self):
        text = self.run_notices()
        self.assertIn("uv 0.13.9 (crates/uv-pep440)", text)
        self.assertNotIn("a test fixture's", text)

    def test_v8_duckdb_and_openssl_notices_are_appended_to_the_kernel(self):
        text = self.run_notices()
        for want in ["Copyright 2014, the V8 project authors", "v8 152.2.0 (the crate)", "abseil-cpp", "icu ",
                     "Copyright 2021-2026 Stichting DuckDB Foundation", "zstd (DuckDB", "OpenSSL 3.6.3", "Apache License"]:
            self.assertIn(want, text)
        self.assertRegex(text, r"V8 \(denoland/v8 \w+\) \(bin/taji\)")

    def test_apache_notice_files_ship_from_the_manifest_npm_go_and_uv(self):
        text = self.run_notices()
        for want in ["Apache Arrow\nCopyright", "This product includes software developed at\nThe Apache Software Foundation",
                     "Apache Arrow Object Store", "winpkg notice", "gomod notice", "pep440 notice"]:
            self.assertIn(want, text)
        self.assertRegex(text, r"NOTICE[^\n]*\n\n  Apache Arrow's NOTICE[^\n]*\(bin/taji\)")

    def test_in_tree_third_party_files_ship_with_their_licences(self):
        text = self.run_notices()
        for want in ["SIL Open Font License", "EB Garamond Project Authors", "Copyright (c) 2023 shadcn", "AgentbaseAI Inc.",
                     "Himanshu Aggarwal", "HatScripts", "Jeroen Bouma", "Copyright (c) 2026 OpenClaw Foundation",
                     "Lucide Icons and Contributors", "Anthropic, PBC", "Apache License"]:
            self.assertIn(want, text)
        self.assertRegex(text, r"OpenClaw[^\n]*\(bin/taji-whatsapp\)")
        self.assertNotIn("// ", text.split("OpenClaw Foundation")[1].split("SOFTWARE.")[0])

    def test_a_crate_version_that_drifts_from_the_manifest_fails_and_is_named(self):
        done = self.stage(versions={e["crate"]: "9.9.9" if e["crate"] == "v8" else e["version"] for e in MANIFEST})
        self.assertNotEqual(done.returncode, 0)
        self.assertIn("v8", done.stderr)
        self.assertIn("9.9.9", done.stderr)

    def test_the_manifest_matches_this_trees_cargo_locks(self):
        locks = {"bin/taji": ROOT / "Cargo.lock", "plugins/taji-gex/taji-gex": ROOT / "plugins/taji-gex/Cargo.lock"}
        for row in MANIFEST:
            for binary in row.get("binaries", ["bin/taji"]):
                # bin/uv's lock is the uv release tree stage.sh fetches, not this tree's.
                if binary == "bin/uv":
                    continue
                with self.subTest(crate=row["crate"], binary=binary):
                    self.assertIn(f'name = "{row['crate']}"\nversion = "{row['version']}"\n', locks[binary].read_text())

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
            mod.vendored({}, {"bin/taji": ("Cargo.lock", lock({MANIFEST[0]["crate"]: MANIFEST[0]["version"]}))}, root)
        self.assertIn("x", str(raised.exception))

    def test_template_text_in_a_third_party_block_fails_unless_the_manifest_carries_the_crate(self):
        template = {"licenses": [{"id": "MIT", "text": "Copyright (c) <year> <copyright holders>", "used_by": [
            {"crate": {"name": "bare", "version": "1.0.0", "source": "registry+https://crates.io"}},
            {"crate": {"name": "v8", "version": "152.2.0", "source": "registry+https://crates.io"}}]}]}
        done = self.stage(rust=template)
        self.assertNotEqual(done.returncode, 0)
        self.assertIn("bare 1.0.0", done.stderr)
        self.assertNotIn("v8 152.2.0", done.stderr)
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
        self.assertIn("uv-0.13.9/Cargo.lock", done.stderr)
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
