#!/usr/bin/env python3
"""`stage.sh check` on staged trees that miss a notice (the Python runtime's, a bundled plugin's) or a carried checker,
or hold a program importing the VC++ redistributable, and `stage.sh kernel`
on the kernel a composer names (needs cargo): `python3 stage_check_test.py`."""
import hashlib, os, shutil, subprocess, tempfile, unittest

HERE = os.path.dirname(os.path.abspath(__file__))
STAGE = os.path.join(HERE, "stage.sh")
ROOT = os.path.abspath(os.path.join(HERE, "../../../.."))

TOP = ["NOTICE", "LICENSE-APACHE", "THIRD_PARTY_NOTICES"]
EVERY_OS = ["python/THIRD-PARTY.md", "python/licenses/CPython-incorporated.txt", "python/licenses/curl_cffi-NOTICES.txt"]
# Each checker a write runs, in the environment named by its lock's sha256, as the kernel names it.
sha = lambda path: hashlib.sha256(open(os.path.join(ROOT, path), "rb").read()).hexdigest()
PY_ENV = f"python/envs/{sha('substrate/taji-python/checkers.lock')}/bin"
BUN_ENV = f"bun/envs/{sha('engine/crates/taji-host/checkers/bun.lock')}/node_modules"
CHECKERS = {"ruff": f"{PY_ENV}/ruff", "ty": f"{PY_ENV}/ty", "biome": f"{BUN_ENV}/@biomejs/cli-darwin-arm64/biome",
            "tsc": f"{BUN_ENV}/@typescript/typescript-darwin-arm64/lib/tsc"}
UNIX = [
    "python/licenses/LGPL-2.1.txt", "python/licenses/libiconv-SOURCE",
    *(f"python/licenses/LICENSE.{n}.txt" for n in ("libffi", "expat", "mpdecimal", "zstd", "openssl-3")),
]


def tree(root, files, kernel):
    for f in TOP + files + list(CHECKERS.values()):
        os.makedirs(os.path.dirname(os.path.join(root, f)), exist_ok=True)
        with open(os.path.join(root, f), "w") as out:
            out.write("GNU LESSER GENERAL PUBLIC LICENSE\n" if f.endswith("LGPL-2.1.txt") else "text\n")
    # `check` also wants every bin/ file and the window named in the notices.
    with open(os.path.join(root, "THIRD_PARTY_NOTICES"), "w") as out:
        out.write(f"  a 1 (bin/{kernel.removesuffix('.exe')})\n  Taji.app (the window)\n")
        out.writelines(f"  {name} 1 (checkers/{name})\n" for name in CHECKERS)
    os.makedirs(os.path.join(root, "bin"), exist_ok=True)
    open(os.path.join(root, "bin", kernel), "w").close()


def check(root):
    return subprocess.run(["bash", STAGE, "check", root], capture_output=True, text=True)


class PythonNotices(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp()
        self.addCleanup(shutil.rmtree, self.tmp)

    def staged(self, files, kernel="taji"):
        root = tempfile.mkdtemp(dir=self.tmp)
        tree(root, files, kernel)
        return root

    def test_a_complete_unix_tree_passes(self):
        done = check(self.staged(EVERY_OS + UNIX))
        self.assertEqual(done.returncode, 0, done.stderr)

    def test_a_windows_tree_needs_no_pbs_texts_or_lgpl(self):
        done = check(self.staged(EVERY_OS, kernel="taji.exe"))
        self.assertEqual(done.returncode, 0, done.stderr)

    def test_each_missing_notice_fails_and_is_named(self):
        for missing in EVERY_OS + UNIX:
            with self.subTest(missing):
                root = self.staged([f for f in EVERY_OS + UNIX if f != missing])
                done = check(root)
                self.assertEqual(done.returncode, 1, missing)
                self.assertIn(missing, done.stderr)

    def test_a_windows_tree_still_needs_the_every_os_notices(self):
        for missing in EVERY_OS:
            with self.subTest(missing):
                root = self.staged([f for f in EVERY_OS if f != missing], kernel="taji.exe")
                self.assertEqual(check(root).returncode, 1, missing)

    def test_the_lgpl_file_must_be_the_licence(self):
        root = self.staged(EVERY_OS + UNIX)
        with open(os.path.join(root, "python/licenses/LGPL-2.1.txt"), "w") as f:
            f.write("not it\n")
        self.assertEqual(check(root).returncode, 1)

    def test_a_bundled_plugins_files_must_be_named(self):
        for path in ("plugins/taji-x/taji-x", "plugins/taji-y/ui/index.js"):
            with self.subTest(path):
                root = self.staged(EVERY_OS + UNIX)
                os.makedirs(os.path.dirname(os.path.join(root, path)))
                open(os.path.join(root, path), "w").close()
                done = check(root)
                self.assertEqual(done.returncode, 1, path)
                self.assertIn(path, done.stderr)
                with open(os.path.join(root, "THIRD_PARTY_NOTICES"), "a") as out:
                    out.write(f"  b 2 ({path})\n")
                done = check(root)
                self.assertEqual(done.returncode, 0, done.stderr)

    def test_a_windows_program_of_tajis_importing_the_vc_redistributable_fails_and_is_named(self):
        for path, dll in (("bin/taji.exe", "VCRUNTIME140.dll"), ("plugins/taji-x/taji-x.exe", "MSVCP140.dll")):
            with self.subTest(path):
                root = self.staged(EVERY_OS, kernel="taji.exe")
                os.makedirs(os.path.dirname(os.path.join(root, path)), exist_ok=True)
                with open(os.path.join(root, "THIRD_PARTY_NOTICES"), "a") as out:
                    out.write(f"  b 2 ({path.removesuffix('.exe')})\n")
                with open(os.path.join(root, path), "wb") as out:
                    out.write(b"MZ\0" + dll.encode() + b"\0")
                done = check(root)
                self.assertEqual(done.returncode, 1, path)
                self.assertIn(f"{path} imports the VC++ redistributable", done.stderr)

    def test_a_mac_tree_needs_the_touch_id_helper(self):
        root = self.staged(EVERY_OS + UNIX)
        with open(os.path.join(root, "bin/taji"), "wb") as out:
            out.write(b"\xcf\xfa\xed\xfe")  # thin 64-bit Mach-O
        done = check(root)
        self.assertEqual(done.returncode, 1)
        self.assertIn("bin/taji-unlock is missing", done.stderr)
        open(os.path.join(root, "bin/taji-unlock"), "w").close()
        with open(os.path.join(root, "THIRD_PARTY_NOTICES"), "a") as out:
            out.write("  b 2 (bin/taji-unlock)\n")
        done = check(root)
        self.assertEqual(done.returncode, 0, done.stderr)

    def test_each_carried_checker_and_its_notice_are_required(self):
        for name, path in CHECKERS.items():
            with self.subTest(name):
                root = self.staged(EVERY_OS + UNIX)
                os.remove(os.path.join(root, path))
                done = check(root)
                self.assertEqual(done.returncode, 1)
                self.assertIn(f"is missing: the {name} checker", done.stderr)
                root = self.staged(EVERY_OS + UNIX)
                notices = os.path.join(root, "THIRD_PARTY_NOTICES")
                text = open(notices).read()
                with open(notices, "w") as out:
                    out.write(text.replace(f"  {name} 1 (checkers/{name})\n", ""))
                done = check(root)
                self.assertEqual(done.returncode, 1)
                self.assertIn(f"checkers/{name} is named by no block", done.stderr)

    def test_a_windows_checker_is_its_exe(self):
        root = self.staged(EVERY_OS, kernel="taji.exe")
        os.rename(os.path.join(root, CHECKERS["ruff"]), os.path.join(root, CHECKERS["ruff"] + ".exe"))
        done = check(root)
        self.assertEqual(done.returncode, 0, done.stderr)

    def test_notice_names_the_python_licences(self):
        notice = open(os.path.join(ROOT, "NOTICE")).read()
        self.assertIn("python/THIRD-PARTY.md", notice)
        self.assertIn("python/licenses/", notice)


def kernel(**env):
    keep = {k: v for k, v in os.environ.items() if not k.startswith("TAJI_KERNEL_")}
    return subprocess.run(["bash", STAGE, "kernel"], capture_output=True, text=True, env={**keep, **env})


class Kernel(unittest.TestCase):
    def test_unset_it_is_taji_open(self):
        done = kernel()
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertEqual(done.stdout, "build: -p taji-open\nbinary: taji\nmanifest: engine/crates/taji-open/Cargo.toml\nlock: Cargo.lock\nabout: about.toml\n")

    def test_a_composer_names_the_workspace_and_the_package(self):
        # `echo` stands in for a composer's kernel: a package of a workspace whose binary bears its name.
        manifest = os.path.join(ROOT, "Cargo.toml")
        done = kernel(TAJI_KERNEL_MANIFEST=manifest, TAJI_KERNEL_PACKAGE="echo")
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertEqual(done.stdout, f"build: --manifest-path {manifest} -p echo\nbinary: echo\n"
                         f"manifest: {os.path.join(ROOT, 'plugins/echo/Cargo.toml')}\nlock: {os.path.join(ROOT, 'Cargo.lock')}\n"
                         "about: about.toml, private = { ignore = true }\n")

    def test_half_a_kernel_or_one_that_is_not_there_fails_and_says_why(self):
        manifest = os.path.join(ROOT, "Cargo.toml")
        for env, want in [
            ({"TAJI_KERNEL_MANIFEST": manifest}, "TAJI_KERNEL_PACKAGE names"),
            ({"TAJI_KERNEL_PACKAGE": "echo"}, "TAJI_KERNEL_MANIFEST names"),
            ({"TAJI_KERNEL_MANIFEST": "Cargo.toml", "TAJI_KERNEL_PACKAGE": "echo"}, "not an absolute path"),
            ({"TAJI_KERNEL_MANIFEST": manifest, "TAJI_KERNEL_PACKAGE": "no-such-package"}, "has no package no-such-package"),
            # A member's manifest: cargo resolves it, and the lock the notices need is not beside it.
            ({"TAJI_KERNEL_MANIFEST": os.path.join(ROOT, "plugins/echo/Cargo.toml"), "TAJI_KERNEL_PACKAGE": "echo"}, "not a workspace's Cargo.toml"),
        ]:
            with self.subTest(want):
                done = kernel(**env)
                self.assertEqual(done.returncode, 1, done.stdout)
                self.assertIn(want, done.stderr)

    def test_the_stage_builds_and_notices_what_kernel_resolves(self):
        stage = open(STAGE).read()
        for line in ['"${CARGO[@]}" "${KERNEL[@]}"', 'cp "$OUTDIR/$KERNEL_BIN$EXE" "$DIR/bin/taji$EXE"',
                     '{ printf \'%s\\n\' "$KERNEL_ABOUT"; cat about.toml; } > "$META/about.toml"',
                     '-c "$META/about.toml" -m "$KERNEL_CRATE" --locked --fail -o "$META/rust.json"', '"$META" "$KERNEL_LOCK"']:
            self.assertIn(line, stage)
        # The composer's key is the kernel's alone: about.toml, which uv's, each plugin's and the window helper's listing
        # read, does not hold it.
        self.assertNotIn("private", open(os.path.join(ROOT, "about.toml")).read())
        self.assertEqual(stage.count("-c about.toml"), 3)


if __name__ == "__main__":
    unittest.main()
