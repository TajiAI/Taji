#!/usr/bin/env python3
"""release.yml keeps the signing keys out of the build, no run: `python3 release_test.py`. A job that runs a
toolchain (whose build scripts and packages are third-party code) holds no environment, id-token or secret, and a job
that holds one runs no toolchain; only a verified tag on main is built, attested on a push alone, and no artifact outlives a
day; the app is notarized and stapled before the image carries it."""
import re, unittest
from pathlib import Path

WORKFLOWS = Path(__file__).resolve().parents[4] / ".github/workflows"
# release.yml's jobs and windows-package.yml's, which builds what windows-sign signs.
WORKFLOW = [WORKFLOWS / "release.yml", WORKFLOWS / "windows-package.yml"]
PACKAGE = Path(__file__).with_name("package.sh")
TOOLCHAIN = re.compile(r"(^|[\s;&|(])(cargo|rustup|pnpm|npm|npx|node|bun|bunx|go|uv|uvx|make)(\s|$)"
                       r"|package\.sh \w+( build)?\s*$")
SETUP = re.compile(r"uses: (jdx/mise-action|astral-sh/setup-uv|actions/setup-\w+)@")
PRIVILEGE = re.compile(r"^\s+environment:|id-token: write|\$\{\{ *secrets\.", re.M)


def jobs():
    bodies = (workflow.read_text().split("\njobs:\n", 1)[1] for workflow in WORKFLOW)
    return {name: job for body in bodies for name, job in re.findall(r"(?ms)^  ([\w-]+):\n(.*?)(?=^  [\w-]+:\n|\Z)", body)}


def commands(job):
    """Each `run:` line, a block scalar's lines included, comments dropped."""
    out, block = [], None
    for line in job.splitlines():
        indent = len(line) - len(line.lstrip())
        if block is not None and (indent > block or not line.strip()):
            out.append(line.strip())
            continue
        block = None
        m = re.match(r"\s*(- )?run: ?(.*)", line)
        if m:
            if m[2].startswith(("|", ">")):
                block = indent + (2 if m[1] else 0)
            else:
                out.append(m[2])
    return [c for c in out if c and not c.startswith("#")]


def builds(job):
    return bool(SETUP.search(job)) or any(TOOLCHAIN.search(c) for c in commands(job))


def steps(job):
    return re.split(r"(?m)^      - ", job)[1:]


class Release(unittest.TestCase):
    def test_no_job_both_builds_and_holds_a_key(self):
        for name, job in jobs().items():
            with self.subTest(job=name):
                held = PRIVILEGE.search(job)
                self.assertFalse(builds(job) and held is not None, f"{name} runs a toolchain and holds `{held and held[0].strip()}`")

    def test_each_platform_builds_unprivileged_and_signs_apart(self):
        steps = {(c, bool(PRIVILEGE.search(job))) for job in jobs().values() for c in commands(job)}
        for os in ("mac", "windows"):
            for step, privileged in (("build", False), ("sign", True)):
                with self.subTest(os=os, step=step):
                    run = f"bash engine/crates/taji/scripts/package.sh {os} {step}"
                    self.assertTrue((run, privileged) in steps, f"no {'' if privileged else 'un'}privileged job runs `{run}`")
        self.assertIn(("bash engine/crates/taji/scripts/package.sh linux build", False), steps, "no unprivileged job builds the .deb")

    def test_the_signing_key_is_imported_unexportable(self):
        imports = [c for job in jobs().values() for c in commands(job) if c.startswith("security import")]
        self.assertTrue(imports)
        for c in imports:
            self.assertRegex(c, r"(^|\s)-x(\s|$)")

    def test_a_tag_is_checked_before_anything_builds(self):
        all_jobs = jobs()
        for name in ("mac-build", "windows-build", "linux-build"):
            self.assertRegex(all_jobs[name], r"(?m)^    needs: check$", f"{name} does not wait for check")
        check = "\n".join(commands(all_jobs["check"]))
        for what in ("merge-base --is-ancestor", "tag -v", "gpg.minTrustLevel=fully", "origin/main:.github/allowed_signers",
                     "[workspace.package]", "package.json", "CHANGELOG.md"):
            self.assertIn(what, check, f"check does not run `{what}`")

    def test_attestation_is_on_push_only(self):
        attests = [s for job in jobs().values() for s in steps(job) if "attest-build-provenance" in s]
        self.assertEqual(len(attests), 3)
        for s in attests:
            self.assertRegex(s, r"(?m)^        if: github\.event_name == 'push'$")

    def test_every_artifact_expires_in_a_day(self):
        uploads = [s for job in jobs().values() for s in steps(job) if "upload-artifact" in s]
        self.assertEqual(len(uploads), 6)
        for s in uploads:
            self.assertRegex(s, r"(?m)^          retention-days: 1$")

    def test_the_app_is_stapled_before_it_is_imaged(self):
        script = PACKAGE.read_text()
        staple_app = script.find('xcrun stapler staple "$APP"')
        image = script.find("diskutil image create")
        self.assertNotEqual(staple_app, -1, "package.sh never staples the app")
        self.assertLess(staple_app, image, "package.sh images the app before stapling it")

    def test_the_verify_step_checks_the_app_ticket_and_gatekeeper(self):
        verify = next(s for job in jobs().values() for s in steps(job) if "Verify the app's" in s)
        for what in ("xcrun stapler validate target/Taji.app", "spctl -a -vv -t exec target/Taji.app", "xcrun stapler validate target/Taji.dmg"):
            self.assertIn(what, verify)

    def test_the_linux_package_brings_every_tool_its_sandbox_needs(self):
        root = WORKFLOWS.parents[1]
        probe = re.search(r'\[("slirp4netns"[^\]]*)\]', (root / "engine/crates/taji-host/src/sandbox.rs").read_text())[1]
        depends = re.search(r"(?m)^Depends: (.*)", (root / "window/linux/control.in").read_text())[1].split(", ")
        for tool in ["bubblewrap", *re.findall(r'"(\w+)"', probe)]:
            self.assertIn({"ip": "iproute2"}.get(tool, tool), depends)


if __name__ == "__main__":
    unittest.main()
