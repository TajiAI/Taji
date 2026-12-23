"""Whether a dispatched platforms.yml must run test-macos, as a `due=true|false` line for $GITHUB_OUTPUT.

It need not when the commit passed it, or an ancestor did and only the version and CHANGELOG.md changed since: GitHub's
Macs are scarce and the job is a release's longest. GH_TOKEN and REPO name what `gh` reads.
"""

import json
import os
import re
import subprocess
import sys

VERSIONED = ("Cargo.toml", "Cargo.lock", "package.json", "agent/package.json")


def git(*args):
    return subprocess.run(("git", *args), check=True, capture_output=True, text=True).stdout


def version(commit):
    return re.search(r'(?m)^version = "(.*)"$', git("show", f"{commit}:Cargo.toml"))[1]


def only_the_version_changed(base, head):
    changed = [path for path in git("diff", "--name-only", base, head).splitlines() if path != "CHANGELOG.md"]
    if not set(changed) <= set(VERSIONED):
        return False
    old, new = f'"{version(base)}"', f'"{version(head)}"'
    for path in changed:
        before, after = (git("show", f"{commit}:{path}").splitlines() for commit in (base, head))
        if len(before) != len(after) or any(a != b and a.replace(old, new) != b for a, b in zip(before, after)):
            return False
    return True


def tested(passed):
    """The newest commit whose pass of test-macos stands for HEAD's, or None."""
    for commit in git("rev-list", "--first-parent", "HEAD").splitlines():
        if not only_the_version_changed(commit, "HEAD"):
            return None
        if passed(commit):
            return commit


def gh(path):
    return json.loads(subprocess.run(("gh", "api", f"repos/{os.environ['REPO']}/actions/{path}"), check=True, capture_output=True, text=True).stdout)


def passed_test_macos(commit):
    # Whatever the run came to: a package that found no Mac fails it, and says nothing of the tests.
    runs = gh(f"workflows/platforms.yml/runs?head_sha={commit}&per_page=100")["workflow_runs"]
    return any(
        job["name"] == "test-macos" and job["conclusion"] == "success"
        for run in runs
        if run["head_repository"]["full_name"] == os.environ["REPO"]
        for job in gh(f"runs/{run['id']}/jobs?filter=all&per_page=100")["jobs"]
    )


if __name__ == "__main__":
    commit = tested(passed_test_macos)
    print(f"test-macos passed on {commit}" if commit else "no pass of test-macos stands for this commit", file=sys.stderr)
    print(f"due={'false' if commit else 'true'}")
