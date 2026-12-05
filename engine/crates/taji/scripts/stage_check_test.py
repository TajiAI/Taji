#!/usr/bin/env python3
"""`stage.sh check` on staged trees that miss a notice (the Python runtime's, a bundled plugin's): `python3 stage_check_test.py`."""
import os, shutil, subprocess, tempfile, unittest

HERE = os.path.dirname(os.path.abspath(__file__))
STAGE = os.path.join(HERE, "stage.sh")
ROOT = os.path.abspath(os.path.join(HERE, "../../../.."))

TOP = ["NOTICE", "LICENSE-APACHE", "THIRD_PARTY_NOTICES"]
EVERY_OS = ["python/THIRD-PARTY.md", "python/licenses/CPython-incorporated.txt", "python/licenses/curl_cffi-NOTICES.txt"]
UNIX = [
    "python/licenses/LGPL-2.1.txt", "python/licenses/libiconv-SOURCE",
    *(f"python/licenses/LICENSE.{n}.txt" for n in ("libffi", "expat", "mpdecimal", "zstd", "openssl-3")),
]


def tree(root, files, kernel):
    for f in TOP + files:
        os.makedirs(os.path.dirname(os.path.join(root, f)), exist_ok=True)
        with open(os.path.join(root, f), "w") as out:
            out.write("GNU LESSER GENERAL PUBLIC LICENSE\n" if f.endswith("LGPL-2.1.txt") else "text\n")
    # `check` also wants every bin/ file and the window named in the notices.
    with open(os.path.join(root, "THIRD_PARTY_NOTICES"), "w") as out:
        out.write(f"  a 1 (bin/{kernel.removesuffix('.exe')})\n  Taji.app (the window)\n")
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

    def test_notice_names_the_python_licences(self):
        notice = open(os.path.join(ROOT, "NOTICE")).read()
        self.assertIn("python/THIRD-PARTY.md", notice)
        self.assertIn("python/licenses/", notice)


if __name__ == "__main__":
    unittest.main()
