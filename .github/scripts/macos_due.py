"""When platforms.yml may ask for a Mac. Dispatched: whether it must run test-macos, as a `due=true|false` line for
$GITHUB_OUTPUT. Nightly: ends once no release is running.

A dispatch need not when its last run on the commit passed, or on an ancestor since which only the version, its tools
(src/made.rs) and CHANGELOG.md changed: GitHub's Macs are scarce and the job is a release's longest. GH_TOKEN and REPO
name what `gh` reads.
"""

import json
import os
import re
import subprocess
import sys
import time

VERSIONED = ("Cargo.toml", "Cargo.lock", "package.json", "agent/package.json")


def git(*args):
    return subprocess.run(("git", *args), check=True, capture_output=True, text=True).stdout


def version(commit):
    return re.search(r'(?m)^version = "(.*)"$', git("show", f"{commit}:Cargo.toml"))[1]


def only_the_version_changed(base, head):
    left = ("CHANGELOG.md", f"engine/crates/taji/tests/fixtures/made/{version(head)}/")
    changed = [path for path in git("diff", "--name-only", base, head).splitlines() if not path.startswith(left)]
    if not set(changed) <= set(VERSIONED):
        return False
    old, new = f'"{version(base)}"', f'"{version(head)}"'
    for path in changed:
        before, after = (git("show", f"{commit}:{path}").splitlines() for commit in (base, head))
        if len(before) != len(after) or any(a != b and a.replace(old, new) != b for a, b in zip(before, after)):
            return False
    return True


def tested(verdict):
    """The commit whose pass of test-macos stands for HEAD's, or None. A failure on a later one outweighs it."""
    for commit in git("rev-list", "--first-parent", "HEAD").splitlines():
        if not only_the_version_changed(commit, "HEAD"):
            return None
        passed = verdict(commit)
        if passed is not None:
            return commit if passed else None


def gh(path):
    return json.loads(subprocess.run(("gh", "api", f"repos/{os.environ['REPO']}/actions/{path}"), check=True, capture_output=True, text=True).stdout)


def test_macos(commit):
    """Whether test-macos last passed on the commit; None where it never finished. A run that failed for a package's lack
    of a Mac says nothing of the tests, so each job is read, newest attempt first."""
    for run in gh(f"workflows/platforms.yml/runs?head_sha={commit}&per_page=100")["workflow_runs"]:
        if run["head_repository"]["full_name"] != os.environ["REPO"]:
            continue
        for attempt in range(run["run_attempt"], 0, -1):
            for job in gh(f"runs/{run['id']}/attempts/{attempt}/jobs?per_page=100")["jobs"]:
                if job["name"] == "test-macos" and job["conclusion"] in ("success", "failure", "timed_out"):
                    return job["conclusion"] == "success"


def releasing():
    return any(run["status"] != "completed" for run in gh("workflows/release.yml/runs?per_page=20")["workflow_runs"])


def wait_out(releasing, pause):
    """Ends at the second look in a row that finds no release: retry.yml restarts one that got no Mac seconds after it ended."""
    idle = 0
    while (idle := 0 if releasing() else idle + 1) < 2:
        pause()


if __name__ == "__main__":
    if os.environ["GITHUB_EVENT_NAME"] == "schedule":
        wait_out(releasing, lambda: time.sleep(60))
        sys.exit()
    commit = tested(test_macos)
    print(f"test-macos passed on {commit}" if commit else "no pass of test-macos stands for this commit", file=sys.stderr)
    print(f"due={'false' if commit else 'true'}")
