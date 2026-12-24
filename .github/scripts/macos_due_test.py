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

    def due(self, *passed, failed=()):
        return macos_due.tested(lambda sha: True if sha in passed else False if sha in failed else None) is None

    def test_a_version_commit_after_a_tested_one_is_not_due(self):
        self.commit("0.5.2")
        self.assertFalse(self.due(self.tested))

    def test_a_tested_commit_is_not_due(self):
        self.assertFalse(self.due(self.tested))

    def test_an_untested_commit_is_due(self):
        self.commit("0.5.2")
        self.assertTrue(self.due())

    def test_a_failure_since_the_pass_is_due(self):
        head = self.commit("0.5.2")
        self.assertTrue(self.due(self.tested, failed=(head,)))

    def test_the_newest_finished_attempt_is_the_verdict(self):
        def answer(path):
            if path.startswith("workflows/"):
                return {"workflow_runs": [run(3, 1, repo="fork/Taji"), run(2, attempts), run(1, 1)]}
            _, number, _, attempt, _ = path.split("?")[0].split("/")
            return {"jobs": [{"name": "test-macos", "conclusion": said.get((int(number), int(attempt)), "cancelled")}]}

        def run(number, attempts, repo="TajiAI/Taji"):
            return {"id": number, "run_attempt": attempts, "head_repository": {"full_name": repo}}

        self.addCleanup(setattr, macos_due, "gh", macos_due.gh)
        self.addCleanup(os.environ.pop, "REPO", None)
        macos_due.gh, os.environ["REPO"] = answer, "TajiAI/Taji"
        for attempts, said, verdict in (
            (1, {(2, 1): "failure", (1, 1): "success"}, False),
            (2, {(2, 1): "success"}, True),
            (1, {(1, 1): "success"}, True),
            (1, {(3, 1): "success"}, None),
        ):
            with self.subTest(said=said):
                self.assertIs(macos_due.test_macos("a"), verdict)

    def test_the_nightly_waits_for_a_release_and_the_retry_that_follows_it(self):
        looks = iter(({"in_progress"}, {"completed", "queued"}, {"completed"}, {"waiting"}, {"completed"}, {"completed"}))
        self.addCleanup(setattr, macos_due, "gh", macos_due.gh)
        macos_due.gh = lambda path: {"workflow_runs": [{"status": status} for status in next(looks)]}
        pauses = []
        macos_due.wait_out(macos_due.releasing, lambda: pauses.append(1))
        self.assertEqual((list(looks), len(pauses)), ([], 5))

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

    def test_a_version_commit_adds_its_own_tools_alone(self):
        for version, due in (("0.5.2", False), ("0.5.1", True)):
            with self.subTest(version=version):
                self.git("reset", "-q", "--hard", self.tested)
                made = f"engine/crates/taji/tests/fixtures/made/{version}"
                os.makedirs(made)
                self.commit("0.5.2", **{f"{made}/view.json": "{}\n"})
                self.assertIs(self.due(self.tested), due)

    def test_a_change_under_a_version_commit_is_due(self):
        self.commit("0.5.1", lib__rs="fn main() {}\n")
        self.commit("0.5.2")
        self.assertTrue(self.due(self.tested))


if __name__ == "__main__":
    unittest.main()
