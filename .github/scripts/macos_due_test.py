import importlib.util
import os
import subprocess
import tempfile
import unittest

spec = importlib.util.spec_from_file_location("macos_due", os.path.join(os.path.dirname(os.path.abspath(__file__)), "macos_due.py"))
macos_due = importlib.util.module_from_spec(spec)
spec.loader.exec_module(macos_due)

LOCK = '[[package]]\nname = "taji"\nversion = "{0}"\n\n[[package]]\nname = "dep"\nversion = "{1}"\nchecksum = "{2}"\n'


class Due(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        self.addCleanup(self.dir.cleanup)
        self.addCleanup(os.chdir, os.getcwd())
        os.chdir(self.dir.name)
        self.git("init", "-q", "-b", "main")
        self.tested = self.commit("0.5.1")

    def git(self, *args):
        identity = ("-c", "user.name=t", "-c", "user.email=t@localhost", "-c", "commit.gpgsign=false")
        return subprocess.run(("git", *identity, *args), check=True, capture_output=True, text=True).stdout.strip()

    def commit(self, version, dep="0.5.1", checksum="a", **files):
        files = {
            "Cargo.toml": f'[workspace.package]\nversion = "{version}"\n',
            "Cargo.lock": LOCK.format(version, dep, checksum),
            "package.json": f'{{\n  "version": "{version}",\n  "private": true\n}}\n',
            "CHANGELOG.md": f"## [{version}]\n",
        } | {name.replace("__", "."): text for name, text in files.items()}
        for name, text in files.items():
            with open(name, "w") as f:
                f.write(text)
        self.git("add", "-A")
        self.git("commit", "-q", "--allow-empty", "-m", version)
        return self.git("rev-parse", "HEAD")

    def due(self, *passed):
        return macos_due.tested(lambda sha: sha in passed) is None

    def test_a_version_commit_after_a_tested_one_is_not_due(self):
        self.commit("0.5.2")
        self.assertFalse(self.due(self.tested))

    def test_a_tested_commit_is_not_due(self):
        self.assertFalse(self.due(self.tested))

    def test_an_untested_commit_is_due(self):
        self.commit("0.5.2")
        self.assertTrue(self.due())

    def test_any_other_change_since_is_due(self):
        for change in (
            {"lib__rs": "fn main() {}\n"},
            {"dep": "0.5.2", "checksum": "b"},
            {"package__json": '{\n  "version": "0.5.2",\n  "private": false\n}\n'},
            {"Cargo__toml": '[workspace.package]\nversion = "0.5.2"\nedition = "2024"\n'},
        ):
            with self.subTest(change=change):
                self.git("reset", "-q", "--hard", self.tested)
                self.commit("0.5.2", **change)
                self.assertTrue(self.due(self.tested))

    def test_a_change_under_a_version_commit_is_due(self):
        self.commit("0.5.1", lib__rs="fn main() {}\n")
        self.commit("0.5.2")
        self.assertTrue(self.due(self.tested))


if __name__ == "__main__":
    unittest.main()
